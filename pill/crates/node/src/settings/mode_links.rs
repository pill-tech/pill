//! What a mode's home ([`super::prepare_mode_home`]) has on Windows where it
//! has symbolic links on Unix. Windows makes a symbolic link only for an
//! administrator or with Developer Mode on (error 1314 otherwise), so an
//! ordinary person's node makes none:
//!
//! - **A folder** is linked with a junction ([`junction`]), which needs no
//!   right but to write where it is made. A junction names its target in
//!   full, so a home moved elsewhere has its junctions made again at the
//!   next run.
//!   A shared folder that is itself a link (moved to another drive, say) is
//!   never linked on: each mode then has a folder of its own, warned of once.
//! - **A file** is linked with a hard link ([`link_file`]): a second name of
//!   the same file, so what is written in place through either name is in
//!   both.
//!
//! A hard link is not a symbolic link in two ways, and both matter most for
//! a sign-in:
//!
//! - **It names a file, not a name.** Once the shared file is replaced (as
//!   the node writes every file: beside it, then moved onto it), the mode's
//!   name still has the old one. Once the shared file is taken away (a grant
//!   taken back, a person signing out), the old one lives on under the
//!   mode's name. So the file linked under each name is noted by its
//!   identity ([`NOTES`]), always before it is there: one that is still that
//!   file, and no longer the shared one, is an old link, pointed at the
//!   shared file again or taken away, and never mistaken for a sign-in the
//!   harness wrote, which would bring back one that was taken back. Where
//!   the notes cannot be told, no sign-in is taken as the harness's
//!   ([`known`]). What replaces or takes away the shared sign-in itself does
//!   so through [`replacing`] and [`withdraw`], so a harness already running
//!   reads the new one, or none, at once.
//! - **It cannot lead to a file that is not there.** None is made then: what
//!   the harness writes under the name is a file of its own, kept as any
//!   other at the next run ([`super::adopt_account_token`]).
//!
//! A thread's own home over a mode's (`crate::harness_tools`' overlays) is
//! linked to it the same way ([`link_apart`]), and what replaces or takes
//! away a shared sign-in reaches those too.
//!
//! Everything here that links a sign-in runs under the grants' write lock.
//! All but the junction itself is built and tested on every system.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use pill_platform::sealed_root::{self, FileIdentity};
use pill_platform::storage::{OsStorage, PrivateStorage};

/// In each folder with hard links, the identity of the file linked under
/// each name (two while a link is pointed again: the old one's and the new
/// one's). Its name starts with a `.`, which no mode's home links, moves or
/// takes away.
const NOTES: &str = super::LINK_NOTES;

/// The files that hold a sign-in.
const SIGN_INS: [&str; 2] = [super::CODEX_SIGN_IN[0], super::ANTIGRAVITY_TOKEN];

/// Whether `one` and `other` name one file of a folder: Windows opens it by
/// its name in any letters.
fn same_name(one: &str, other: &str) -> bool {
    one == other || (cfg!(windows) && one.eq_ignore_ascii_case(other))
}

/// Windows' `ERROR_UNTRUSTED_MOUNT_POINT`: this process may not follow a
/// junction an ordinary person made.
const UNTRUSTED: i32 = 448;

fn said(at: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |err| format!("{}: {err}", at.display())
}

/// `Ok(None)` where there was nothing.
fn if_there<T>(done: std::io::Result<T>) -> std::io::Result<Option<T>> {
    match done {
        Ok(done) => Ok(Some(done)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Whether `err` says another program has the file or folder open.
pub(crate) fn in_use(err: &std::io::Error) -> bool {
    // ERROR_ACCESS_DENIED (a folder with an open file in it, moved),
    // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION.
    cfg!(windows) && matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

/// `done`, tried again for about half a second while another program (a
/// virus scanner, an indexer) has the file open: Windows' alone.
pub(super) fn patiently<T>(mut done: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut wait = std::time::Duration::from_millis(10);
    loop {
        match done() {
            Err(err) if in_use(&err) && wait.as_millis() < 500 => std::thread::sleep(wait),
            done => return done,
        }
        wait *= 2;
    }
}

/// The file at `at` taken away; nothing there is nothing to do.
fn take_away(at: &Path) -> Result<(), String> {
    if_there(patiently(|| std::fs::remove_file(at))).map(drop).map_err(said(at))
}

/// [`take_away`] for a link the node made beside its place, where a run goes
/// on whatever comes of it: another program that has it open may keep it from
/// being taken away for now. The next link, take-back or sweep does.
fn tidy(beside: &Path) {
    if let Err(why) = take_away(beside) {
        tracing::warn!("a link made on the way could not be taken away yet: {why}");
    }
}

/// The file at `at` itself: none where there is nothing, or a link.
fn identity(at: &Path) -> Result<Option<FileIdentity>, String> {
    if_there(FileIdentity::of_path_unless_link(at)).map(Option::flatten).map_err(said(at))
}

/// Whether a folder itself, no link to one, is at `at`.
fn is_folder(at: &Path) -> Result<bool, String> {
    let meta = if_there(std::fs::symlink_metadata(at)).map_err(said(at))?;
    Ok(meta.is_some_and(|meta| meta.is_dir() && !sealed_root::is_link(&meta)))
}

// ------------------------------------------------------------------ notes

fn noted_as(id: FileIdentity) -> String {
    format!("{:x}-{:x}", id.volume, id.file)
}

/// `at`'s folder and its name there.
fn split(at: &Path) -> Result<(&Path, String), String> {
    match (at.parent(), at.file_name()) {
        (Some(dir), Some(name)) => Ok((dir, name.to_string_lossy().into_owned())),
        _ => Err(format!("{}: not a name in a folder", at.display())),
    }
}

type Notes = BTreeMap<String, Vec<String>>;

/// `dir`'s notes: none where there are none yet. Ones that cannot be read
/// are an error, never none: what they say of a sign-in would be lost, and
/// the next note written would lose it for good. Ones that say nothing (not
/// written by the node: it writes them whole) are begun again, and every
/// sign-in in `dir` goes with them: which of them was taken back can no
/// longer be told, and the shared one is linked again. A folder of a
/// sign-in's name is none, and is left.
fn known(dir: &Path) -> Result<Notes, String> {
    let file = dir.join(NOTES);
    let Some(text) = if_there(patiently(|| std::fs::read(&file))).map_err(said(&file))? else { return Ok(Notes::new()) };
    if let Ok(notes) = serde_json::from_slice(&text) {
        return Ok(notes);
    }
    tracing::warn!(at = %file.display(), "the notes of a mode's home's links say nothing: begun again, its sign-ins linked again");
    for name in SIGN_INS {
        let at = dir.join(name);
        let beside = beside(&at)?;
        if !is_folder(&beside)? {
            take_away(&beside)?;
        }
        if !is_folder(&at)? && identity(&at)?.is_some() {
            take_away(&at)?;
        }
    }
    take_away(&file)?;
    Ok(Notes::new())
}

/// Notes `ids`, and no other, as the files linked at `at`.
fn note(at: &Path, ids: &[FileIdentity]) -> Result<(), String> {
    let (dir, name) = split(at)?;
    let before = known(dir)?;
    let mut notes = before.clone();
    notes.retain(|noted, _| !same_name(noted, &name));
    if !ids.is_empty() {
        notes.insert(name, ids.iter().copied().map(noted_as).collect());
    }
    if notes == before {
        return Ok(());
    }
    let (file, new) = (dir.join(NOTES), dir.join(format!("{NOTES}.new")));
    let body = serde_json::to_string(&notes).map_err(|err| err.to_string())?;
    take_away(&new)?;
    let written = OsStorage.create_file_private(&new).and_then(|mut out| std::io::Write::write_all(&mut out, body.as_bytes())).and_then(|()| OsStorage.replace_atomic(&new, &file));
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written.map_err(said(&file))
}

/// The node's link at `at` taken away, and its note with it.
fn unlink(at: &Path) -> Result<(), String> {
    super::remove_entry(at)?;
    note(at, &[])
}

// ------------------------------------------------------------------ files

/// What is at a name that should lead to a shared one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Here {
    Nothing,
    /// A junction or a symbolic link.
    Link,
    /// The shared file itself, by its second name.
    Shared,
    /// The file the node linked there before, no longer the shared one.
    Old(FileIdentity),
    /// The harness's own file or folder.
    Own,
}

fn look(at: &Path, shared: &Path) -> Result<Here, String> {
    let (dir, name) = split(at)?;
    let notes = known(dir)?;
    let Some(meta) = if_there(std::fs::symlink_metadata(at)).map_err(said(at))? else { return Ok(Here::Nothing) };
    if sealed_root::is_link(&meta) {
        return Ok(Here::Link);
    }
    if !meta.is_file() {
        return Ok(Here::Own);
    }
    let Some(here) = identity(at)? else { return Ok(Here::Nothing) };
    if identity(shared)? == Some(here) {
        return Ok(Here::Shared);
    }
    let noted = noted_as(here);
    if !notes.iter().any(|(of, ids)| same_name(of, &name) && ids.contains(&noted)) {
        return Ok(Here::Own);
    }
    // An old link to a sign-in is never the harness's, whatever its time: a
    // process that still had it open may have renewed an account the member
    // has left since.
    if SIGN_INS.iter().any(|sign_in| same_name(sign_in, &name)) {
        return Ok(Here::Old(here));
    }
    // Any other file written in place since the shared one was replaced (by
    // a process that still had the old one) is the harness's, never thrown
    // away unread.
    let written_since = match if_there(std::fs::symlink_metadata(shared)).map_err(said(shared))? {
        Some(theirs) => matches!((meta.modified(), theirs.modified()), (Ok(mine), Ok(theirs)) if mine > theirs),
        None => false,
    };
    Ok(if written_since { Here::Own } else { Here::Old(here) })
}

/// Whether what is at `at` is the harness's own, not the node's link to
/// `shared` (nor nothing). An old link to a shared file that is gone is
/// taken away, never given as the harness's: what it holds was taken away
/// with it. So is an empty folder in the place of a shared one, which holds
/// nothing to keep (a junction half made leaves one).
pub(crate) fn is_own(at: &Path, shared: &Path) -> Result<bool, String> {
    match look(at, shared)? {
        Here::Nothing | Here::Link | Here::Shared => Ok(false),
        Here::Old(_) => {
            if if_there(std::fs::symlink_metadata(shared)).map_err(said(shared))?.is_none() {
                unlink(at)?;
                tracing::info!(at = %at.display(), "a mode's home still had a file its shared home no longer has: taken away");
            }
            Ok(false)
        }
        Here::Own => Ok(!(std::fs::symlink_metadata(at).is_ok_and(|meta| meta.is_dir()) && shared.is_dir() && std::fs::remove_dir(at).is_ok())),
    }
}

/// `at` made the shared file `shared`'s second name, or pointed at it again.
/// Never over something of the harness's own (false: left as it is). Where
/// `shared` is not there nothing is made, and an old link to it is taken
/// away.
pub(crate) fn link_file(at: &Path, shared: &Path) -> Result<bool, String> {
    let here = look(at, shared)?;
    link_from(at, shared, here)
}

fn link_from(at: &Path, shared: &Path, here: Here) -> Result<bool, String> {
    // One left by a node stopped part way: another name of a file that may
    // be taken back since.
    tidy(&beside(at)?);
    if here == Here::Own {
        return Ok(false);
    }
    let there = if_there(std::fs::symlink_metadata(shared)).map_err(said(shared))?;
    if there.as_ref().is_some_and(|meta| sealed_root::is_link(meta) || !meta.is_file()) {
        // A second name of a link would lead elsewhere than the link does.
        return Ok(false);
    }
    match (identity(shared)?, here) {
        (Some(id), Here::Shared) => note(at, &[id]).map(|()| true),
        (Some(_), _) => place(at, shared, here),
        (None, Here::Nothing) => Ok(true),
        (None, _) => unlink(at).map(|()| true),
    }
}

/// Where a new link is made before it is given its name. One name for each,
/// so one left by a node stopped part way is always found again.
fn beside(at: &Path) -> Result<PathBuf, String> {
    let (dir, name) = split(at)?;
    Ok(dir.join(format!(".{name}.pill-link")))
}

/// Whether `name`, in a mode's home, is a link to the sign-in `of` that a
/// node stopped part way left ([`beside`]).
pub(crate) fn left_beside(name: &str, of: &str) -> bool {
    name.strip_prefix('.').and_then(|name| name.strip_suffix(".pill-link")) == Some(of)
}

/// A link to `shared` put at `at`, where `here` is. Made beside it and noted
/// first, so whenever the node stops, a file at `at` that the node linked is
/// noted as such. An old link is replaced in one step, so a harness reading
/// it meanwhile finds one or the other; something of the harness's own put
/// there since it was looked at is kept (false).
fn place(at: &Path, shared: &Path, here: Here) -> Result<bool, String> {
    let beside = beside(at)?;
    match patiently(|| std::fs::hard_link(shared, &beside)) {
        Ok(()) => {}
        // One that could not be taken away, and is what would be made.
        Err(err) if err.kind() == ErrorKind::AlreadyExists && identity(&beside)?.is_some_and(|left| identity(shared).is_ok_and(|shared| shared == Some(left))) => {}
        // Gone since it was looked at: so goes the old link.
        Err(err) if err.kind() == ErrorKind::NotFound => return unlink(at).map(|()| true),
        Err(err) => return Err(format!("{}: {err}", beside.display())),
    }
    let done = (|| {
        let now = identity(&beside)?.ok_or_else(|| format!("{}: gone as it was made", beside.display()))?;
        if let Here::Old(old) = here {
            note(at, &[old, now])?;
            if identity(at)?.is_some_and(|here| here != old) {
                return Ok(false);
            }
            patiently(|| std::fs::rename(&beside, at)).map_err(said(at))?;
        } else {
            note(at, &[now])?;
            if here == Here::Link {
                super::remove_entry(at)?;
            }
            match patiently(|| std::fs::hard_link(&beside, at)) {
                Ok(()) => {}
                // Made there meanwhile.
                Err(err) if err.kind() == ErrorKind::AlreadyExists => return Ok(look(at, shared)? == Here::Shared),
                Err(err) => return Err(format!("{}: {err}", at.display())),
            }
        }
        note(at, &[now]).map(|()| true)
    })();
    tidy(&beside);
    done
}

/// Runs `replace`, which puts another file in the place of `shared`, then
/// points each of `links` at the new one: a harness reading its mode's home
/// (or a thread's own over it) while it runs finds what it would through a
/// symbolic link. One of the harness's own there is left for the next run to
/// look at. Where one cannot be pointed again it is taken away: better no
/// sign-in than the one before.
/// Whatever comes of them, what `replace` gave is given: the shared file is
/// the new one by then, and its caller must know it (a grant written and not
/// noted could not be taken back). An old link left is known for one by the
/// next run and by [`withdraw`].
pub(super) fn replacing<T>(links: &[PathBuf], shared: &Path, replace: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    // The shared one by its identity: once replaced, nothing else says so.
    let was = |at: &Path| look(at, shared).and_then(|here| if here == Here::Shared { Ok(identity(at)?.map_or(here, Here::Old)) } else { Ok(here) });
    let before: Vec<_> = links.iter().map(|at| was(at)).collect();
    let done = replace()?;
    for (at, before) in links.iter().zip(before) {
        point_again(at, shared, before);
    }
    Ok(done)
}

/// `at`, where `before` was, pointed at `shared` once that is another file
/// ([`replacing`]).
fn point_again(at: &Path, shared: &Path, before: Result<Here, String>) {
    let own = before == Ok(Here::Own);
    let linked = before.and_then(|before| {
        // One written over in place is still the shared one.
        let now = look(at, shared)?;
        link_from(at, shared, if now == Here::Shared { now } else { before })
    });
    if let Err(why) = linked {
        tracing::warn!(at = %at.display(), "a mode's home could not be given the new shared file: the old one is taken away until its next run: {why}");
        if !own && let Err(why) = super::remove_entry(at) {
            tracing::warn!("nor could the old one be taken away: {why}");
        }
    }
}

/// Takes the node's link to `shared` away from `at`, before `shared` itself
/// is: a grant taken back leaves nothing of it under another name. One of
/// the harness's own is left, as on Unix; where that cannot be told, it goes.
pub(super) fn withdraw(at: &Path, shared: &Path) -> Result<(), String> {
    let left = take_away(&beside(at)?);
    match look(at, shared) {
        Ok(Here::Nothing | Here::Own) => {}
        Ok(Here::Link | Here::Shared | Here::Old(_)) => {
            super::remove_entry(at)?;
            // A note of a file that is gone does no harm.
            let _ = note(at, &[]);
        }
        Err(why) => {
            tracing::warn!(at = %at.display(), "what a mode's home has of a sign-in taken back could not be told, and is taken away: {why}");
            super::remove_entry(at)?;
        }
    }
    left
}

/// What a node stopped part way left beside `at` ([`beside`]) taken away: a
/// thread's own home read through the gateway keeps no name of a sign-in.
#[cfg(windows)]
pub(crate) fn clear_beside(at: &Path) -> Result<(), String> {
    take_away(&beside(at)?)
}

/// Forgets what was linked at `at`, taken away since: nothing put there
/// later is the node's link.
#[cfg(windows)]
pub(crate) fn forget(at: &Path) -> Result<(), String> {
    note(at, &[])
}

/// Whether the node's link to `shared` is at `at`: the shared file itself,
/// or one it was before. True too where that cannot be told, for what
/// replaces or takes back the shared one then takes away what is there. Never
/// where there is nothing, or something of the harness's own.
pub(crate) fn is_linked(at: &Path, shared: &Path) -> bool {
    matches!(look(at, shared), Ok(Here::Shared | Here::Old(_)) | Err(_))
}

/// Whether the node's link at `at` is to a file that is no longer `shared`,
/// or that cannot be told.
#[cfg(windows)]
pub(super) fn is_old(at: &Path, shared: &Path) -> bool {
    matches!(look(at, shared), Ok(Here::Old(_)) | Err(_))
}

// ---------------------------------------------------------------- folders

/// The shared path that `target`, relative to `at`'s folder, names: always
/// in the harness's own home (the folder above `.modes`) and never in a
/// mode's.
fn shared_of(at: &Path, target: &Path) -> Result<PathBuf, String> {
    let refused = || format!("{}: a mode's home links only to its own shared home, not to {}", at.display(), target.display());
    let modes = at.ancestors().skip(1).find(|dir| dir.file_name().is_some_and(|name| name == super::MODE_HOMES)).ok_or_else(refused)?;
    let home = modes.parent().ok_or_else(refused)?;
    let mut shared = at.parent().ok_or_else(refused)?.to_path_buf();
    for part in target.components() {
        match part {
            Component::ParentDir if shared.pop() => {}
            Component::Normal(name) => shared.push(name),
            _ => return Err(refused()),
        }
    }
    if shared == home || !shared.starts_with(home) || shared.starts_with(modes) {
        return Err(refused());
    }
    Ok(shared)
}

/// `path` as a junction names it: `X:\…`, on a drive of this machine. A
/// junction cannot lead to a network share.
fn plain(path: &Path) -> std::io::Result<String> {
    let (drive, parts) = sealed_root::windows_absolute(path)?;
    Ok(format!("{drive}:\\{}", parts.join("\\")))
}

/// What `FSCTL_SET_REPARSE_POINT` is given to make a folder a junction to
/// `target` ([`plain`]): `REPARSE_DATA_BUFFER`'s mount point form (ntifs.h),
/// the path as the system reads it (`\??\X:\…`), then as it is shown.
fn junction_data(target: &str) -> std::io::Result<Vec<u8>> {
    /// `IO_REPARSE_TAG_MOUNT_POINT`.
    const TAG: u32 = 0xA000_0003;
    /// `MAXIMUM_REPARSE_DATA_BUFFER_SIZE`.
    const MOST: usize = 16 * 1024;
    let shown: Vec<u16> = target.encode_utf16().collect();
    let read: Vec<u16> = r"\??\".encode_utf16().chain(shown.iter().copied()).collect();
    // Each path ends in a NUL its length leaves out; four u16s say where
    // each is; eight bytes come before those.
    let paths = (read.len() + 1 + shown.len() + 1) * 2;
    if 8 + 8 + paths > MOST {
        return Err(std::io::Error::new(ErrorKind::InvalidInput, "too long a path for a junction"));
    }
    let short = |len: usize| (len as u16).to_le_bytes();
    let mut data = Vec::with_capacity(8 + 8 + paths);
    data.extend(TAG.to_le_bytes());
    data.extend(short(8 + paths));
    data.extend(short(0));
    data.extend(short(0));
    data.extend(short(read.len() * 2));
    data.extend(short((read.len() + 1) * 2));
    data.extend(short(shown.len() * 2));
    for unit in read.iter().chain(&[0]).chain(&shown).chain(&[0]) {
        data.extend(unit.to_le_bytes());
    }
    Ok(data)
}

/// Why a link this process may not follow is refused, in words that say what
/// to do; any other failure as the system says it.
fn not_followed(at: &Path, err: &std::io::Error) -> String {
    if err.raw_os_error() == Some(UNTRUSTED) {
        return format!(
            "{}: Windows does not let Pill follow the folder links it makes, because it was started from a program that forbids it, such as an SSH session or an installer. Quit Pill and start it from the Start menu. (os error {UNTRUSTED})",
            at.display()
        );
    }
    format!("{}: {err}", at.display())
}

/// [`super::link_to`] on Windows: a junction to a shared folder, a hard link
/// to a shared file.
#[cfg(windows)]
pub(super) fn link_to(at: &Path, target: &Path) -> Result<bool, String> {
    let shared = shared_of(at, target)?;
    match std::fs::symlink_metadata(&shared) {
        // A link in the shared home may lead anywhere: never linked on.
        Ok(meta) if sealed_root::is_link(&meta) => Ok(false),
        Ok(meta) if meta.is_dir() => link_folder(at, &shared),
        Ok(_) => link_file(at, &shared),
        Err(err) if err.kind() == ErrorKind::NotFound => link_file(at, &shared),
        Err(err) => Err(not_followed(&shared, &err)),
    }
}

/// `at`, in a thread's own home, made a link to `to`, the same name in the
/// home that one reads as (its mode's): a junction where `to` is a folder or
/// the node's junction to one (its folder there or not), a hard link where it
/// is a file. As [`link_to`]: nothing is made where `to` is not there, and
/// never over something of the harness's own (false).
#[cfg(windows)]
pub(super) fn link_apart(at: &Path, to: &Path) -> Result<bool, String> {
    use std::os::windows::fs::FileTypeExt;
    match std::fs::metadata(to) {
        Ok(meta) if meta.is_dir() => link_folder(at, to),
        // A junction whose folder is gone, no file that is not there yet.
        Err(err) if err.kind() == ErrorKind::NotFound && std::fs::symlink_metadata(to).is_ok_and(|meta| meta.file_type().is_symlink_dir()) => link_folder(at, to),
        Ok(_) => link_file(at, to),
        Err(err) if err.kind() == ErrorKind::NotFound => link_file(at, to),
        Err(err) => Err(not_followed(to, &err)),
    }
}

/// `at` made a junction to the folder `shared`, or pointed at it again.
/// Never over a file, or a folder with anything in it (false: left as it
/// is). Refused where this process could not follow it.
#[cfg(windows)]
fn link_folder(at: &Path, shared: &Path) -> Result<bool, String> {
    let leads_there = || std::fs::read_link(at).ok().and_then(|now| plain(&now).ok()).is_some_and(|now| plain(shared).is_ok_and(|shared| shared == now));
    match if_there(std::fs::symlink_metadata(at)).map_err(said(at))? {
        None => {}
        Some(meta) if sealed_root::is_link(&meta) => {
            if leads_there() {
                return followed(at).map(|()| true);
            }
            super::remove_entry(at)?;
        }
        Some(meta) => {
            let cleared = meta.is_dir() && std::fs::remove_dir(at).is_ok();
            if !cleared {
                return Ok(false);
            }
        }
    }
    match junction(shared, at) {
        Ok(()) => followed(at).map(|()| true),
        Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(leads_there()),
        Err(err) => Err(format!("{}: {err}", at.display())),
    }
}

/// Whether this process may follow the junction at `at`: a process started
/// by one that turned Windows' redirection guard on (`sshd`, an installer)
/// may not, and neither may the harness it starts, whose own words for it
/// would say nothing of why. One that leads nowhere is no failure, as with a
/// symbolic link.
#[cfg(windows)]
pub(super) fn followed(at: &Path) -> Result<(), String> {
    if_there(std::fs::metadata(at)).map(drop).map_err(|err| not_followed(at, &err))
}

/// A junction made at `at`, where there is nothing, to the folder `target`
/// (a full path on a drive). Needs no privilege.
#[cfg(windows)]
pub(super) fn junction(target: &Path, at: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;

    /// Of winbase.h: a folder opened, and itself rather than where it leads.
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    /// Of winioctl.h.
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn DeviceIoControl(
            device: *mut core::ffi::c_void,
            code: u32,
            given: *const core::ffi::c_void,
            given_len: u32,
            out: *mut core::ffi::c_void,
            out_len: u32,
            returned: *mut u32,
            overlapped: *mut core::ffi::c_void,
        ) -> i32;
    }

    let data = junction_data(&plain(target)?)?;
    // Who may read it is its folder's to say, as for all that is made there.
    std::fs::create_dir(at)?;
    let made = (|| {
        let folder = std::fs::OpenOptions::new().write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(at)?;
        let mut returned = 0;
        // SAFETY: `folder` is held open for the call; `data` is alive for it
        // and as long as said; nothing is given back, and `returned` is a
        // u32 the call may write.
        let done = unsafe { DeviceIoControl(folder.as_raw_handle().cast(), FSCTL_SET_REPARSE_POINT, data.as_ptr().cast(), data.len() as u32, std::ptr::null_mut(), 0, &mut returned, std::ptr::null_mut()) };
        if done == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
    })();
    if made.is_err() {
        // Only while it is empty.
        let _ = std::fs::remove_dir(at);
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    struct Homes {
        dir: PathBuf,
        shared: PathBuf,
        at: PathBuf,
    }

    /// A harness's home with a shared `auth.json` (`body`, an hour old) and
    /// its account's mode home, nothing linked yet.
    fn homes(body: Option<&str>) -> Homes {
        let dir = std::env::temp_dir().join(format!("pill-mode-links-{}", uuid::Uuid::new_v4()));
        let mode = dir.join("codex/.modes/account");
        std::fs::create_dir_all(&mode).unwrap();
        let homes = Homes { shared: dir.join("codex/auth.json"), at: mode.join("auth.json"), dir };
        if let Some(body) = body {
            replace(&homes.shared, body, 3600);
        }
        homes
    }

    impl Drop for Homes {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    impl Homes {
        fn linked(body: &str) -> Homes {
            let homes = homes(Some(body));
            assert!(link_file(&homes.at, &homes.shared).unwrap());
            homes
        }

        fn same(&self) -> bool {
            identity(&self.at).unwrap().is_some() && identity(&self.at).unwrap() == identity(&self.shared).unwrap()
        }

        /// Everything in the mode's home but the notes.
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.at.parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).filter(|name| name != NOTES).collect();
            names.sort();
            names
        }
    }

    fn aged(at: &Path, by: u64) {
        std::fs::File::options().write(true).open(at).unwrap().set_modified(SystemTime::now() - Duration::from_secs(by)).unwrap();
    }

    /// `at` replaced whole, as the node and the harnesses do: written beside
    /// it and moved onto it. Last written `by` seconds ago.
    fn replace(at: &Path, body: &str, by: u64) {
        let beside = at.with_extension("beside");
        std::fs::write(&beside, body).unwrap();
        aged(&beside, by);
        std::fs::rename(&beside, at).unwrap();
    }

    fn read(at: &Path) -> String {
        std::fs::read_to_string(at).unwrap()
    }

    #[test]
    fn a_linked_file_is_one_file_under_both_names() {
        let homes = Homes::linked("one");
        assert!(homes.same());
        std::fs::write(&homes.at, "renewed in place").unwrap();
        assert_eq!(read(&homes.shared), "renewed in place");
        assert!(!is_own(&homes.at, &homes.shared).unwrap());
        assert!(link_file(&homes.at, &homes.shared).unwrap(), "linked already");
        assert_eq!(homes.names(), ["auth.json"]);
    }

    #[test]
    fn a_link_to_a_replaced_file_is_pointed_at_the_new_one() {
        let homes = Homes::linked("old");
        replace(&homes.shared, "new", 60);
        assert_eq!(read(&homes.at), "old", "a hard link does not follow");
        assert!(!is_own(&homes.at, &homes.shared).unwrap(), "the node's old link, not the harness's file");
        assert!(link_file(&homes.at, &homes.shared).unwrap());
        assert!(homes.same());
        assert_eq!(read(&homes.at), "new");
        // And again: the new one was noted.
        replace(&homes.shared, "newer", 30);
        assert!(!is_own(&homes.at, &homes.shared).unwrap());
        assert_eq!(homes.names(), ["auth.json"], "nothing left beside it");
    }

    /// The one that matters most: a sign-in taken away must not come back
    /// from the name the mode's home had for it.
    #[test]
    fn a_link_to_a_file_taken_away_is_never_the_harnesss_own() {
        let homes = Homes::linked("signed out");
        std::fs::remove_file(&homes.shared).unwrap();
        assert!(homes.at.exists());
        assert!(!is_own(&homes.at, &homes.shared).unwrap());
        assert!(!homes.at.exists(), "gone with it");
        let homes = Homes::linked("signed out");
        std::fs::remove_file(&homes.shared).unwrap();
        // Written to in place since, too.
        std::fs::write(&homes.at, "a renewal of it").unwrap();
        assert!(link_file(&homes.at, &homes.shared).unwrap());
        assert!(!homes.at.exists() && !homes.shared.exists());
    }

    #[test]
    fn a_file_the_harness_put_over_the_link_is_its_own() {
        let homes = Homes::linked("shared");
        replace(&homes.at, "renewed", 0);
        assert!(is_own(&homes.at, &homes.shared).unwrap());
        assert!(!link_file(&homes.at, &homes.shared).unwrap());
        assert_eq!((read(&homes.at).as_str(), read(&homes.shared).as_str()), ("renewed", "shared"));
        // Its own where there is no shared one, linked before or never.
        std::fs::remove_file(&homes.shared).unwrap();
        assert!(is_own(&homes.at, &homes.shared).unwrap());
        assert_eq!(read(&homes.at), "renewed");
    }

    /// But a sign-in: one renewed in an old link may be of an account the
    /// member has left.
    #[test]
    fn what_is_written_in_an_old_link_since_is_kept_unless_it_is_a_sign_in() {
        let homes = homes(None);
        let (at, shared) = (homes.at.with_file_name("history.jsonl"), homes.shared.with_file_name("history.jsonl"));
        for (at, shared, kept) in [(&at, &shared, true), (&homes.at, &homes.shared, false)] {
            replace(shared, "old", 3600);
            assert!(link_file(at, shared).unwrap());
            replace(shared, "new", 60);
            std::fs::write(at, "written in place").unwrap();
            assert_eq!(is_own(at, shared).unwrap(), kept);
            assert_eq!(link_file(at, shared).unwrap(), !kept);
            assert_eq!(read(at), if kept { "written in place" } else { "new" });
            assert_eq!(read(shared), "new");
        }
    }

    #[test]
    fn nothing_is_made_for_a_file_that_is_not_there() {
        let homes = homes(None);
        assert!(link_file(&homes.at, &homes.shared).unwrap());
        assert!(homes.names().is_empty() && !homes.shared.exists());
        // The first sign-in, written by the harness itself.
        std::fs::write(&homes.at, "first").unwrap();
        assert!(is_own(&homes.at, &homes.shared).unwrap());
    }

    #[test]
    fn a_file_replaced_while_the_harness_runs_is_there_at_once() {
        let homes = Homes::linked("lease 1");
        let given = replacing(std::slice::from_ref(&homes.at), &homes.shared, || {
            // Last written before the old one was: it is by its identity
            // that the link is known, never by its time.
            replace(&homes.shared, "lease 2", 7200);
            Ok(7)
        });
        assert_eq!(given, Ok(7));
        assert!(homes.same());
        assert_eq!(read(&homes.at), "lease 2");
        // Noted: taken away after, it does not come back.
        std::fs::remove_file(&homes.shared).unwrap();
        assert!(!is_own(&homes.at, &homes.shared).unwrap());
        assert!(homes.names().is_empty());
    }

    /// A thread's own home is a second one with a link: each is pointed at
    /// the new file, and one that has its own is left.
    #[test]
    fn a_file_replaced_is_there_in_every_home_that_links_it() {
        let homes = Homes::linked("lease 1");
        let apart = |thread: &str| {
            let at = homes.dir.join(thread).join("auth.json");
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            assert!(link_file(&at, &homes.shared).unwrap());
            at
        };
        let (linked, own) = (apart("thr_a"), apart("thr_b"));
        replace(&own, "its own", 0);
        let links = [homes.at.clone(), linked.clone(), own.clone()];
        replacing(&links, &homes.shared, || {
            replace(&homes.shared, "lease 2", 7200);
            Ok(())
        })
        .unwrap();
        assert!(homes.same());
        assert_eq!([read(&homes.at), read(&linked), read(&own)], ["lease 2", "lease 2", "its own"]);
        // Taken back: in none of them, but what the harness wrote itself.
        links.iter().for_each(|at| withdraw(at, &homes.shared).unwrap());
        assert_eq!([homes.at.exists(), linked.exists(), own.exists()], [false, false, true]);
    }

    #[test]
    fn a_first_sign_in_reaches_a_mode_home_made_before_it() {
        let homes = homes(None);
        assert!(link_file(&homes.at, &homes.shared).unwrap());
        replacing(std::slice::from_ref(&homes.at), &homes.shared, || {
            replace(&homes.shared, "granted", 0);
            Ok(())
        })
        .unwrap();
        assert!(homes.same());
    }

    #[test]
    fn replacing_leaves_the_harnesss_own_and_a_failed_write_changes_nothing() {
        let homes = Homes::linked("shared");
        assert_eq!(replacing(std::slice::from_ref(&homes.at), &homes.shared, || Err::<(), _>("full".to_owned())), Err("full".to_owned()));
        assert!(homes.same());
        // Written over in place: still one file.
        replacing(std::slice::from_ref(&homes.at), &homes.shared, || std::fs::write(&homes.shared, "in place").map_err(|err| err.to_string())).unwrap();
        assert!(homes.same());
        replace(&homes.at, "renewed", 0);
        replacing(std::slice::from_ref(&homes.at), &homes.shared, || {
            replace(&homes.shared, "granted", 0);
            Ok(())
        })
        .unwrap();
        assert_eq!((read(&homes.at).as_str(), read(&homes.shared).as_str()), ("renewed", "granted"));
    }

    #[test]
    fn a_sign_in_taken_back_leaves_no_other_name_of_it() {
        let homes = Homes::linked("lease");
        // As a node stopped while it pointed the link again leaves one.
        std::fs::hard_link(&homes.shared, beside(&homes.at).unwrap()).unwrap();
        withdraw(&homes.at, &homes.shared).unwrap();
        assert!(homes.names().is_empty(), "{:?}", homes.names());
        assert_eq!(read(&homes.shared), "lease", "the shared one is its caller's to take away");
        withdraw(&homes.at, &homes.shared).unwrap();
        // An old link goes too; the harness's own stays.
        assert!(link_file(&homes.at, &homes.shared).unwrap());
        replace(&homes.shared, "lease 2", 0);
        withdraw(&homes.at, &homes.shared).unwrap();
        assert!(!homes.at.exists());
        std::fs::write(&homes.at, "own").unwrap();
        withdraw(&homes.at, &homes.shared).unwrap();
        assert_eq!(read(&homes.at), "own");
    }

    #[test]
    fn a_folder_of_the_harnesss_own_is_kept_unless_it_is_empty() {
        let homes = homes(None);
        let (at, shared) = (homes.at.with_file_name("sessions"), homes.shared.with_file_name("sessions"));
        std::fs::create_dir(&at).unwrap();
        assert!(is_own(&at, &shared).unwrap(), "no shared one: moved there, empty or not");
        std::fs::create_dir(&shared).unwrap();
        std::fs::write(at.join("one"), "1").unwrap();
        assert!(is_own(&at, &shared).unwrap());
        assert!(!link_file(&at, &shared).unwrap());
        std::fs::remove_file(at.join("one")).unwrap();
        assert!(!is_own(&at, &shared).unwrap());
        assert!(!at.exists() && shared.is_dir());
    }

    /// Notes that cannot be read say nothing of whose a sign-in is: it is
    /// never taken as the harness's, and what is taken back goes.
    #[test]
    fn with_notes_that_cannot_be_read_no_sign_in_is_kept() {
        let unread = |homes: &Homes| {
            let notes_at = homes.at.with_file_name(NOTES);
            let _ = std::fs::remove_file(&notes_at);
            // A folder in its place: there, and not to be read.
            std::fs::create_dir_all(notes_at.join("x")).unwrap();
        };
        let homes = Homes::linked("lease");
        OsStorage.check_private(&homes.at.with_file_name(NOTES)).unwrap();
        unread(&homes);
        replace(&homes.shared, "lease 2", 0);
        assert!(is_own(&homes.at, &homes.shared).is_err());
        assert!(link_file(&homes.at, &homes.shared).is_err());
        // Another file's note never takes their place.
        assert!(note(&homes.at.with_file_name("history.jsonl"), &[identity(&homes.shared).unwrap().unwrap()]).is_err());
        // A grant is written all the same, and said to be; the old one goes.
        let given = replacing(std::slice::from_ref(&homes.at), &homes.shared, || {
            replace(&homes.shared, "lease 3", 0);
            Ok(3)
        });
        assert_eq!(given, Ok(3));
        assert!(!homes.at.exists());
        // Taken back.
        let homes = Homes::linked("lease");
        unread(&homes);
        withdraw(&homes.at, &homes.shared).unwrap();
        assert!(!homes.at.exists());
    }

    #[test]
    fn notes_that_say_nothing_are_begun_again_without_the_sign_ins() {
        let homes = Homes::linked("taken back");
        let history = homes.at.with_file_name("history.jsonl");
        std::fs::write(&history, "kept").unwrap();
        std::fs::hard_link(&homes.shared, beside(&homes.at).unwrap()).unwrap();
        std::fs::remove_file(&homes.shared).unwrap();
        std::fs::write(homes.at.with_file_name(NOTES), "{ not json").unwrap();
        // Another file looked at first: the sign-in goes all the same.
        assert!(is_own(&history, &homes.shared.with_file_name("history.jsonl")).unwrap());
        assert_eq!(homes.names(), ["history.jsonl"]);
        assert!(!is_own(&homes.at, &homes.shared).unwrap());
        replace(&homes.shared, "new", 0);
        assert!(link_file(&homes.at, &homes.shared).unwrap());
        assert!(homes.same());
    }

    /// A folder where a sign-in goes holds none: it is left, and the notes are
    /// begun again all the same.
    #[test]
    fn notes_that_say_nothing_are_begun_again_past_a_folder_of_a_sign_ins_name() {
        let homes = homes(Some("shared"));
        let token = homes.at.with_file_name(super::super::ANTIGRAVITY_TOKEN);
        for folder in [&homes.at, &beside(&homes.at).unwrap()] {
            std::fs::create_dir_all(folder.join("x")).unwrap();
        }
        std::fs::write(&token, "taken back").unwrap();
        std::fs::write(homes.at.with_file_name(NOTES), "{ not json").unwrap();
        assert!(is_own(&homes.at, &homes.shared).unwrap(), "the folder is not the node's");
        assert!(homes.at.join("x").is_dir());
        assert!(!token.exists(), "the sign-in beside it goes");
        assert!(!homes.at.with_file_name(NOTES).exists());
    }

    /// One file by its name in any letters: known for the node's link, and for
    /// a sign-in, whichever it was noted under.
    #[cfg(windows)]
    #[test]
    fn a_link_is_known_by_its_name_in_any_letters() {
        let homes = Homes::linked("lease 1");
        let other = homes.at.with_file_name("AUTH.json");
        replace(&homes.shared, "lease 2", 3600);
        std::fs::write(&other, "renewed in place").unwrap();
        let old = identity(&homes.at).unwrap().unwrap();
        assert_eq!(look(&other, &homes.shared).unwrap(), Here::Old(old), "a sign-in, whatever its time");
        assert!(link_file(&other, &homes.shared).unwrap());
        assert!(homes.same());
        assert_eq!(known(homes.at.parent().unwrap()).unwrap().len(), 1, "one note for one file");
        withdraw(&homes.at, &homes.shared).unwrap();
        assert!(homes.names().is_empty() && known(homes.at.parent().unwrap()).unwrap().is_empty());
    }

    /// Stopped anywhere while a link is pointed again, the file at its name
    /// is noted as the node's: taken away with the shared one.
    #[test]
    fn a_node_stopped_while_it_points_a_link_again_leaves_nothing_unknown() {
        for renamed in [false, true] {
            let homes = Homes::linked("lease 1");
            let old = identity(&homes.at).unwrap().unwrap();
            replace(&homes.shared, "lease 2", 0);
            let new = identity(&homes.shared).unwrap().unwrap();
            // As `place` does, up to where it stops.
            let beside = beside(&homes.at).unwrap();
            std::fs::hard_link(&homes.shared, &beside).unwrap();
            note(&homes.at, &[old, new]).unwrap();
            if renamed {
                std::fs::rename(&beside, &homes.at).unwrap();
            }
            replace(&homes.shared, "lease 3", 0);
            std::fs::remove_file(&homes.shared).unwrap();
            assert!(!is_own(&homes.at, &homes.shared).unwrap(), "{renamed}");
            assert!(link_file(&homes.at, &homes.shared).unwrap());
            assert!(homes.names().is_empty(), "{renamed}: {:?}", homes.names());
        }
        assert!(left_beside(".auth.json.pill-link", "auth.json"));
        assert!(!left_beside("auth.json", "auth.json") && !left_beside(".other.pill-link", "auth.json"));
    }

    /// One left beside its place that is the shared file is used, not in the
    /// way; one of another file is, and nothing is linked on a guess.
    #[test]
    fn a_link_left_beside_its_place_is_used_only_where_it_is_the_shared_file() {
        let homes = homes(Some("shared"));
        let beside = beside(&homes.at).unwrap();
        std::fs::hard_link(&homes.shared, &beside).unwrap();
        assert!(place(&homes.at, &homes.shared, Here::Nothing).unwrap());
        assert!(homes.same());
        assert_eq!(homes.names(), ["auth.json"]);
        std::fs::remove_file(&homes.at).unwrap();
        std::fs::write(&beside, "another").unwrap();
        assert!(place(&homes.at, &homes.shared, Here::Nothing).is_err());
        assert!(!homes.at.exists());
    }

    /// `at` open as a program has it that lets nobody delete it: on a drive
    /// of this machine that holds the name it was opened by, and no other name
    /// of the file.
    #[cfg(windows)]
    fn held(at: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ | FILE_SHARE_WRITE, and not FILE_SHARE_DELETE.
        std::fs::OpenOptions::new().read(true).share_mode(3).open(at).unwrap()
    }

    /// The shared file held open refuses no run, whether its link is the first,
    /// there already or an old one, and no take-back.
    #[cfg(windows)]
    #[test]
    fn a_shared_file_held_open_is_linked_and_taken_back_all_the_same() {
        let homes = homes(Some("held"));
        for body in ["held", "held too"] {
            replace(&homes.shared, body, 60);
            let open = held(&homes.shared);
            for run in 1..=3 {
                assert!(link_file(&homes.at, &homes.shared).unwrap(), "{body}, run {run}");
                assert!(homes.same(), "{body}, run {run}");
            }
            assert_eq!(homes.names(), ["auth.json"]);
            drop(open);
        }
        let _open = held(&homes.shared);
        withdraw(&homes.at, &homes.shared).unwrap();
        assert!(homes.names().is_empty(), "{:?}", homes.names());
    }

    /// The link made on the way held open refuses no run: it is left, and goes
    /// with the next link once it is let go. A take-back says it is still there.
    #[cfg(windows)]
    #[test]
    fn a_link_made_on_the_way_held_open_refuses_no_run() {
        let homes = homes(Some("held"));
        let beside = beside(&homes.at).unwrap();
        std::fs::hard_link(&homes.shared, &beside).unwrap();
        let open = held(&beside);
        for run in 1..=2 {
            assert!(link_file(&homes.at, &homes.shared).unwrap(), "run {run}");
            assert!(homes.same() && beside.exists(), "run {run}");
        }
        assert!(withdraw(&homes.at, &homes.shared).is_err(), "a name of it is left");
        assert!(!homes.at.exists() && beside.exists());
        drop(open);
        assert!(link_file(&homes.at, &homes.shared).unwrap());
        assert_eq!(homes.names(), ["auth.json"]);
    }

    /// A harness that has its own name of the sign-in open keeps it from being
    /// taken back for now: said, never passed over.
    #[cfg(windows)]
    #[test]
    fn a_take_back_of_a_link_held_open_is_refused_until_it_is_let_go() {
        let homes = Homes::linked("lease");
        let open = held(&homes.at);
        assert!(withdraw(&homes.at, &homes.shared).is_err());
        assert!(homes.same());
        drop(open);
        withdraw(&homes.at, &homes.shared).unwrap();
        assert!(homes.names().is_empty(), "{:?}", homes.names());
    }

    #[test]
    fn a_mode_home_links_only_into_its_own_shared_home() {
        let at = |rel: &str| Path::new("/data/homes/codex/.modes/api").join(rel);
        assert_eq!(shared_of(&at("sessions"), Path::new("../../sessions")), Ok(PathBuf::from("/data/homes/codex/sessions")));
        assert_eq!(shared_of(&at(".gemini/antigravity-acp/brain"), Path::new("../../../../.gemini/antigravity-acp/brain")), Ok(PathBuf::from("/data/homes/codex/.gemini/antigravity-acp/brain")));
        for target in ["../..", "../../../claude-code/x", "../../../../keys", "../account/auth.json", "sessions", "/etc", "../../../../../../../../../x"] {
            assert!(shared_of(&at("sessions"), Path::new(target)).is_err(), "{target}");
        }
        assert!(shared_of(Path::new("/data/homes/codex/sessions"), Path::new("../x")).is_err(), "not in a mode's home");
    }

    #[test]
    fn a_junction_is_made_only_to_a_plain_path_on_a_drive() {
        assert_eq!(plain(Path::new(r"\\?\c:\Users\ada\a b")).unwrap(), r"C:\Users\ada\a b");
        assert_eq!(plain(Path::new(r"C:\Users/ada")).unwrap(), r"C:\Users\ada");
        for path in [r"\\server\share\x", r"\\?\UNC\server\share", r"C:x", r"C:\a\..\b", r"C:\a\b:c", "/data", "x"] {
            assert!(plain(Path::new(path)).is_err(), "{path}");
        }
    }

    #[test]
    fn a_junctions_data_is_laid_out_as_windows_reads_it() {
        let data = junction_data(r"C:\é").unwrap();
        let short = |at: usize| usize::from(u16::from_le_bytes([data[at], data[at + 1]]));
        assert_eq!(data[..4], 0xA000_0003_u32.to_le_bytes());
        assert_eq!((short(4), short(6)), (data.len() - 8, 0));
        let text = |offset: usize, len: usize| String::from_utf16(&data[16 + offset..16 + offset + len].chunks(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect::<Vec<_>>()).unwrap();
        assert_eq!(text(short(8), short(10)), r"\??\C:\é");
        assert_eq!(text(short(12), short(14)), r"C:\é");
        // A NUL after each.
        assert_eq!((short(8) + short(10) + 2, short(12) + short(14) + 2), (short(12), data.len() - 16));
        assert!(junction_data(&"x".repeat(5000)).is_err());
    }

    #[test]
    fn a_link_windows_will_not_follow_says_what_to_do() {
        let why = not_followed(Path::new("sessions"), &std::io::Error::from_raw_os_error(UNTRUSTED));
        assert!(why.contains("SSH session") && why.contains("Start menu") && why.contains("448"), "{why}");
        assert!(!not_followed(Path::new("sessions"), &std::io::Error::from_raw_os_error(5)).contains("Start menu"));
    }

    /// A thread's own home over a mode's whose junction leads to a folder
    /// that is gone: linked all the same, as with a symbolic link, never
    /// taken for something of the harness's own.
    #[cfg(windows)]
    #[test]
    fn a_junction_whose_folder_is_gone_is_linked_on_all_the_same() {
        let homes = homes(None);
        let (gone, to, at) = (homes.dir.join("codex/sessions"), homes.at.with_file_name("sessions"), homes.dir.join("own"));
        std::fs::create_dir(&gone).unwrap();
        junction(&gone, &to).unwrap();
        std::fs::remove_dir(&gone).unwrap();
        for again in [false, true] {
            assert!(link_apart(&at, &to).unwrap(), "again: {again}");
            assert!(sealed_root::is_link(&std::fs::symlink_metadata(&at).unwrap()));
        }
        // The folder there again: what is in it is read through both.
        std::fs::create_dir(&gone).unwrap();
        std::fs::write(gone.join("kept"), "one").unwrap();
        assert_eq!(read(&at.join("kept")), "one");
        // The harness's own is never linked over.
        std::fs::remove_file(gone.join("kept")).unwrap();
        std::fs::remove_dir(&gone).unwrap();
        let own = homes.dir.join("own-file");
        std::fs::write(&own, "the harness's").unwrap();
        assert!(!link_apart(&own, &to).unwrap());
        assert_eq!(read(&own), "the harness's");
        // A file not there yet has no link.
        assert!(link_apart(&homes.dir.join("none"), &homes.at).unwrap());
        assert!(std::fs::symlink_metadata(homes.dir.join("none")).is_err());
    }
}
