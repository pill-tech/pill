//! The proxied tier's pool (Phase 3B W1): a few package SIDs of one
//! install's own, which its integration runs that name a host take turns
//! at, one run to a SID, and the one-time administrator setup that lets
//! those SIDs reach the install's broker on the loopback and nothing else.
//!
//! **Setup** ([`setup`], undone by [`teardown`]; both need an administrator
//! and may be run again) makes, for the install whose data folder it is
//! given:
//! - the filters that hold the pool's SIDs to `127.0.0.1:<port>`
//!   ([`super::wfp`]);
//! - a loopback exemption for those SIDs alone, every other one kept
//!   (Windows keeps one list and replaces it whole:
//!   [`change_exemptions`]);
//! - a manifest only an administrator can write
//!   (`%ProgramData%\Pill\confinement\<install>.json`, [`judge::Setup`]).
//!
//! In that order, and undone the other way round: a SID with an exemption
//! and no filters could reach every loopback port, so there is never such a
//! moment.
//!
//! **Profiles are a user's own.** Windows keeps an AppContainer profile
//! under the user who made it, while the package SID follows from the name
//! alone. So setup makes the pool's profiles for the administrator who runs
//! it, and the node makes its own user's when it opens the pool
//! ([`Pool::open`], which needs no administrator). A profile lets nothing
//! through by itself: the filters and the exemption name the SID.
//!
//! **Before each run** the node checks all of it again ([`ready`]): the
//! manifest (its contents to the byte, its owner, and that no one else may
//! write it), each SID's exemption, and each filter as Windows has it now.
//! Anything missing or different is
//! [`PlatformCapability::RequiresAdministratorSetup`], and nothing runs.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::os::windows::io::{AsRawHandle, FromRawHandle, FromRawSocket};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, GENERIC_ALL, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::WindowsFirewall::NetworkIsolationSetAppContainerConfig;
use windows_sys::Win32::Networking::WinSock::{
    bind, closesocket, listen, setsockopt, WSAGetLastError, WSASocketW, WSAStartup, AF_INET, INVALID_SOCKET, IN_ADDR, IN_ADDR_0, IPPROTO_TCP, SOCKADDR_IN, SOCK_STREAM, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, WSADATA,
    WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED,
};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    GetAce, GetTokenInformation, IsWellKnownSid, TokenElevation, WinBuiltinAdministratorsSid, WinLocalSystemSid, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SID_AND_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, CREATE_NEW, DELETE, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DELETE_CHILD,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA, OPEN_EXISTING, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::judge::{self, NoSlot, Patience, Setup, Slots, Swept, POOL_SIZES};
use super::{known_folder, last_error, loopback_exemptions, owned, profiles, wfp, wide, win32, Descriptor, KnownFolder, Profile, Sid};
use crate::storage::windows::Local;
use crate::PlatformCapability;

/// Every right that changes a file or folder, its list or its owner.
const WRITES: u32 = FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_WRITE_ATTRIBUTES | FILE_DELETE_CHILD | DELETE | WRITE_DAC | WRITE_OWNER | GENERIC_WRITE | GENERIC_ALL;
/// The manifest's folders: administrators and the system, read by others.
const FOLDER: &str = "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;AU)";
/// The manifest itself, likewise.
const FILE: &str = "O:BAG:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FR;;;AU)";
/// `INHERIT_ONLY_ACE` (winnt.h): an entry only for what is made inside.
const INHERIT_ONLY: u8 = 0x8;

fn refused(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why.into())
}

/// Whether this process runs as an administrator (its token elevated).
pub fn elevated() -> io::Result<bool> {
    let mut token: HANDLE = null_mut();
    // SAFETY: this process's own token, owned below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(last_error("OpenProcessToken"));
    }
    let token = owned(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    // SAFETY: the class's own structure, as long as said.
    if unsafe { GetTokenInformation(token.as_raw_handle() as HANDLE, TokenElevation, (&mut elevation as *mut TOKEN_ELEVATION).cast(), std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut len) } == 0 {
        return Err(last_error("GetTokenInformation (elevation)"));
    }
    Ok(elevation.TokenIsElevated != 0)
}

fn need_administrator() -> io::Result<()> {
    if elevated()? {
        Ok(())
    } else {
        Err(refused("RequiresAdministratorSetup: this needs an administrator (run it from an elevated prompt)"))
    }
}

fn sid_of(name: &str) -> io::Result<String> {
    Ok(Profile::derive(name)?.sid().to_string())
}

fn sids_of(setup: &Setup) -> io::Result<Vec<Sid>> {
    setup.slots.iter().map(|slot| Sid::parse(&slot.sid)).collect()
}

/// The package SIDs an install could ever have, whatever its pool's size.
fn every_sid(hash: &str) -> io::Result<Vec<Sid>> {
    (0..*POOL_SIZES.end()).map(|slot| Ok(Profile::derive(&judge::pool_profile_name(hash, slot))?.sid().clone())).collect()
}

// --------------------------------------------------------------- manifest

fn manifest_path(hash: &str) -> io::Result<PathBuf> {
    // Windows' own word for it, never the variable's: an administrator's
    // command writes there.
    Ok(judge::manifest_path(&known_folder(KnownFolder::ProgramData)?, hash))
}

/// `path` opened to read it (a folder: its access list alone) as itself,
/// never where a link there leads; an error unless an administrator or the
/// system owns it and only they may change it.
fn open_admin_only(path: &Path, folder: bool) -> io::Result<std::fs::File> {
    let wpath = wide(path.as_os_str());
    let access = if folder { READ_CONTROL } else { GENERIC_READ | READ_CONTROL };
    let flags = FILE_FLAG_OPEN_REPARSE_POINT | if folder { FILE_FLAG_BACKUP_SEMANTICS } else { 0 };
    // SAFETY: a NUL-ended path; the handle is owned below.
    let handle = unsafe { CreateFileW(wpath.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, null(), OPEN_EXISTING, flags, null_mut()) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(last_error(&format!("{}: CreateFileW", path.display())));
    }
    // SAFETY: the handle just made, owned here alone.
    let file = unsafe { std::fs::File::from_raw_handle(handle as _) };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: an open handle and the call's own structure.
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        return Err(last_error("GetFileInformationByHandle"));
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(refused(format!("{} is a link", path.display())));
    }
    let (mut owner, mut dacl): (PSID, *mut ACL) = (null_mut(), null_mut());
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: an open handle with READ_CONTROL; the descriptor given (which
    // the owner and the list point into) is freed by `Local`.
    let error = unsafe { GetSecurityInfo(handle, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &mut owner, null_mut(), &mut dacl, null_mut(), &mut descriptor) };
    if error != ERROR_SUCCESS {
        return Err(win32(&format!("{}: GetSecurityInfo", path.display()), error));
    }
    let _descriptor = Local(descriptor);
    // SAFETY: valid SIDs inside the descriptor held above.
    let administrator = |sid: PSID| unsafe { IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0 || IsWellKnownSid(sid, WinLocalSystemSid) != 0 };
    if owner.is_null() || !administrator(owner) {
        return Err(refused(format!("{} is not an administrator's", path.display())));
    }
    if dacl.is_null() {
        return Err(refused(format!("{} has no access list: anyone may change it", path.display())));
    }
    // SAFETY: the list inside the descriptor held above; each entry is read
    // by its own type.
    unsafe {
        for index in 0..u32::from((*dacl).AceCount) {
            let mut ace: *mut core::ffi::c_void = null_mut();
            if GetAce(dacl, index, &mut ace) == 0 {
                return Err(last_error("GetAce"));
            }
            let header = &*(ace as *const ACE_HEADER);
            match header.AceType {
                0 => {
                    let ace = &*(ace as *const ACCESS_ALLOWED_ACE);
                    let sid = std::ptr::addr_of!(ace.SidStart) as PSID;
                    if header.AceFlags & INHERIT_ONLY == 0 && ace.Mask & WRITES != 0 && !administrator(sid) {
                        return Err(refused(format!("{} may be changed by others than an administrator", path.display())));
                    }
                }
                // ACCESS_DENIED_ACE_TYPE only ever keeps out.
                1 => {}
                _ => return Err(refused(format!("{} has an access entry of a kind this cannot vouch for", path.display()))),
            }
        }
    }
    Ok(file)
}

/// The manifest's own two folders (`%ProgramData%\Pill`, and `confinement`
/// in it), the one above first.
fn manifest_folders(path: &Path) -> io::Result<[&Path; 2]> {
    path.parent().and_then(|dir| dir.parent().map(|above| [above, dir])).ok_or_else(|| io::Error::other("the manifest has no folder"))
}

fn read_manifest(hash: &str) -> io::Result<Setup> {
    read_manifest_at(&manifest_path(hash)?, hash)
}

/// The manifest at `path`, trusted only as [`write_manifest`] leaves it: it
/// and both its folders an administrator's to change alone, and none of
/// them a link. Whoever may change a folder may put another file, or
/// another folder, in its place.
fn read_manifest_at(path: &Path, hash: &str) -> io::Result<Setup> {
    // Held open while the file is read.
    let [above, dir] = manifest_folders(path)?;
    let _above = open_admin_only(above, true)?;
    let _dir = open_admin_only(dir, true)?;
    let mut text = String::new();
    open_admin_only(path, false)?.take(judge::MANIFEST_MOST as u64 + 1).read_to_string(&mut text)?;
    Setup::read(hash, &text, &sid_of)
}

/// `path` made a folder only an administrator can change; one already there
/// must be such a folder.
fn admin_folder(path: &Path) -> io::Result<()> {
    let access = Descriptor::from_sddl(FOLDER)?;
    let wpath = wide(path.as_os_str());
    // SAFETY: a NUL-ended path and a descriptor alive for the call.
    if unsafe { CreateDirectoryW(wpath.as_ptr(), &access.attributes()) } == 0 {
        let error = last_error(&format!("{}: CreateDirectoryW", path.display()));
        if !path.exists() {
            return Err(error);
        }
    }
    open_admin_only(path, true).map(drop).map_err(|err| io::Error::new(err.kind(), format!("{err}: setup keeps its record only in a folder an administrator alone can change (look at what is there, then move it away)")))
}

fn write_manifest(setup: &Setup) -> io::Result<()> {
    let path = manifest_path(&setup.hash)?;
    for folder in manifest_folders(&path)? {
        admin_folder(folder)?;
    }
    let partial = path.with_extension("json.partial");
    remove_file(&partial)?;
    let access = Descriptor::from_sddl(FILE)?;
    let wpath = wide(partial.as_os_str());
    // SAFETY: a NUL-ended path and a descriptor alive for the call; the
    // handle is owned below.
    let handle = unsafe { CreateFileW(wpath.as_ptr(), GENERIC_WRITE, 0, &access.attributes(), CREATE_NEW, FILE_ATTRIBUTE_NORMAL, null_mut()) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(last_error(&format!("{}: CreateFileW", partial.display())));
    }
    // SAFETY: the handle just made, owned here alone.
    let mut file = unsafe { std::fs::File::from_raw_handle(handle as _) };
    file.write_all(setup.manifest().as_bytes())?;
    file.sync_all()?;
    drop(file);
    // The file keeps the access list it was made with.
    std::fs::rename(&partial, &path)
}

/// Deletes `path`; one that is not there is no error.
fn remove_file(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(io::Error::new(err.kind(), format!("{}: {err}", path.display()))),
        _ => Ok(()),
    }
}

// ----------------------------------------------------- loopback exemptions

/// Takes `off` out of Windows' list of loopback exemptions and puts `on` in
/// it, every other program's kept. Windows replaces the list whole, so it
/// is read first and read again after: an error when it is not as asked.
fn change_exemptions(on: &[Sid], off: &[Sid]) -> io::Result<()> {
    let before = loopback_exemptions()?;
    let mut wanted: Vec<Sid> = before.iter().filter(|sid| !off.contains(sid) || on.contains(sid)).cloned().collect();
    for sid in on {
        if !wanted.contains(sid) {
            wanted.push(sid.clone());
        }
    }
    if wanted.len() == before.len() && wanted.iter().all(|sid| before.contains(sid)) {
        return Ok(());
    }
    let list: Vec<SID_AND_ATTRIBUTES> = wanted.iter().map(|sid| SID_AND_ATTRIBUTES { Sid: sid.as_psid(), Attributes: 0 }).collect();
    // SAFETY: as many entries as said, their SIDs alive for the call.
    let error = unsafe { NetworkIsolationSetAppContainerConfig(list.len() as u32, if list.is_empty() { null() } else { list.as_ptr() }) };
    if error != ERROR_SUCCESS {
        return Err(win32("NetworkIsolationSetAppContainerConfig", error));
    }
    let after = loopback_exemptions()?;
    if wanted.iter().any(|sid| !after.contains(sid)) || off.iter().any(|sid| !on.contains(sid) && after.contains(sid)) {
        return Err(io::Error::other("Windows' list of loopback exemptions is not as it was set (another program changed it meanwhile?): run this again"));
    }
    Ok(())
}

// --------------------------------------------------------- setup, teardown

/// Makes (or makes again) the proxied tier's setup for the install whose
/// data folder is `data`: a pool of `size` SIDs and the broker's `port`,
/// each what the setup there says where not given, else the defaults
/// ([`judge::DEFAULT_POOL_SIZE`], [`judge::DEFAULT_BROKER_PORT`]). Needs an
/// administrator. Checked whole before it says it is made. The folders what
/// this user may not delete was moved to are added to `moved`, an error or not.
pub fn setup(data: &Path, size: Option<usize>, port: Option<u16>, moved: &mut Vec<PathBuf>) -> io::Result<Setup> {
    need_administrator()?;
    let hash = judge::pool_hash(data);
    let there = read_manifest(&hash).ok();
    let size = size.or(there.as_ref().map(|s| s.slots.len())).unwrap_or(judge::DEFAULT_POOL_SIZE);
    let port = port.or(there.as_ref().map(|s| s.port)).unwrap_or(judge::DEFAULT_BROKER_PORT);
    let setup = Setup::new(&hash, size, port, &sid_of)?;
    if there.as_ref().is_none_or(|s| s.port != port) {
        // Free now, or another program's: the filters would let the pool
        // reach that. (This install's own node may hold its present port.)
        drop(bind_broker(port).map_err(|err| io::Error::new(err.kind(), format!("port {port} cannot be the broker's: {err} (give another with --port)")))?);
    }
    let sids = sids_of(&setup)?;
    let spare: Vec<Sid> = every_sid(&hash)?.into_iter().filter(|sid| !sids.contains(sid)).collect();
    // No manifest while anything changes: a node checks it first.
    remove_file(&manifest_path(&hash)?)?;
    // A smaller pool than before: those SIDs' exemptions go before their
    // filters do.
    change_exemptions(&[], &spare)?;
    wfp::install(&hash, &sids, port)?;
    change_exemptions(&sids, &[])?;
    for slot in &setup.slots {
        ensure_profile(&slot.moniker)?;
    }
    // One that cannot be deleted lets nothing through: its exemption and
    // filters are gone. So it is said, once the rest is whole.
    let mut spare = judge::sweep((size..*POOL_SIZES.end()).map(|slot| judge::pool_profile_name(&hash, slot)).collect(), &mut Patience::new(), std::thread::sleep, |name, aside| Profile::delete_within(name, &mut Patience::none(), aside));
    moved.append(&mut spare.moved);
    write_manifest(&setup)?;
    let setup = ready(data)?;
    spare.whole().map_err(|err| io::Error::new(err.kind(), format!("it is set up and may be used, but what a larger pool left could not all be deleted: {err}")))?;
    Ok(setup)
}

/// Undoes [`setup`] for the install whose data folder is `data`: its
/// manifest, its exemptions, its filters, sublayer and provider, and the
/// pool's profiles of the user who runs it, under every name it may have
/// been set up by ([`judge::pool_hashes`]). What is not there is no error,
/// unless the data folder is not either and other setups are: one of those
/// may be this one's. Needs an administrator, unless only this user's own
/// profiles are left to go. The error, if any, names everything that could
/// not be undone. `moved` as [`setup`]'s.
pub fn teardown(data: &Path, moved: &mut Vec<PathBuf>) -> io::Result<()> {
    let hashes = judge::pool_hashes(data);
    let mut failed: Vec<String> = Vec::new();
    let found = hashes.iter().any(|hash| machine_wide(hash));
    if elevated()? {
        for hash in &hashes {
            let path = manifest_path(hash)?;
            if let Err(err) = remove_file(&path).and_then(|()| remove_file(&path.with_extension("json.partial"))) {
                failed.push(format!("the manifest: {err}"));
            }
            match every_sid(hash).and_then(|sids| change_exemptions(&[], &sids)) {
                Ok(()) => {
                    if let Err(err) = wfp::remove(hash) {
                        failed.push(format!("the filters: {err}"));
                    }
                }
                // The filters stay while an exemption may: see the module's notes.
                Err(err) => failed.push(format!("the loopback exemptions (the filters are kept too): {err}")),
            }
        }
        // The folders only where empty: another install's are kept.
        if let Some(dir) = manifest_path(&hashes[0])?.parent() {
            let _ = std::fs::remove_dir(dir).and_then(|()| dir.parent().map_or(Ok(()), std::fs::remove_dir));
        }
    } else if status(data).machine_wide() {
        need_administrator()?;
    }
    // Whoever asks: a setup that cannot be told to be this one's is never said
    // to be gone.
    if !found && may_be_anothers(data, &hashes) {
        failed.push(others_said(&hashes));
    }
    for hash in &hashes {
        for slot in 0..*POOL_SIZES.end() {
            let mut aside = None;
            if let Err(err) = Profile::delete_within(&judge::pool_profile_name(hash, slot), &mut Patience::new(), &mut aside) {
                failed.push(format!("a profile: {err}"));
            }
            moved.extend(aside);
        }
    }
    if failed.is_empty() { Ok(()) } else { Err(io::Error::other(failed.join("; "))) }
}

/// Whether anything an administrator made for the setup `hash` is there, or
/// cannot be told.
fn machine_wide(hash: &str) -> bool {
    let exempt = || {
        let listed = loopback_exemptions()?;
        Ok::<bool, io::Error>(every_sid(hash)?.iter().any(|sid| listed.contains(sid)))
    };
    manifest_path(hash).map_or(true, |path| std::fs::symlink_metadata(path).is_ok()) || exempt().unwrap_or(true) || wfp::count(hash).map_or(true, |count| count > 0)
}

/// The setups there are a manifest of that are none of `hashes`.
fn others(hashes: &[String]) -> Vec<String> {
    let Some(dir) = manifest_path("x").ok().and_then(|path| path.parent().map(Path::to_path_buf)) else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut found: Vec<String> = entries.flatten().filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".json").map(str::to_owned)).filter(|hash| !hashes.contains(hash)).collect();
    found.sort();
    found
}

/// Whether the folder `data` is not there to ask for its real name, while
/// setups are there that may have been made under it.
fn may_be_anothers(data: &Path, hashes: &[String]) -> bool {
    !data.is_dir() && !others(hashes).is_empty()
}

fn others_said(hashes: &[String]) -> String {
    format!(
        "nothing is set up under this folder's name as it is written, and the folder is not there to ask for its real one, but there are other setups ({}): if one was made for it, make the folder again as it was, then run this again",
        others(hashes).join(", ")
    )
}

fn ensure_profile(moniker: &str) -> io::Result<Profile> {
    Profile::ensure(moniker, "Pill integrations", "Pill's integration runs that reach the network, held to its broker")
}

/// The pool profile `moniker` deleted and made again: whatever a run left in
/// the container's own folders and registry is gone ([`Profile::delete`]
/// says so only once it is), its package SID the same.
///
/// Waits for what another program holds no longer than is left of
/// `patience`. `aside` as [`Profile::delete_within`]'s: said an error or not.
pub fn refresh(moniker: &str, patience: &mut Patience, aside: &mut Option<PathBuf>) -> io::Result<()> {
    Profile::delete_within(moniker, patience, aside)?;
    ensure_profile(moniker).map(drop)
}

/// Deletes this user's profiles of a pool whose setup an administrator has
/// taken down (no manifest is there), but those in `keep`, waiting no longer
/// than is left of `patience`: what was deleted, and what could not be, which
/// holds up none after it. None, and nothing touched, while a manifest is
/// there. Needs no administrator.
pub fn forget(data: &Path, keep: &[&str], patience: &mut Patience) -> io::Result<Swept> {
    let mut ours = Vec::new();
    for hash in judge::pool_hashes(data) {
        if std::fs::symlink_metadata(manifest_path(&hash)?).is_err() {
            ours.extend(profiles(&format!("{}Integrations.{hash}.", judge::PROFILE_PREFIX))?.into_iter().map(|(name, _)| name));
        }
    }
    ours.retain(|name| !keep.iter().any(|kept| kept.eq_ignore_ascii_case(name)));
    Ok(judge::sweep(ours, patience, std::thread::sleep, |name, aside| Profile::delete_within(name, &mut Patience::none(), aside)))
}

/// The names the pool of the install whose data folder is `data` could have,
/// under every name it may have been set up by.
pub fn monikers(data: &Path) -> Vec<String> {
    judge::pool_hashes(data).iter().flat_map(|hash| (0..*POOL_SIZES.end()).map(|slot| judge::pool_profile_name(hash, slot))).collect()
}

/// What there is of an install's setup, as whoever asks can see it.
#[derive(Clone, Debug)]
pub struct Status {
    pub hash: String,
    /// Its manifest, or why there is none to go by.
    pub manifest: Result<Setup, String>,
    pub manifest_there: bool,
    /// The slots (of all an install could have) with a loopback exemption.
    pub exempt: Result<Vec<usize>, String>,
    /// How many of its filters, sublayer and provider are there.
    pub objects: Result<usize, String>,
    /// The slots with a profile of this user's.
    pub profiles: Result<Vec<usize>, String>,
    /// Whether it is whole and may be used, or why not ([`ready`]).
    pub ready: Result<(), String>,
    /// The other names this install may have been set up by under which
    /// something is there ([`judge::pool_hashes`]): a teardown takes it too.
    pub older: Vec<String>,
    /// Said where the folder is not there, and other setups are.
    pub unsure: Option<String>,
}

impl Status {
    /// Whether anything an administrator made is there, or cannot be told.
    pub fn machine_wide(&self) -> bool {
        self.manifest_there || !self.older.is_empty() || self.exempt.as_ref().map_or(true, |slots| !slots.is_empty()) || self.objects.as_ref().map_or(true, |count| *count > 0)
    }

    pub fn text(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = writeln!(out, "install: {}", self.hash);
        let _ = match &self.manifest {
            Ok(setup) => writeln!(out, "manifest: {} slots, broker port {}", setup.slots.len(), setup.port),
            Err(why) => writeln!(out, "manifest: none to go by ({why})"),
        };
        if let Ok(setup) = &self.manifest {
            for slot in &setup.slots {
                let _ = writeln!(out, "  {} {}", slot.moniker, slot.sid);
            }
        }
        let _ = writeln!(out, "loopback exemptions: {:?}", self.exempt);
        let _ = writeln!(out, "filter objects: {:?}", self.objects);
        let _ = writeln!(out, "this user's profiles: {:?}", self.profiles);
        let _ = match &self.ready {
            Ok(()) => writeln!(out, "ready: yes"),
            Err(why) => writeln!(out, "ready: no (RequiresAdministratorSetup: {why})"),
        };
        for hash in &self.older {
            let _ = writeln!(out, "also there, by an earlier name of this folder's: {hash} (--teardown takes it down)");
        }
        if let Some(unsure) = &self.unsure {
            let _ = writeln!(out, "{unsure}");
        }
        out
    }
}

/// What there is of the setup of the install whose data folder is `data`.
/// Changes nothing; needs no administrator.
pub fn status(data: &Path) -> Status {
    let hashes = judge::pool_hashes(data);
    let hash = hashes[0].clone();
    let text = |err: io::Error| err.to_string();
    let sids = every_sid(&hash);
    let exempt = sids.and_then(|sids| {
        let listed = loopback_exemptions()?;
        Ok(sids.iter().enumerate().filter(|(_, sid)| listed.contains(sid)).map(|(slot, _)| slot).collect())
    });
    let named = profiles(&format!("{}Integrations.{hash}.", judge::PROFILE_PREFIX)).map(|found| {
        let mut slots: Vec<usize> = found.iter().filter_map(|(name, _)| name.rsplit('.').next().and_then(|slot| slot.parse().ok())).collect();
        slots.sort_unstable();
        slots
    });
    Status {
        manifest: read_manifest(&hash).map_err(text),
        manifest_there: manifest_path(&hash).is_ok_and(|path| std::fs::symlink_metadata(path).is_ok()),
        exempt: exempt.map_err(text),
        objects: wfp::count(&hash).map_err(text),
        profiles: named.map_err(text),
        ready: ready(data).map(drop).map_err(text),
        older: hashes[1..].iter().filter(|hash| machine_wide(hash)).cloned().collect(),
        unsure: (!hashes.iter().any(|hash| machine_wide(hash)) && may_be_anothers(data, &hashes)).then(|| others_said(&hashes)),
        hash,
    }
}

/// The setup of the install whose data folder is `data`, where all of it
/// holds now: its manifest, an exemption for every slot, and every filter.
/// Else an error saying what does not. Needs no administrator.
pub fn ready(data: &Path) -> io::Result<Setup> {
    let hash = judge::pool_hash(data);
    let setup = read_manifest(&hash).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => io::Error::new(err.kind(), "the one-time administrator setup is not made"),
        kind => io::Error::new(kind, format!("its record cannot be trusted: {err}")),
    })?;
    let sids = sids_of(&setup)?;
    let listed = loopback_exemptions()?;
    if let Some(slot) = sids.iter().position(|sid| !listed.contains(sid)) {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("slot {slot} has no loopback exemption")));
    }
    wfp::verify(&hash, &sids, setup.port).map_err(|err| io::Error::new(err.kind(), format!("the filters that hold it cannot be vouched for: {err}")))?;
    Ok(setup)
}

/// Whether the proxied tier's setup holds for the install whose data folder
/// is `data` ([`ready`]). Whether this Windows build has passed the tier's
/// live tests is the caller's to ask besides.
pub fn capability(data: &Path) -> PlatformCapability {
    match ready(data) {
        Ok(_) => PlatformCapability::Available,
        Err(why) => PlatformCapability::RequiresAdministratorSetup {
            reason: Some(format!("integration calls with network access need a one-time administrator setup on Windows (pill-node setup-windows-confinement): {why}")),
            remediation: None,
        },
    }
}

// -------------------------------------------------------------------- pool

/// An install's pool, opened by its one node: whose slots are free, and
/// the setup it was opened on.
pub struct Pool {
    data: PathBuf,
    setup: Setup,
    slots: Slots,
    unusable: Vec<String>,
}

/// Why no slot was leased.
#[derive(Debug)]
pub enum NoLease {
    /// Every one is held by a run, for as long as was waited: one may come
    /// free. How many there are.
    Taken(usize),
    /// None is left: what earlier runs left in them is still there.
    NoneLeft,
    /// As many as MCP servers' sessions may hold are held, for as long as
    /// was waited ([`Pool::lease_session`]).
    SessionsFull {
        /// How many they may hold at once.
        most: usize,
        /// How many places there are.
        size: usize,
    },
    /// The setup is not whole now, or the slot's profile cannot be made.
    NotReady(io::Error),
}

impl std::fmt::Display for NoLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoLease::Taken(size) => write!(f, "all {size} places for integration calls with network access are taken: try again shortly"),
            NoLease::NoneLeft => f.write_str(
                r"no place for integration calls with network access is left: what earlier runs left in them could not be deleted. Pill's log says what: a folder under %LOCALAPPDATA%\Packages, a registry key, or that %LOCALAPPDATA%\Pill.LeftBehind is full. Pill tries again when it next starts; what it still cannot delete then, an administrator has to",
            ),
            NoLease::SessionsFull { most: 0, .. } => {
                f.write_str("no place is left for an MCP server with network access on this Windows machine: the one still in use is kept for other integration calls, and what earlier runs left in the others could not be deleted (Pill's log says what). Restart Pill there to try it again")
            }
            NoLease::SessionsFull { most, size } => write!(
                f,
                "every place for an MCP server with network access on this Windows machine is in use ({most} at once; the rest of its {size} places are kept for other integration calls): end a thread that uses one, or wait until one is idle, then retry. An administrator can make more, up to {} in all, with `pill-node setup-windows-confinement --pool-size {}`",
                POOL_SIZES.end(),
                POOL_SIZES.end()
            ),
            NoLease::NotReady(why) => write!(f, "{why}"),
        }
    }
}

impl Pool {
    /// The pool of the install whose data folder is `data`, once its setup
    /// is [`ready`]; its profiles made for this user where they are not
    /// there. Slots for which `clean` says false (an earlier run's leavings
    /// could not be taken off) are never leased, nor is one whose profile
    /// cannot be made ([`Pool::unusable`]): an error only where none can.
    pub fn open(data: &Path, clean: &dyn Fn(&Profile) -> bool) -> io::Result<Arc<Pool>> {
        let setup = ready(data)?;
        let slots = Slots::new(setup.slots.len());
        let mut unusable = Vec::new();
        for (slot, at) in setup.slots.iter().enumerate() {
            let profile = match ensure_profile(&at.moniker) {
                Ok(profile) => profile,
                Err(err) if unusable.len() + 1 == setup.slots.len() => return Err(err),
                Err(err) => {
                    unusable.push(format!("{}: {err}", at.moniker));
                    slots.give(slot, false);
                    continue;
                }
            };
            if profile.sid().to_string() != at.sid {
                return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} has another package SID than its setup says", at.moniker)));
            }
            if !clean(&profile) {
                slots.give(slot, false);
            }
        }
        Ok(Arc::new(Pool { data: data.to_path_buf(), setup, slots, unusable }))
    }

    /// The slots whose profile could not be made, and why: for the log.
    pub fn unusable(&self) -> &[String] {
        &self.unusable
    }

    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    /// How many of its slots a run holds now.
    pub fn held(&self) -> usize {
        self.slots.held()
    }

    /// A slot for one run, once the setup is found whole again; waits up to
    /// `wait` for one to come free. Blocks. Never one another run holds.
    pub fn lease(self: &Arc<Self>, wait: Duration) -> Result<Lease, NoLease> {
        self.leased(self.slots.take(wait))
    }

    /// [`Pool::lease`] for a run that stays until it is ended (an MCP
    /// server's session): one of the places such runs may hold
    /// ([`judge::sessions_most`]), never one kept for calls that end by
    /// themselves.
    pub fn lease_session(self: &Arc<Self>, wait: Duration) -> Result<Lease, NoLease> {
        self.leased(self.slots.take_session(wait))
    }

    /// Whether [`Pool::lease_session`] would find a place now.
    pub fn session_fits(&self) -> bool {
        self.slots.session_fits()
    }

    fn leased(self: &Arc<Self>, taken: Result<usize, NoSlot>) -> Result<Lease, NoLease> {
        let size = self.setup.slots.len();
        let slot = taken.map_err(|why| match why {
            NoSlot::AllHeld => NoLease::Taken(size),
            NoSlot::AllDirty => NoLease::NoneLeft,
            NoSlot::SessionsFull(most) => NoLease::SessionsFull { most, size },
        })?;
        // Given back clean on an error here: nothing has used it.
        let made = ready(&self.data).and_then(|now| {
            if now != self.setup {
                return Err(io::Error::other("the administrator setup changed since Pill started: restart Pill"));
            }
            ensure_profile(&self.setup.slots[slot].moniker)
        });
        match made {
            Ok(profile) => Ok(Lease { pool: self.clone(), slot, profile, given: false }),
            Err(err) => {
                self.slots.give(slot, true);
                Err(NoLease::NotReady(err))
            }
        }
    }
}

/// One slot, one run's alone until given back. Dropped without
/// [`Lease::give_back`], the slot stays out of use: a run that did not say
/// it cleaned up did not.
pub struct Lease {
    pool: Arc<Pool>,
    slot: usize,
    profile: Profile,
    given: bool,
}

impl Lease {
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Takes away everything the run could have left in the container's own
    /// folders and registry ([`refresh`]); `aside` says where what had to be
    /// moved out of it is, for the log. Only after every process of the run has
    /// ended and its grants are off. An error, and the slot must not be given
    /// back.
    pub fn refresh(&self, aside: &mut Option<PathBuf>) -> io::Result<()> {
        refresh(self.profile.name(), &mut Patience::new(), aside)
    }

    /// Gives the slot to the next run: the last thing done, once it is
    /// clean ([`Lease::refresh`]) and nothing that says otherwise is left
    /// (the run's ledger, which the next run's has the same name as).
    pub fn give_back(mut self) {
        self.given = true;
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.pool.slots.give(self.slot, self.given);
    }
}

// ------------------------------------------------------------------ broker

/// The broker's listener on `127.0.0.1:<port>`, this process's alone: no
/// other may bind the same port while it is open, nor may this take one
/// another holds (`SO_EXCLUSIVEADDRUSE`), and no child inherits it.
pub fn bind_broker(port: u16) -> io::Result<TcpListener> {
    judge::check_broker_port(port)?;
    // SAFETY: WSAGetLastError reads this thread's last Winsock error.
    let error = |what: &str| win32(what, unsafe { WSAGetLastError() } as u32);
    // SAFETY: plain calls on structures alive for them; the socket is owned
    // by the listener returned, or closed here.
    unsafe {
        let mut data: WSADATA = std::mem::zeroed();
        // Winsock 2.2, counted: std's own start-up is another.
        let started = WSAStartup(0x0202, &mut data);
        if started != 0 {
            return Err(win32("WSAStartup", started as u32));
        }
        let socket = WSASocketW(i32::from(AF_INET), SOCK_STREAM, IPPROTO_TCP, null(), 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT);
        if socket == INVALID_SOCKET {
            return Err(error("WSASocketW"));
        }
        let on: i32 = 1;
        let address = SOCKADDR_IN { sin_family: AF_INET, sin_port: port.to_be(), sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from(Ipv4Addr::LOCALHOST).to_be() } }, sin_zero: [0; 8] };
        let made = if setsockopt(socket, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (&on as *const i32).cast(), 4) != 0 {
            Err(error("setsockopt (exclusive)"))
        } else if bind(socket, (&address as *const SOCKADDR_IN).cast(), std::mem::size_of::<SOCKADDR_IN>() as i32) != 0 {
            Err(error("bind"))
        } else if listen(socket, 128) != 0 {
            Err(error("listen"))
        } else {
            Ok(())
        };
        if let Err(err) = made {
            closesocket(socket);
            return Err(err);
        }
        Ok(TcpListener::from_raw_socket(socket as _))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Step 3 audit Minor-2: a manifest in a folder others may change is
    /// not read, however the file itself is kept.
    #[test]
    fn a_manifest_in_a_folder_others_may_change_is_not_trusted() {
        const HASH: &str = "0123456789abcdef";
        let root = std::env::temp_dir().join(format!("pill-manifest-{}", std::process::id()));
        let path = judge::manifest_path(&root, HASH);
        assert_eq!(read_manifest_at(&path, HASH).unwrap_err().kind(), io::ErrorKind::NotFound, "no folder is no setup");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, Setup::new(HASH, 6, 41713, &sid_of).unwrap().manifest()).unwrap();
        let err = read_manifest_at(&path, HASH).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert!(err.to_string().starts_with(&root.join("Pill").display().to_string()) && !err.to_string().contains("confinement"), "the folder above is looked at first: {err}");
        std::fs::remove_dir_all(root).unwrap();
    }
}
