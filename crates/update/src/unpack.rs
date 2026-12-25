//! A release archive (`.tar.gz`, or a Windows package's `.zip`) unpacked in
//! this process, into an empty folder of its own and nowhere else.
//!
//! Its bytes were matched with a signed manifest first; still, it is held to
//! what a release is: files and folders by plain names, and links within it.
//! One with anything else (a path out of it, a link that leaves it, a hard
//! link, a device, a name twice, more than a release holds) is refused whole.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, bail, ensure};
use tar::EntryType;

/// What an archive may unpack to, at most.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Most {
    pub bytes: u64,
    pub entries: usize,
}

/// A release is some 270 MB unpacked, in a few thousand files.
pub(crate) const RELEASE: Most = Most { bytes: 2 << 30, entries: 100_000 };

/// Unpacks `archive` into `dest`, an empty folder. `strip`: without the one
/// folder all of it is in (`tar --strip-components=1`).
pub(crate) fn unpack(archive: &Path, dest: &Path, strip: bool, most: Most) -> anyhow::Result<()> {
    ensure!(std::fs::read_dir(dest)?.next().is_none(), "{} is not empty", dest.display());
    let file = std::fs::File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    // The whole stream is bounded, names and padding too.
    let stream = flate2::read::GzDecoder::new(std::io::BufReader::new(file)).take(most.bytes.saturating_add(1));
    let mut tar = tar::Archive::new(stream);
    let mut links: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut written: u64 = 0;
    for (n, entry) in tar.entries()?.enumerate() {
        ensure!(n < most.entries, "it holds more than {} files", most.entries);
        let mut entry = entry.context("reading it")?;
        let kind = entry.header().entry_type();
        if kind == EntryType::XGlobalHeader {
            continue;
        }
        let named = entry.path().context("reading a name in it")?.into_owned();
        let Some(path) = plain(&named, strip)? else { continue };
        // macOS' tar keeps a file's extended attributes in one beside it.
        if path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("._")) {
            continue;
        }
        let to = dest.join(&path);
        match kind {
            EntryType::Directory => std::fs::create_dir_all(&to).with_context(|| format!("making {}", path.display()))?,
            EntryType::Regular => {
                written = written.saturating_add(entry.size());
                ensure!(written <= most.bytes, "it unpacks to more than {} bytes", most.bytes);
                let executable = entry.header().mode().is_ok_and(|mode| mode & 0o111 != 0);
                parent(&to)?;
                // No link is there yet, so none is written through.
                let mut out = create(&to, executable).with_context(|| format!("writing {}", path.display()))?;
                let size = entry.size();
                let copied = std::io::copy(&mut entry, &mut out).with_context(|| format!("writing {}", path.display()))?;
                ensure!(copied == size, "{} is cut short", path.display());
            }
            EntryType::Symlink => {
                let target = entry.link_name()?.context("a link in it leads nowhere")?.into_owned();
                ensure!(stays_in(&path, &target), "{} is a link out of it, to {}", path.display(), target.display());
                links.push((path, target));
            }
            other => bail!("{} is not a file, a folder or a link in it ({other:?})", named.display()),
        }
    }
    // Links last, so nothing above was ever written through one.
    let mut made = BTreeSet::new();
    for (path, target) in links {
        ensure!(made.insert(path.clone()), "{} is in it twice", path.display());
        let to = dest.join(&path);
        ensure!(path.ancestors().skip(1).all(|above| !made.contains(above)), "{} is inside a link", path.display());
        parent(&to)?;
        link(&target, &to).with_context(|| format!("linking {}", path.display()))?;
    }
    Ok(())
}

/// Unpacks the `.zip` at `archive` into `dest`, an empty folder: files and
/// folders alone.
#[cfg(any(windows, test))]
pub(crate) fn unpack_zip(archive: &Path, dest: &Path, most: Most) -> anyhow::Result<()> {
    ensure!(std::fs::read_dir(dest)?.next().is_none(), "{} is not empty", dest.display());
    let file = std::fs::File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).context("reading it")?;
    ensure!(zip.len() <= most.entries, "it holds more than {} files", most.entries);
    let mut left = most.bytes;
    for n in 0..zip.len() {
        let entry = zip.by_index(n).context("reading it")?;
        // (Windows' own zips say `a\b`, and its paths read both.)
        let named = entry.name().replace('\\', "/");
        ensure!(named.split('/').all(windows_takes), "{named:?} is not a name Windows takes as it is");
        let Some(path) = plain(Path::new(&named), false)? else { continue };
        // A Unix zip says a link or a device by its mode.
        let kind = entry.unix_mode().unwrap_or(0) & 0o170_000;
        ensure!(!entry.is_symlink() && matches!(kind, 0 | 0o100_000 | 0o040_000), "{named} is not a file or a folder");
        let to = dest.join(&path);
        if entry.is_dir() || named.ends_with('/') {
            std::fs::create_dir_all(&to).with_context(|| format!("making {}", path.display()))?;
            continue;
        }
        parent(&to)?;
        let size = entry.size();
        ensure!(size <= left, "it unpacks to more than {} bytes", most.bytes);
        let mut out = create(&to, false).with_context(|| format!("writing {}", path.display()))?;
        // What it holds, whatever it says it does.
        let copied = std::io::copy(&mut entry.take(size.saturating_add(1)), &mut out).with_context(|| format!("writing {}", path.display()))?;
        ensure!(copied == size, "{} is not of the size it says", path.display());
        left -= size;
    }
    Ok(())
}

/// Whether Windows takes `name` as the name of a file of its own: no other
/// stream of one (`a:b`), no device (`NUL`, `com1.txt`), none it would change
/// (a dot or a space at its end). An empty one is no name (`a//b`, `a/`).
#[cfg(any(windows, test))]
fn windows_takes(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = |of: &str| stem.strip_prefix(of).is_some_and(|n| matches!(n, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "\u{b9}" | "\u{b2}" | "\u{b3}"));
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT");
    let dots = matches!(name, "" | "." | "..");
    dots || !(device || name.ends_with(['.', ' ']) || name.contains([':', '*', '?', '"', '<', '>', '|']) || name.chars().any(char::is_control))
}

/// An entry's name as a path inside the folder: plain names alone. `None` for
/// the folder itself.
fn plain(named: &Path, strip: bool) -> anyhow::Result<Option<PathBuf>> {
    let mut parts = Vec::new();
    for part in named.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(name) => parts.push(name),
            _ => bail!("{} leads out of it", named.display()),
        }
    }
    let path: PathBuf = parts.iter().skip(usize::from(strip)).collect();
    Ok((!path.as_os_str().is_empty()).then_some(path))
}

/// Whether a link at `path` to `target` stays inside: a relative target that
/// climbs (`..`) only at its start, and no higher than the folder. A `..`
/// after a name could step out of where another link leads.
fn stays_in(path: &Path, target: &Path) -> bool {
    let depth = path.components().count() - 1;
    let mut climbed = 0;
    let mut named = false;
    for part in target.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(_) => named = true,
            Component::ParentDir if !named => climbed += 1,
            _ => return false,
        }
    }
    climbed <= depth && !target.as_os_str().is_empty()
}

fn parent(path: &Path) -> anyhow::Result<()> {
    let above = path.parent().context("a file with no folder")?;
    std::fs::create_dir_all(above).with_context(|| format!("making {}", above.display()))
}

/// A new file at `path`, never one that is there: run by all when it is a
/// program, and never anyone else's to write, nor set-user-id.
fn create(path: &Path, executable: bool) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(if executable { 0o755 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = executable;
    options.open(path)
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(not(unix))]
fn link(_target: &Path, _at: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("links are unpacked on Unix alone"))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    struct Item<'a> {
        name: &'a str,
        kind: EntryType,
        mode: u32,
        link: &'a str,
        body: &'a [u8],
    }

    fn file<'a>(name: &'a str, body: &'a [u8]) -> Item<'a> {
        Item { name, kind: EntryType::Regular, mode: 0o644, link: "", body }
    }

    fn linked<'a>(name: &'a str, kind: EntryType, link: &'a str) -> Item<'a> {
        Item { name, kind, mode: 0o777, link, body: b"" }
    }

    /// An archive of `items`, their names put in as they are (`..` and all).
    fn archive(dir: &Path, items: &[Item<'_>]) -> PathBuf {
        let mut out = Vec::new();
        for item in items {
            let mut header = tar::Header::new_ustar();
            let raw = header.as_old_mut();
            raw.name[..item.name.len()].copy_from_slice(item.name.as_bytes());
            raw.linkname[..item.link.len()].copy_from_slice(item.link.as_bytes());
            header.set_entry_type(item.kind);
            header.set_mode(item.mode);
            header.set_size(item.body.len() as u64);
            header.set_cksum();
            out.extend_from_slice(header.as_bytes());
            out.extend_from_slice(item.body);
            out.resize(out.len().next_multiple_of(512), 0);
        }
        out.resize(out.len() + 1024, 0);
        let path = dir.join("a.tar.gz");
        let mut gz = flate2::write::GzEncoder::new(std::fs::File::create(&path).unwrap(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &out).unwrap();
        gz.finish().unwrap();
        path
    }

    fn unpacked(items: &[Item<'_>], strip: bool, most: Most) -> (tempfile::TempDir, anyhow::Result<()>) {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("in/out");
        std::fs::create_dir_all(&dest).unwrap();
        let said = unpack(&archive(dir.path(), items), &dest, strip, most);
        (dir, said)
    }

    #[test]
    fn a_release_is_unpacked_as_it_was_packed() {
        let items = [
            Item { name: "pkg/", kind: EntryType::Directory, mode: 0o777, link: "", body: b"" },
            Item { name: "pkg/zeron", kind: EntryType::Regular, mode: 0o6777, link: "", body: b"program" },
            file("./pkg/share/a/b.txt", b"text"),
            file("pkg/._zeron", b"attributes"),
            linked("pkg/share/link", EntryType::Symlink, "../zeron"),
            linked("pkg/Current", EntryType::Symlink, "share/a"),
        ];
        let (dir, said) = unpacked(&items, true, RELEASE);
        said.unwrap();
        let out = dir.path().join("in/out");
        assert_eq!(std::fs::read(out.join("share/link")).unwrap(), b"program");
        assert_eq!(std::fs::read(out.join("Current/b.txt")).unwrap(), b"text");
        assert!(!out.join("._zeron").exists());
        let mode = |name: &str| std::fs::metadata(out.join(name)).unwrap().permissions().mode() & 0o7777;
        assert_eq!((mode("zeron") & 0o7022, mode("zeron") & 0o100, mode("share/a/b.txt") & 0o111), (0, 0o100, 0), "no set-user-id, nor anyone else's to write");
    }

    #[test]
    fn nothing_leaves_the_folder() {
        for (what, items) in [
            ("a path up", vec![file("../../evil", b"x")]),
            ("a path up inside", vec![file("pkg/../../evil", b"x")]),
            ("a whole path", vec![file("/tmp/zeron-evil", b"x")]),
            ("a whole link", vec![linked("l", EntryType::Symlink, "/etc/passwd")]),
            ("a link up", vec![linked("l", EntryType::Symlink, "../evil")]),
            ("a link up from a folder", vec![linked("a/l", EntryType::Symlink, "../../evil")]),
            ("a link through a link", vec![linked("a/up", EntryType::Symlink, ".."), linked("l", EntryType::Symlink, "a/up/../evil")]),
            ("a link to nothing", vec![linked("l", EntryType::Symlink, "")]),
            ("a file through a link", vec![linked("a", EntryType::Symlink, "b"), file("a/evil", b"x")]),
            ("a link through a link's name", vec![linked("a", EntryType::Symlink, "b"), linked("a/l", EntryType::Symlink, "c")]),
            ("a link in a file's place", vec![linked("a", EntryType::Symlink, "b"), file("a", b"x")]),
            ("a hard link", vec![linked("l", EntryType::Link, "zeron")]),
            ("a device", vec![linked("d", EntryType::Char, "")]),
            ("a pipe", vec![linked("p", EntryType::Fifo, "")]),
            ("a file twice", vec![file("a", b"x"), file("a", b"y")]),
        ] {
            let (dir, said) = unpacked(&items, false, RELEASE);
            assert!(said.is_err(), "{what}");
            // Nothing beside the archive and the folder it was given.
            let beside: Vec<_> = std::fs::read_dir(dir.path()).unwrap().chain(std::fs::read_dir(dir.path().join("in")).unwrap()).flatten().map(|e| e.file_name()).collect();
            assert_eq!(beside.len(), 3, "{what}: {beside:?}");
        }
        assert!(!Path::new("/tmp/zeron-evil").exists());
    }

    /// A `.zip` made by `write`, unpacked.
    fn unzipped(most: Most, write: impl FnOnce(&mut zip::ZipWriter<std::fs::File>)) -> (tempfile::TempDir, anyhow::Result<()>) {
        let dir = tempfile::tempdir().unwrap();
        let (archive, dest) = (dir.path().join("a.zip"), dir.path().join("in/out"));
        std::fs::create_dir_all(&dest).unwrap();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        write(&mut zip);
        zip.finish().unwrap();
        let said = unpack_zip(&archive, &dest, most);
        (dir, said)
    }

    fn zipped(zip: &mut zip::ZipWriter<std::fs::File>, name: &str, body: &[u8]) {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(zip, body).unwrap();
    }

    #[test]
    fn a_windows_package_is_unpacked_as_it_was_packed() {
        let (dir, said) = unzipped(RELEASE, |zip| {
            zipped(zip, "zeron.exe", b"program");
            zip.add_directory("beta/1.2.3/ui", zip::write::SimpleFileOptions::default()).unwrap();
            zipped(zip, "beta\\1.2.3\\ui\\app.luau", b"text");
            zipped(zip, "beta/1.2.3/engine/zeron.exe", &vec![7u8; 100_000]);
        });
        said.unwrap();
        let out = dir.path().join("in/out");
        assert_eq!(std::fs::read(out.join("zeron.exe")).unwrap(), b"program");
        assert_eq!(std::fs::read(out.join("beta/1.2.3/ui/app.luau")).unwrap(), b"text");
        assert_eq!(std::fs::read(out.join("beta/1.2.3/engine/zeron.exe")).unwrap().len(), 100_000);
    }

    #[test]
    fn nothing_of_a_windows_package_leaves_the_folder() {
        for name in ["../../evil", "..\\..\\evil", "a/../../evil", "/tmp/zeron-evil", "\\evil", "\\\\host\\share\\evil", "C:evil", "C:\\evil", "zeron.exe:stream", "a/NUL", "com1.txt", "evil.", "evil ", "a\nb"] {
            let (dir, said) = unzipped(RELEASE, |zip| zipped(zip, name, b"x"));
            assert!(said.is_err(), "{name:?}");
            let beside = std::fs::read_dir(dir.path()).unwrap().chain(std::fs::read_dir(dir.path().join("in")).unwrap()).count();
            assert_eq!(beside, 3, "{name:?}");
        }
        for target in ["zeron.exe", "../evil", "/etc/passwd"] {
            let (_dir, said) = unzipped(RELEASE, |zip| zip.add_symlink("link", target, zip::write::SimpleFileOptions::default()).unwrap());
            assert!(said.unwrap_err().to_string().contains("not a file or a folder"), "{target}");
        }
        // A folder in a file's place, and more than a release holds.
        assert!(unzipped(RELEASE, |zip| { zipped(zip, "a", b"x"); zipped(zip, "a/b", b"x") }).1.is_err());
        let small = Most { bytes: 10, entries: 2 };
        assert!(unzipped(small, |zip| zipped(zip, "a", &[0; 11])).1.is_err());
        assert!(unzipped(small, |zip| { zipped(zip, "a", &[0; 6]); zipped(zip, "b", &[0; 6]) }).1.is_err());
        assert!(unzipped(small, |zip| ["a", "b", "c"].iter().for_each(|name| zipped(zip, name, b""))).1.is_err());
        assert!(unzipped(small, |zip| zipped(zip, "a", &[0; 10])).1.is_ok());
    }

    #[test]
    fn no_more_is_unpacked_than_a_release_holds() {
        let big = vec![0u8; 100_000];
        let most = Most { bytes: 50_000, entries: 10 };
        assert!(unpacked(&[file("a", &big)], false, most).1.is_err());
        let small = Most { bytes: 1 << 20, entries: 2 };
        assert!(unpacked(&[file("a", b"1"), file("b", b"2"), file("c", b"3")], false, small).1.is_err());
        assert!(unpacked(&[file("a", b"1"), file("b", b"2")], false, small).1.is_ok());
        // Names alone, without end, are bounded too.
        let names: Vec<String> = (0..200).map(|n| format!("f{n}")).collect();
        let items: Vec<Item<'_>> = names.iter().map(|name| file(name, b"")).collect();
        assert!(unpacked(&items, false, Most { bytes: 20_000, entries: 1_000 }).1.is_err());
    }
}
