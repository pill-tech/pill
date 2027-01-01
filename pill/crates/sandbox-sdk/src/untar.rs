//! A tar archive unpacked under one folder, and nowhere else.
//!
//! An entry named with `..` or from `/` stops the unpacking. A symbolic
//! link whose target leaves the folder is not made, and nothing is ever
//! written through a link: each folder on the way must be a real folder.
//! Hard links and devices are left out.
//!
//! [`survey`] only looks: whether an archive another `tar` is to unpack (in
//! a sandbox, for `upload-tar`) has nothing that lands or leads outside.

use std::collections::HashSet;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

/// What was unpacked.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Unpacked {
    /// The bytes of the files written.
    pub bytes: u64,
    pub files: u64,
    /// Entries left out: links that leave the folder, hard links, devices.
    pub skipped: u64,
}

/// Why an archive was not unpacked whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UntarError {
    /// An entry would land outside the folder.
    Unsafe(String),
    /// The archive is not a tar archive, or is cut short.
    Broken(String),
    /// The folder could not be written.
    Io(String),
    /// The archive unpacks to more than is allowed.
    TooLarge(String),
}

impl std::fmt::Display for UntarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UntarError::Unsafe(why) => write!(f, "the archive is unsafe: {why}"),
            UntarError::Broken(why) => write!(f, "the archive is broken: {why}"),
            UntarError::Io(why) => write!(f, "{why}"),
            UntarError::TooLarge(why) => write!(f, "the archive is too large: {why}"),
        }
    }
}

fn io_err(what: &str, path: &Path, err: io::Error) -> UntarError {
    UntarError::Io(format!("{what} {}: {err}", path.display()))
}

/// The relative path an entry names, made of plain names alone.
pub fn safe_relative(name: &str) -> Result<Option<PathBuf>, UntarError> {
    if name.starts_with('/') {
        return Err(UntarError::Unsafe(format!("`{name}` is an absolute path")));
    }
    if name.contains('\0') {
        return Err(UntarError::Unsafe("a name holds NUL".into()));
    }
    let mut out = PathBuf::new();
    for part in Path::new(name).components() {
        match part {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            Component::ParentDir => return Err(UntarError::Unsafe(format!("`{name}` climbs out with `..`"))),
            Component::RootDir | Component::Prefix(_) => return Err(UntarError::Unsafe(format!("`{name}` is an absolute path"))),
        }
    }
    Ok(if out.as_os_str().is_empty() { None } else { Some(out) })
}

/// Whether a link at `at` (relative to the folder) pointing to `target`
/// stays inside the folder. `..` may only lead the target: past a name,
/// that name could itself be a link, and its `..` would go where it went.
fn link_stays(at: &Path, target: &str) -> bool {
    if target.is_empty() || target.starts_with('/') || target.contains('\0') {
        return false;
    }
    let mut depth = at.parent().map(|p| p.iter().count()).unwrap_or(0);
    let mut named = false;
    for part in Path::new(target).components() {
        match part {
            Component::Normal(_) => named = true,
            Component::CurDir => {}
            Component::ParentDir if named => return false,
            Component::ParentDir => match depth.checked_sub(1) {
                Some(d) => depth = d,
                None => return false,
            },
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

/// Makes every folder from `root` down to `rel` (included), refusing any
/// step that is not a real folder.
fn real_dirs(root: &Path, rel: &Path) -> Result<(), UntarError> {
    let mut at = root.to_path_buf();
    for part in rel.iter() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_dir() => {}
            Ok(meta) if meta.file_type().is_symlink() => return Err(UntarError::Unsafe(format!("`{}` is a link: nothing is written through it", rel.display()))),
            Ok(_) => return Err(UntarError::Io(format!("{} is in the way: it is not a folder", at.display()))),
            Err(err) if err.kind() == io::ErrorKind::NotFound => std::fs::create_dir(&at).map_err(|err| io_err("could not make", &at, err))?,
            Err(err) => return Err(io_err("could not read", &at, err)),
        }
    }
    Ok(())
}

/// The leaf `rel` may be replaced: absent, or a plain file (never a link
/// or a folder).
fn leaf_free(root: &Path, rel: &Path) -> Result<PathBuf, UntarError> {
    if let Some(parent) = rel.parent() {
        real_dirs(root, parent)?;
    }
    let at = root.join(rel);
    match std::fs::symlink_metadata(&at) {
        Ok(meta) if meta.file_type().is_symlink() => {
            std::fs::remove_file(&at).map_err(|err| io_err("could not replace", &at, err))?;
        }
        Ok(meta) if meta.file_type().is_dir() => return Err(UntarError::Io(format!("{} is a folder: a file cannot replace it", at.display()))),
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(io_err("could not read", &at, err)),
    }
    Ok(at)
}

fn octal(field: &[u8]) -> Result<u64, UntarError> {
    // Base-256, for sizes past what eleven octal digits hold.
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        let mut n: u64 = u64::from(field[0] & 0x7f);
        for b in &field[1..] {
            n = n.checked_mul(256).and_then(|n| n.checked_add(u64::from(*b))).ok_or_else(|| UntarError::Broken("a number too large".into()))?;
        }
        return Ok(n);
    }
    let text: String = field.iter().take_while(|b| **b != 0).map(|b| *b as char).collect();
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(text, 8).map_err(|_| UntarError::Broken(format!("`{text}` is not an octal number")))
}

fn text(field: &[u8]) -> String {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn read_block(from: &mut impl Read, block: &mut [u8; 512]) -> Result<bool, UntarError> {
    let mut got = 0;
    while got < 512 {
        match from.read(&mut block[got..]) {
            Ok(0) if got == 0 => return Ok(false),
            Ok(0) => return Err(UntarError::Broken("cut short inside a header".into())),
            Ok(n) => got += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(UntarError::Broken(err.to_string())),
        }
    }
    Ok(true)
}

fn read_exact(from: &mut impl Read, size: u64, most: u64) -> Result<Vec<u8>, UntarError> {
    if size > most {
        return Err(UntarError::Broken(format!("a header of {size} bytes")));
    }
    let mut data = vec![0; size as usize];
    from.read_exact(&mut data).map_err(|_| UntarError::Broken("cut short".into()))?;
    skip(from, pad(size))?;
    Ok(data)
}

fn pad(size: u64) -> u64 {
    (512 - size % 512) % 512
}

fn skip(from: &mut impl Read, n: u64) -> Result<(), UntarError> {
    let copied = io::copy(&mut from.take(n), &mut io::sink()).map_err(|err| UntarError::Broken(err.to_string()))?;
    if copied != n {
        return Err(UntarError::Broken("cut short".into()));
    }
    Ok(())
}

/// `path`, `linkpath` and `size` from a pax header.
fn pax(data: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let Some(space) = rest.iter().position(|b| *b == b' ') else { break };
        let Ok(len) = std::str::from_utf8(&rest[..space]).unwrap_or("").parse::<usize>() else { break };
        if len <= space || len > rest.len() {
            break;
        }
        let record = &rest[space + 1..len];
        let record = record.strip_suffix(b"\n").unwrap_or(record);
        if let Some(eq) = record.iter().position(|b| *b == b'=') {
            out.push((String::from_utf8_lossy(&record[..eq]).into_owned(), String::from_utf8_lossy(&record[eq + 1..]).into_owned()));
        }
        rest = &rest[len..];
    }
    out
}

/// The most an archive may unpack to: the data of all its entries.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// The most entries (headers) an archive may hold.
pub const MAX_ENTRIES: u64 = 100_000;

/// `size` and the padding after it, or an error past `u64`.
fn padded(size: u64) -> Result<u64, UntarError> {
    size.checked_add(pad(size)).ok_or_else(|| UntarError::Broken(format!("an entry of {size} bytes")))
}

/// Unpacks the tar archive `from` under `root`, which must exist, within
/// [`MAX_BYTES`] and [`MAX_ENTRIES`].
pub fn unpack(from: impl Read, root: &Path) -> Result<Unpacked, UntarError> {
    unpack_with_limits(from, root, MAX_BYTES, MAX_ENTRIES)
}

/// [`unpack`], with the limits given: `max_bytes` bounds the data of every
/// entry read (written or skipped), `max_entries` the headers.
pub fn unpack_with_limits(from: impl Read, root: &Path, max_bytes: u64, max_entries: u64) -> Result<Unpacked, UntarError> {
    let mut from = from;
    let mut done = Unpacked::default();
    let (mut long_name, mut long_link, mut pax_size): (Option<String>, Option<String>, Option<u64>) = (None, None, None);
    let (mut entries, mut read): (u64, u64) = (0, 0);
    let mut block = [0u8; 512];
    // Folders' modes, set once everything under them is written: a mode
    // without the owner's write bit set first would refuse what follows.
    let mut dir_modes: Vec<(PathBuf, u32)> = Vec::new();
    // Every entry's data, counted before it is read.
    let mut take = |size: u64| -> Result<(), UntarError> {
        read = read.checked_add(padded(size)?).filter(|r| *r <= max_bytes).ok_or_else(|| UntarError::TooLarge(format!("it unpacks to more than {max_bytes} bytes")))?;
        Ok(())
    };
    loop {
        if !read_block(&mut from, &mut block)? {
            break;
        }
        if block.iter().all(|b| *b == 0) {
            break;
        }
        entries += 1;
        if entries > max_entries {
            return Err(UntarError::TooLarge(format!("it holds more than {max_entries} entries")));
        }
        let sum = octal(&block[148..156])?;
        let counted: u64 = block.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { u64::from(*b) }).sum();
        if sum != counted {
            return Err(UntarError::Broken("a header's checksum does not match".into()));
        }
        let kind = block[156];
        // A metadata header's own size: a pax `size` is for the entry it
        // describes, never for a header between them.
        let header_size = octal(&block[124..136])?;
        match kind {
            // GNU long names and links, and pax headers, name what follows.
            b'L' => {
                take(header_size)?;
                long_name = Some(text(&read_exact(&mut from, header_size, 1 << 20)?));
                continue;
            }
            b'K' => {
                take(header_size)?;
                long_link = Some(text(&read_exact(&mut from, header_size, 1 << 20)?));
                continue;
            }
            b'x' => {
                take(header_size)?;
                for (key, value) in pax(&read_exact(&mut from, header_size, 1 << 20)?) {
                    match key.as_str() {
                        "path" => long_name = Some(value),
                        "linkpath" => long_link = Some(value),
                        "size" => pax_size = Some(value.parse().map_err(|_| UntarError::Broken(format!("a pax size `{value}`")))?),
                        _ => {}
                    }
                }
                continue;
            }
            b'g' => {
                take(header_size)?;
                skip(&mut from, padded(header_size)?)?;
                continue;
            }
            _ => {}
        }
        let size = pax_size.take().unwrap_or(header_size);
        take(size)?;
        // POSIX ustar alone has a name prefix there; GNU (`ustar  `) keeps
        // other fields in it.
        let mut name = text(&block[0..100]);
        if &block[257..263] == b"ustar\0" {
            let prefix = text(&block[345..500]);
            if !prefix.is_empty() {
                name = format!("{prefix}/{name}");
            }
        }
        if let Some(long) = long_name.take() {
            name = long;
        }
        let mut link = text(&block[157..257]);
        if let Some(long) = long_link.take() {
            link = long;
        }
        let rel = safe_relative(&name)?;
        let mode = octal(&block[100..108]).unwrap_or(0o644) as u32 & 0o777;
        match (kind, rel) {
            (b'0' | 0 | b'7', Some(rel)) => {
                let at = leaf_free(root, &rel)?;
                write_file(&mut from, &at, size, mode, &name)?;
                skip(&mut from, pad(size))?;
                done.bytes += size;
                done.files += 1;
            }
            (b'5', Some(rel)) => {
                real_dirs(root, &rel)?;
                dir_modes.push((rel, mode));
                skip(&mut from, padded(size)?)?;
            }
            (b'2', Some(rel)) if link_stays(&rel, &link) => {
                let at = leaf_free(root, &rel)?;
                make_link(&link, &at)?;
                skip(&mut from, padded(size)?)?;
            }
            _ => {
                if kind != b'5' {
                    done.skipped += 1;
                }
                skip(&mut from, padded(size)?)?;
            }
        }
    }
    // The deepest first, each still a real folder under `root` (never
    // through a link an entry put there since); the owner keeps rwx.
    dir_modes.sort_by_key(|(rel, _)| std::cmp::Reverse(rel.components().count()));
    for (rel, mode) in dir_modes {
        let at = root.join(&rel);
        if std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir()) && real_dirs(root, &rel).is_ok() {
            set_dir_mode(&at, mode);
        }
    }
    Ok(done)
}

/// The most headers that may say something of one entry: a `tar` writes
/// four at most (`g`, `x`, `L` and `K`).
const SAID_MOST: u64 = 16;
/// The most those headers may hold in all.
const SAID_BYTES_MOST: u64 = 1024 * 1024;
/// The most memory the names [`survey`] keeps may take: one long name alone
/// has as many folders above it as it has `/`.
const KEPT_MOST: usize = 128 * 1024 * 1024;
/// What keeping a name takes besides its text, about.
const KEPT_EACH: usize = 64;
/// The shortest name a header may have had to cut: its field holds 100
/// bytes, which some end with a NUL.
const CUT_LEAST: usize = 99;

/// What an archive [`survey`] found nothing wrong with writes through.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Surveyed {
    pub entries: u64,
    /// Every name that must be no link as it is unpacked: the folders its
    /// entries are in, and what its hard links lead to.
    passes: HashSet<PathBuf>,
}

impl Surveyed {
    /// Whether unpacking it would go through a link that is at `at` already
    /// (relative to the folder it is unpacked in).
    pub fn goes_through(&self, at: &Path) -> bool {
        self.passes.contains(at)
    }

    /// Notes that `at`, and every folder above it, must be no link.
    fn pass(&mut self, at: &Path, kept: &mut usize) -> Result<(), UntarError> {
        for at in at.ancestors().filter(|at| !at.as_os_str().is_empty()) {
            // Those above one that is in are in too.
            if !keep(&mut self.passes, at, kept)? {
                break;
            }
        }
        Ok(())
    }
}

/// Adds `at` to `names`, within [`KEPT_MOST`]: whether it was not in yet.
fn keep(names: &mut HashSet<PathBuf>, at: &Path, kept: &mut usize) -> Result<bool, UntarError> {
    if names.contains(at) {
        return Ok(false);
    }
    *kept += at.as_os_str().len() + KEPT_EACH;
    if *kept > KEPT_MOST {
        return Err(UntarError::TooLarge(format!("its names take more than {KEPT_MOST} bytes")));
    }
    Ok(names.insert(at.to_path_buf()))
}

/// Reads a tar archive (not compressed) through, writing nothing: whether
/// any `tar` may unpack it under one folder, all of it and nothing outside.
/// Refused ([`UntarError::Unsafe`]) is what v1.7's `upload-tar` must refuse:
/// a name from `/` or with `..`, a link that leads outside, an entry written
/// through a link, a device or a FIFO. So is whatever two readers of one
/// archive may read differently, as another unpacks it than the one that
/// looked: an entry of a kind not known here, a sparse file, a size said
/// twice and not alike, data on an entry that has none, or anything after its
/// end.
///
/// `max_bytes` bounds all that is read of it, its headers and what pads it
/// included, and `max_entries` the headers ([`UntarError::TooLarge`]): a small
/// compressed archive may unpack to any size. What is kept of it meanwhile is
/// bounded too.
pub fn survey(mut from: impl Read, max_bytes: u64, max_entries: u64) -> Result<Surveyed, UntarError> {
    let odd = |why: String| Err(UntarError::Unsafe(why));
    let mut done = Surveyed::default();
    let mut links: HashSet<PathBuf> = HashSet::new();
    // What the headers before an entry say of it: every name and every link
    // they give, as readers may differ in which one holds, and its size.
    let (mut names, mut targets, mut said_size): (Vec<String>, Vec<String>, Option<u64>) = (Vec::new(), Vec::new(), None);
    // How many such headers there were, and what they held.
    let (mut said, mut said_bytes): (u64, u64) = (0, 0);
    let (mut read, mut kept): (u64, usize) = (0, 0);
    // An entry's data is counted before it is read.
    let mut take = |size: u64| -> Result<(), UntarError> {
        read = read.checked_add(size).filter(|r| *r <= max_bytes).ok_or_else(|| UntarError::TooLarge(format!("it unpacks to more than {max_bytes} bytes")))?;
        Ok(())
    };
    let mut block = [0u8; 512];
    while read_block(&mut from, &mut block)? {
        take(512)?;
        if block.iter().all(|b| *b == 0) {
            // Its end: nothing but padding is left.
            let mut rest = [0u8; 16 * 1024];
            loop {
                match from.read(&mut rest) {
                    Ok(0) => break,
                    Ok(n) if rest[..n].iter().all(|b| *b == 0) => take(n as u64)?,
                    Ok(_) => return odd("it goes on after its end".into()),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                    Err(err) => return Err(UntarError::Broken(err.to_string())),
                }
            }
            break;
        }
        done.entries += 1;
        if done.entries > max_entries {
            return Err(UntarError::TooLarge(format!("it holds more than {max_entries} entries")));
        }
        let sum = octal(&block[148..156])?;
        let counted: u64 = block.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { u64::from(*b) }).sum();
        if sum != counted {
            return Err(UntarError::Broken("a header's checksum does not match".into()));
        }
        let kind = block[156];
        let size = octal(&block[124..136])?;
        take(padded(size)?)?;
        if matches!(kind, b'L' | b'K' | b'x' | b'g') {
            said += 1;
            said_bytes = said_bytes.saturating_add(size);
            if said > SAID_MOST || said_bytes > SAID_BYTES_MOST {
                return Err(UntarError::TooLarge(format!("more than {SAID_MOST} headers, or {SAID_BYTES_MOST} bytes of them, are for one entry")));
            }
        }
        match kind {
            b'L' => {
                names.push(text(&read_exact(&mut from, size, SAID_BYTES_MOST)?));
                continue;
            }
            b'K' => {
                targets.push(text(&read_exact(&mut from, size, SAID_BYTES_MOST)?));
                continue;
            }
            b'x' | b'g' => {
                for (key, value) in whole_pax(&read_exact(&mut from, size, SAID_BYTES_MOST)?)? {
                    match key.as_str() {
                        // For one entry alone: for all that follow, each
                        // reader has its own way.
                        "path" if kind == b'x' => names.push(value),
                        "linkpath" if kind == b'x' => targets.push(value),
                        "size" if kind == b'x' => {
                            let size = value.parse().map_err(|_| UntarError::Broken(format!("a pax size `{value}`")))?;
                            if said_size.replace(size).is_some_and(|before| before != size) {
                                return odd("an entry is said to have two sizes".into());
                            }
                        }
                        "path" | "linkpath" | "size" => return odd(format!("a `{key}` for every entry after it")),
                        // A sparse file's own name and size, among others.
                        other if other.starts_with("GNU.") => return odd(format!("an entry with `{other}`")),
                        _ => {}
                    }
                    // One header may hold any number of them.
                    if names.len().max(targets.len()) as u64 > SAID_MOST {
                        return Err(UntarError::TooLarge(format!("one entry has more than {SAID_MOST} names")));
                    }
                }
                continue;
            }
            _ => {}
        }
        (said, said_bytes) = (0, 0);
        // Its own, where no header before it gave one: else one cut short.
        let own = match &block[257..263] == b"ustar\0" && block[345] != 0 {
            true => format!("{}/{}", text(&block[345..500]), text(&block[0..100])),
            false => text(&block[0..100]),
        };
        if names.is_empty() {
            names.push(own);
        } else {
            safe_relative(&own)?;
        }
        // What a reader that knows no such header takes it to lead to.
        let mut own_target = None;
        let target = text(&block[157..257]);
        if targets.is_empty() {
            targets.push(target);
        } else if !target.is_empty() {
            own_target = Some(target);
        }
        let (names, targets) = (std::mem::take(&mut names), std::mem::take(&mut targets));
        if said_size.take().is_some_and(|said| said != size) {
            return odd(format!("`{}` has two sizes", names[0]));
        }
        if !matches!(kind, b'0' | 0 | b'7' | b'1' | b'2' | b'5') {
            return odd(format!("`{}` is a device, a FIFO or of a kind not known (`{}`)", names[0], char::from(kind).escape_default()));
        }
        if size != 0 && matches!(kind, b'1' | b'2' | b'5') {
            return odd(format!("`{}` has data, which its kind has none of", names[0]));
        }
        for name in &names {
            let Some(rel) = safe_relative(name)? else {
                // The folder itself (`./`), and nothing else, has no name.
                if kind == b'5' {
                    continue;
                }
                return odd("an entry with no name".into());
            };
            if let Some(folder) = rel.parent() {
                done.pass(folder, &mut kept)?;
            }
            for target in &targets {
                match kind {
                    b'2' if !link_stays(&rel, target) => return odd(format!("`{name}` is a link to `{target}`, which leaves the folder")),
                    b'1' => {
                        let Some(to) = safe_relative(target)? else { return odd(format!("`{name}` is a hard link to the folder itself")) };
                        // A hard link to a link is that link in another place,
                        // from where it may lead elsewhere.
                        done.pass(&to, &mut kept)?;
                    }
                    _ => {}
                }
            }
            if let Some(own) = &own_target {
                let stays = match kind {
                    b'2' => link_stays(&rel, own),
                    b'1' => matches!(safe_relative(own), Ok(Some(_))),
                    _ => true,
                };
                // The start of one that stays, cut anywhere, may end on `..`.
                let cut = own.len() >= CUT_LEAST && targets.iter().any(|target| target.starts_with(own.as_str()));
                if !stays && !cut {
                    return odd(format!("`{name}` is a link to `{own}` too, which leaves the folder"));
                }
            }
            if kind == b'2' {
                keep(&mut links, &rel, &mut kept)?;
            }
        }
        skip(&mut from, padded(size)?)?;
    }
    if !names.is_empty() || !targets.is_empty() || said_size.is_some() {
        return odd("it ends on a header that names no entry".into());
    }
    if done.entries == 0 {
        return Err(UntarError::Broken("it holds nothing".into()));
    }
    // Whichever of the two comes first in it.
    if let Some(link) = links.iter().find(|link| done.goes_through(link)) {
        return odd(format!("an entry goes through the link `{}`", link.display()));
    }
    Ok(done)
}

/// [`pax`], refused where a record is not as it should be: another reader
/// might go on where this one stopped.
fn whole_pax(data: &[u8]) -> Result<Vec<(String, String)>, UntarError> {
    let records = pax(data);
    let mut at = 0;
    for _ in &records {
        let len: usize = data[at..].split(|b| *b == b' ').next().and_then(|n| std::str::from_utf8(n).ok()).and_then(|n| n.parse().ok()).unwrap_or(0);
        at += len;
        if at == 0 || at > data.len() || data[at - 1] != b'\n' {
            return Err(UntarError::Unsafe("a pax header is not well made".into()));
        }
    }
    // NULs, as some pad it with, are no record.
    if data[at..].iter().any(|b| *b != 0) {
        return Err(UntarError::Unsafe("a pax header is not well made".into()));
    }
    Ok(records)
}

#[cfg(unix)]
fn set_dir_mode(at: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode | 0o700));
}

#[cfg(not(unix))]
fn set_dir_mode(_: &Path, _: u32) {}

/// Writes `size` bytes of `from` to a new file beside `at`, then moves it
/// over `at`: a file already there (a hard link to one elsewhere too) is
/// replaced, never written into.
fn write_file(from: &mut impl Read, at: &Path, size: u64, mode: u32, name: &str) -> Result<(), UntarError> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = at.parent().unwrap_or(Path::new("."));
    let (tmp, mut file) = loop {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = dir.join(format!(".pill-untar-{}-{n}.tmp", std::process::id()));
        // `create_new`: never through a link or into a file already there.
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(file) => break (tmp, file),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(io_err("could not write", &tmp, err)),
        }
    };
    let written = (|| {
        let copied = io::copy(&mut Read::take(&mut *from, size), &mut file).map_err(|err| io_err("could not write", at, err))?;
        if copied != size {
            return Err(UntarError::Broken(format!("`{name}` is cut short")));
        }
        drop(file);
        set_mode(&tmp, mode);
        std::fs::rename(&tmp, at).map_err(|err| io_err("could not write", at, err))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Unpacks a gzipped tar archive (`tar -czf`) under `root`, within
/// [`MAX_BYTES`] and [`MAX_ENTRIES`]. An empty input unpacks to nothing: a
/// sandbox with no work folder packs to no bytes at all.
pub fn unpack_gz(gz: &[u8], root: &Path) -> Result<Unpacked, UntarError> {
    if gz.is_empty() {
        return Ok(Unpacked::default());
    }
    unpack(flate2::read::GzDecoder::new(gz), root)
}

#[cfg(unix)]
fn set_mode(at: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode | 0o600));
}

#[cfg(not(unix))]
fn set_mode(_: &Path, _: u32) {}

#[cfg(unix)]
fn make_link(target: &str, at: &Path) -> Result<(), UntarError> {
    std::os::unix::fs::symlink(target, at).map_err(|err| io_err("could not link", at, err))
}

#[cfg(not(unix))]
fn make_link(_: &str, _: &Path) -> Result<(), UntarError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain_and_relative() {
        assert_eq!(safe_relative("./a/b").unwrap(), Some(PathBuf::from("a/b")));
        assert_eq!(safe_relative("./").unwrap(), None);
        assert!(matches!(safe_relative("../x"), Err(UntarError::Unsafe(_))));
        assert!(matches!(safe_relative("a/../../x"), Err(UntarError::Unsafe(_))));
        assert!(matches!(safe_relative("/etc/passwd"), Err(UntarError::Unsafe(_))));
    }

    #[test]
    fn links_stay_inside() {
        assert!(link_stays(Path::new("a/b"), "c"));
        assert!(link_stays(Path::new("a/b"), "../c"));
        assert!(!link_stays(Path::new("a/b"), "../../c"));
        assert!(!link_stays(Path::new("b"), "/etc"));
        assert!(!link_stays(Path::new("b"), ""));
        // Past a name, `..` could follow a link out.
        assert!(!link_stays(Path::new("a/b"), "l/../.."));
        assert!(!link_stays(Path::new("a/b"), "l/.."));
    }

    #[test]
    fn octal_and_base256() {
        assert_eq!(octal(b"0000644\0").unwrap(), 0o644);
        assert_eq!(octal(b"\0\0\0").unwrap(), 0);
        assert_eq!(octal(&[0x80, 0, 0, 1, 0]).unwrap(), 256);
    }

    /// A header: `magic` at 257, `size_field` as the 12 bytes at 124.
    fn header(name: &str, kind: u8, size_field: &[u8; 12], magic: &[u8; 8], prefix_area: &[u8]) -> [u8; 512] {
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..107].copy_from_slice(b"0000644");
        h[124..136].copy_from_slice(size_field);
        h[156] = kind;
        h[257..265].copy_from_slice(magic);
        h[345..345 + prefix_area.len()].copy_from_slice(prefix_area);
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
        h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        h
    }

    fn size_field(n: usize) -> [u8; 12] {
        let mut f = [0u8; 12];
        f[..11].copy_from_slice(format!("{n:011o}").as_bytes());
        f
    }

    const USTAR: &[u8; 8] = b"ustar\x0000";
    const GNU: &[u8; 8] = b"ustar  \0";

    fn push(tar: &mut Vec<u8>, h: [u8; 512], data: &[u8]) {
        tar.extend_from_slice(&h);
        tar.extend_from_slice(data);
        tar.resize(tar.len() + (512 - data.len() % 512) % 512, 0);
    }

    fn file(tar: &mut Vec<u8>, name: &str, data: &[u8]) {
        push(tar, header(name, b'0', &size_field(data.len()), USTAR, b""), data);
    }

    fn end(mut tar: Vec<u8>) -> Vec<u8> {
        tar.resize(tar.len() + 1024, 0);
        tar
    }

    fn scratch(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("pill-untar-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entry(tar: &mut Vec<u8>, name: &str, kind: u8, target: &str) {
        let mut h = header(name, kind, &size_field(0), USTAR, b"");
        h[157..157 + target.len()].copy_from_slice(target.as_bytes());
        push(tar, summed(h), b"");
    }

    /// `h` with the checksum it should have.
    fn summed(mut h: [u8; 512]) -> [u8; 512] {
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
        h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        h
    }

    /// Headers that say `data` of what follows them.
    fn says(tar: &mut Vec<u8>, kind: u8, data: &[u8]) {
        push(tar, header("././@LongLink", kind, &size_field(data.len()), GNU, b""), data);
    }

    fn surveyed(make: impl FnOnce(&mut Vec<u8>)) -> Result<Surveyed, UntarError> {
        let mut tar = Vec::new();
        make(&mut tar);
        survey(&end(tar)[..], 1 << 20, 100)
    }

    #[test]
    fn a_survey_lets_what_stays_inside_by() {
        let long = format!("deep/{}/file", "x".repeat(150));
        let seen = surveyed(|tar| {
            entry(tar, "./", b'5', "");
            entry(tar, "node_modules/", b'5', "");
            file(tar, "node_modules/typescript/bin/tsc", b"#!");
            entry(tar, "node_modules/.bin/tsc", b'2', "../typescript/bin/tsc");
            entry(tar, "again", b'1', "node_modules/typescript/bin/tsc");
            says(tar, b'L', format!("{long}\0").as_bytes());
            file(tar, "deep/cut", b"data");
            says(tar, b'g', b"20 comment=whatever\n");
            says(tar, b'x', b"14 path=pax/n\n12 mtime=12\n");
            file(tar, "cut", b"");
            push(tar, header("name", b'0', &size_field(1), USTAR, b"prefix"), b"1");
        })
        .unwrap();
        assert_eq!(seen.entries, 11);
        for through in ["node_modules", "node_modules/typescript", "node_modules/typescript/bin/tsc", "deep", "pax", "prefix"] {
            assert!(seen.goes_through(Path::new(through)), "{through}");
        }
        for not in ["again", "node_modules/.bin/tsc", "pax/n", "cut", "name", "elsewhere"] {
            assert!(!seen.goes_through(Path::new(not)), "{not}");
        }
        // With no blocks at its end, as some leave them out.
        let mut bare = Vec::new();
        file(&mut bare, "a", b"1");
        assert_eq!(survey(&bare[..], 1024, 1).unwrap().entries, 1);
    }

    #[test]
    fn a_survey_refuses_what_leads_outside_or_may_be_read_two_ways() {
        type Make = fn(&mut Vec<u8>);
        let unsafe_ones: &[(&str, Make)] = &[
            ("absolute", |tar| file(tar, "/etc/passwd", b"x")),
            ("climbs", |tar| file(tar, "a/../../x", b"x")),
            ("climbs by its prefix", |tar| push(tar, header("x", b'0', &size_field(0), USTAR, b"a/.."), b"")),
            ("climbs by a long name", |tar| {
                says(tar, b'L', b"../x\0");
                file(tar, "x", b"");
            }),
            ("climbs by a pax name", |tar| {
                says(tar, b'x', b"13 path=../x\n");
                file(tar, "x", b"");
            }),
            ("climbs by its own, under a long name", |tar| {
                says(tar, b'L', b"x\0");
                file(tar, "../x", b"");
            }),
            ("link to a full path", |tar| entry(tar, "a", b'2', "/etc")),
            ("link that leaves", |tar| entry(tar, "a/b", b'2', "../../x")),
            ("link that leaves by a long link", |tar| {
                says(tar, b'K', b"../x\0");
                entry(tar, "a", b'2', "b");
            }),
            ("link to nothing", |tar| entry(tar, "a", b'2', "")),
            ("hard link to a full path", |tar| entry(tar, "a", b'1', "/etc/shadow")),
            ("hard link that leaves", |tar| entry(tar, "a", b'1', "../x")),
            ("hard link to a link", |tar| {
                entry(tar, "a/b/c", b'2', "../../x");
                entry(tar, "d", b'1', "a/b/c");
            }),
            ("written through a link", |tar| {
                entry(tar, "a", b'2', "b");
                file(tar, "a/x", b"x");
            }),
            ("written through a link named after it", |tar| {
                file(tar, "a/./x", b"x");
                entry(tar, "./a", b'2', "b");
            }),
            ("device", |tar| entry(tar, "null", b'3', "")),
            ("FIFO", |tar| entry(tar, "pipe", b'6', "")),
            ("old sparse file", |tar| file_of_kind(tar, b'S')),
            ("volume", |tar| file_of_kind(tar, b'V')),
            ("pax sparse file", |tar| {
                says(tar, b'x', b"24 GNU.sparse.name=../x\n");
                file(tar, "x", b"");
            }),
            ("a name for all", |tar| {
                says(tar, b'g', b"10 path=x\n");
                file(tar, "x", b"");
            }),
            ("two sizes", |tar| {
                says(tar, b'x', b"12 size=512\n");
                file(tar, "x", b"");
            }),
            ("two sizes in one header", |tar| {
                says(tar, b'x', b"10 size=0\n12 size=512\n");
                push(tar, header("x", b'0', &size_field(512), USTAR, b""), &[0; 512]);
            }),
            ("two sizes in two headers", |tar| {
                says(tar, b'x', b"10 size=0\n");
                says(tar, b'x', b"12 size=512\n");
                push(tar, header("x", b'0', &size_field(512), USTAR, b""), &[0; 512]);
            }),
            ("link that leaves by its own, under a pax link", |tar| {
                says(tar, b'x', b"14 linkpath=b\n");
                entry(tar, "a", b'2', "../x");
            }),
            ("link that leaves by its own, short as the start of a long one", |tar| {
                says(tar, b'K', b"b/..c\0");
                entry(tar, "a", b'2', "b/..");
            }),
            ("hard link to a full path by its own, under a long link", |tar| {
                says(tar, b'K', b"b\0");
                entry(tar, "a", b'1', "/etc/shadow");
            }),
            ("a pax record cut short", |tar| {
                says(tar, b'x', b"99 path=x\n");
                file(tar, "x", b"");
            }),
            ("a folder with data", |tar| push(tar, header("d/", b'5', &size_field(512), USTAR, b""), &[0; 512])),
            ("a header for no entry", |tar| says(tar, b'L', b"x\0")),
            ("more after its end", |tar| {
                file(tar, "a", b"");
                tar.resize(tar.len() + 1024, 0);
                file(tar, "../x", b"");
            }),
        ];
        for (what, make) in unsafe_ones {
            assert!(matches!(surveyed(make), Err(UntarError::Unsafe(_))), "{what}: {:?}", surveyed(make));
        }
        for (what, tar) in [("no archive", b"not a tar archive at all".repeat(50)), ("nothing", Vec::new()), ("only an end", vec![0; 1024])] {
            assert!(matches!(survey(&tar[..], 1 << 20, 10), Err(UntarError::Broken(_))), "{what}");
        }
        let mut cut = Vec::new();
        file(&mut cut, "a", &[b'x'; 2000]);
        assert!(matches!(survey(&cut[..1024], 1 << 20, 10), Err(UntarError::Broken(_))));
        let many = surveyed(|tar| (0..101).for_each(|n| file(tar, &n.to_string(), b"")));
        assert!(matches!(many, Err(UntarError::TooLarge(_))));
    }

    /// A `tar` cuts a long link in the header itself, wherever that falls.
    #[test]
    fn a_survey_lets_a_link_cut_short_by() {
        let long = format!("{}/..data/x", "d".repeat(97));
        for (said, record) in [(b'K', format!("{long}\0")), (b'x', format!("{} linkpath={long}\n", long.len() + 14))] {
            for kind in *b"12" {
                let seen = surveyed(|tar| {
                    says(tar, said, record.as_bytes());
                    entry(tar, "a", kind, &long[..100]);
                    // The same size twice is one size.
                    says(tar, b'x', b"10 size=0\n10 size=0\n");
                    entry(tar, "b", b'2', "a");
                });
                assert_eq!(seen.map(|seen| seen.entries), Ok(4), "{record}");
            }
        }
    }

    #[test]
    fn a_survey_reads_no_more_than_it_may() {
        let mut tar = Vec::new();
        file(&mut tar, "a", &[b'x'; 600]);
        let tar = end(tar);
        let all = tar.len() as u64;
        assert_eq!(survey(&tar[..], all, 10).unwrap().entries, 1);
        // Its end, padding after that, and an entry's data before it is read.
        let too_large = |from: &mut dyn Read, most: u64| matches!(survey(from, most, 10), Err(UntarError::TooLarge(_)));
        assert!(too_large(&mut &tar[..], all - 1));
        assert!(too_large(&mut (&tar[..]).chain(io::repeat(0)), 1 << 20));
        assert!(too_large(&mut (&tar[..512]).chain(io::repeat(0)), 1024));
        // A small archive that gzip makes of much.
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        io::copy(&mut (&tar[..]).chain(io::repeat(0).take(8 << 20)), &mut gz).unwrap();
        let gz = gz.finish().unwrap();
        assert!(gz.len() < 1 << 20);
        assert!(too_large(&mut flate2::read::MultiGzDecoder::new(&gz[..]), 4 << 20));
        assert!(!too_large(&mut flate2::read::MultiGzDecoder::new(&gz[..]), 16 << 20));
    }

    #[test]
    fn a_survey_keeps_no_more_than_it_may() {
        let too_large = |make: &dyn Fn(&mut Vec<u8>)| {
            let mut tar = Vec::new();
            make(&mut tar);
            file(&mut tar, "x", b"");
            matches!(survey(&end(tar)[..], 1 << 30, 1000), Err(UntarError::TooLarge(_)))
        };
        let headers: [(u8, &[u8]); 4] = [(b'L', b"x\0"), (b'K', b"x\0"), (b'x', b"10 path=x\n"), (b'g', b"12 comment=\n")];
        for (kind, data) in headers {
            let many = |n: u64| move |tar: &mut Vec<u8>| (0..n).for_each(|_| says(tar, kind, data));
            assert!(!too_large(&many(SAID_MOST)) && too_large(&many(SAID_MOST + 1)), "{}", char::from(kind));
            // Each within what one may hold, and not together.
            let mut long = vec![b'x'; SAID_BYTES_MOST as usize / 2 + 1];
            if matches!(kind, b'x' | b'g') {
                long.fill(0);
            }
            assert!(!too_large(&|tar| says(tar, kind, &long)), "{}", char::from(kind));
            assert!(too_large(&|tar| (0..2).for_each(|_| says(tar, kind, &long))), "{}", char::from(kind));
        }
        // One header with many names, and one name with many folders.
        assert!(too_large(&|tar| says(tar, b'x', &b"10 path=x\n".repeat(20))));
        assert!(too_large(&|tar| says(tar, b'x', &b"14 linkpath=x\n".repeat(20))));
        assert!(too_large(&|tar| says(tar, b'L', &b"a/".repeat(1 << 18))));
        // The count starts anew with each entry.
        assert!(!too_large(&|tar| {
            for n in 0..40 {
                says(tar, b'L', b"a/long/name\0");
                file(tar, &n.to_string(), b"");
            }
        }));
    }

    fn file_of_kind(tar: &mut Vec<u8>, kind: u8) {
        push(tar, header("x", kind, &size_field(0), GNU, b""), b"");
    }

    #[test]
    fn the_byte_cap_stops_it() {
        let root = scratch("bytes");
        let mut tar = Vec::new();
        file(&mut tar, "a", &[b'x'; 600]);
        let tar = end(tar);
        assert!(matches!(unpack_with_limits(&tar[..], &root, 1000, 10), Err(UntarError::TooLarge(_))));
        // Within the cap it unpacks.
        assert_eq!(unpack_with_limits(&tar[..], &root, 1024, 10).unwrap().bytes, 600);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_entry_cap_stops_it() {
        let root = scratch("entries");
        let mut tar = Vec::new();
        for name in ["a", "b", "c"] {
            file(&mut tar, name, b"1");
        }
        let tar = end(tar);
        assert!(matches!(unpack_with_limits(&tar[..], &root, 1 << 20, 2), Err(UntarError::TooLarge(_))));
        assert_eq!(unpack_with_limits(&tar[..], &root, 1 << 20, 3).unwrap().files, 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_size_near_u64_max_is_refused_not_overflowed() {
        let root = scratch("overflow");
        // Base-256: u64::MAX, whose padding would overflow.
        let mut field = [0u8; 12];
        field[0] = 0x80;
        field[4..].fill(0xff);
        for kind in *b"30g" {
            let mut tar = Vec::new();
            push(&mut tar, header("dev", kind, &field, USTAR, b""), b"");
            let tar = end(tar);
            assert!(unpack_with_limits(&tar[..], &root, u64::MAX, 10).is_err(), "kind {kind}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_hard_linked_file_is_replaced_not_written_into() {
        let base = scratch("hardlink");
        let root = base.join("root");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(base.join("outside"), b"keep me").unwrap();
        std::fs::hard_link(base.join("outside"), root.join("f")).unwrap();
        let mut tar = Vec::new();
        file(&mut tar, "f", b"new");
        let tar = end(tar);
        unpack(&tar[..], &root).unwrap();
        assert_eq!(std::fs::read(base.join("outside")).unwrap(), b"keep me");
        assert_eq!(std::fs::read(root.join("f")).unwrap(), b"new");
        // No temporary file is left beside it.
        let left: Vec<_> = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, vec![std::ffi::OsString::from("f")]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_keeps_its_mode_and_still_takes_what_is_under_it() {
        use std::os::unix::fs::PermissionsExt;
        let moded = |name: &str, mode: &[u8; 7]| {
            let mut h = header(name, b'5', &size_field(0), USTAR, &[]);
            h[100..107].copy_from_slice(mode);
            h[148..156].copy_from_slice(b"        ");
            let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
            h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
            h
        };
        let (dir, ro) = (moded("a/b/", b"0000750"), moded("a/ro/", b"0000555"));
        let mut tar = Vec::new();
        push(&mut tar, dir, &[]);
        push(&mut tar, ro, &[]);
        file(&mut tar, "a/b/f.txt", b"deep");
        file(&mut tar, "a/ro/g.txt", b"in a read-only folder");
        let root = scratch("dir-modes");
        let done = unpack(&end(tar)[..], &root).unwrap();
        assert_eq!(done.files, 2);
        let mode = |p: &str| std::fs::metadata(root.join(p)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode("a/b"), 0o750);
        assert_eq!(mode("a/ro"), 0o755, "the owner keeps rwx");
        assert_eq!(std::fs::read(root.join("a/ro/g.txt")).unwrap(), b"in a read-only folder");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_gnu_header_has_no_prefix() {
        let root = scratch("gnu");
        let mut tar = Vec::new();
        // GNU keeps times there; they are not a folder.
        push(&mut tar, header("plain.txt", b'0', &size_field(2), GNU, b"12345670123"), b"hi");
        // POSIX ustar's prefix is applied.
        push(&mut tar, header("in.txt", b'0', &size_field(2), USTAR, b"pre"), b"ok");
        let tar = end(tar);
        unpack(&tar[..], &root).unwrap();
        assert_eq!(std::fs::read(root.join("plain.txt")).unwrap(), b"hi");
        assert_eq!(std::fs::read(root.join("pre/in.txt")).unwrap(), b"ok");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_pax_size_waits_for_its_entry_past_a_gnu_long_name() {
        let root = scratch("pax");
        let mut tar = Vec::new();
        let record = b"10 size=5\n";
        push(&mut tar, header("pax", b'x', &size_field(record.len()), USTAR, b""), record);
        let long = b"a/long/name.txt\0";
        push(&mut tar, header("././@LongLink", b'L', &size_field(long.len()), GNU, b""), long);
        // The header's own size says 0: the pax size is the one that counts.
        push(&mut tar, header("short", b'0', &size_field(0), GNU, b""), b"hello");
        let tar = end(tar);
        let done = unpack(&tar[..], &root).unwrap();
        assert_eq!((done.files, done.bytes), (1, 5));
        assert_eq!(std::fs::read(root.join("a/long/name.txt")).unwrap(), b"hello");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pax_records() {
        let data = b"19 path=a/long/one\n17 size=12345678\n";
        let got = pax(data);
        assert_eq!(got, vec![("path".into(), "a/long/one".into()), ("size".into(), "12345678".into())]);
    }
}
