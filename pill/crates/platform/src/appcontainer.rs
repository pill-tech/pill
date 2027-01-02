//! AppContainer confinement on Windows (Phase 3A, wiki
//! `architecture/windows/phase0/appcontainer-and-test-hub` §2–§4): what the
//! node's integration runs (`integration_egress`) are held in, and the
//! pieces (profiles, capability SIDs, grants, Jobs, spawning) the VM
//! helper's confinement (`pill-vm-krun`, Phase 5C) builds on, so neither
//! carries a copy. Not a confinement for the VMM as it is: Windows refuses
//! the hypervisor platform to a capability-less AppContainer
//! (`WHvGetCapability`: `E_ACCESSDENIED`, measured live on build 26300), and
//! a child gets no handle beyond its three standard ones.
//!
//! - [`Profile`]: an AppContainer profile made once and found again
//!   (`CreateAppContainerProfile`, idempotent through
//!   `DeriveAppContainerSidFromAppContainerName`), deleted by name, and the
//!   strays of a crashed run swept at start ([`reconcile`]).
//! - [`capability_sid`]: one capability SID per integration profile
//!   (`DeriveCapabilitySidsFromName`), so runs that share a package SID
//!   still cannot read each other's folders. [`grant`] / [`revoke`] scope a
//!   folder or a program to one SID.
//! - [`spawn`]: a child in the container with **no network capability**
//!   (`PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES`), its three standard
//!   handles the only ones inherited (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`),
//!   in a [`Job`] from its first instruction (`PROC_THREAD_ATTRIBUTE_JOB_LIST`:
//!   `KILL_ON_JOB_CLOSE`, never `BREAKAWAY_OK`, process and memory caps,
//!   every `JOB_OBJECT_UILIMIT_*`), a mitigation policy (strict handle
//!   checks, no extension points, no remote or low-label images), optional
//!   LPAC (`ALL_APPLICATION_PACKAGES_POLICY` opt-out) and no-child-process
//!   policy, `CREATE_NO_WINDOW` (`DETACHED_PROCESS` under the no-child
//!   policy, which refuses the `conhost.exe` a console needs:
//!   [`console_flag`]), on a [`Desktop`] of its own.
//! - [`Desktop`]: **the `0xC0000142` fix.** A process's first `user32.dll`
//!   load connects it to its window station and desktop; a lowbox token is
//!   let in only by an entry naming its package SID, a capability of it, or
//!   `ALL APPLICATION PACKAGES`. The interactive `WinSta0\Default` carries
//!   one; the non-interactive window station a service or an SSH logon
//!   runs in (`Service-0x0-<luid>$`) carries none, so every child that loads
//!   `user32` (PowerShell, `node.exe`, `cmd.exe`) died in its loader with
//!   `STATUS_DLL_INIT_FAILED` in Phase 0C. Each child gets a desktop of its
//!   own whose access list names the node's user, SYSTEM and the package
//!   SID, on a window station of its own where the logon may make one, else
//!   on the logon's own station given one narrow entry for the package (a
//!   standard user's network logon may not make a window station); the
//!   Job's UI limits keep it off the clipboard, atoms and other desktops
//!   (N14).
//! - Broker attribution for the proxied tier (W1): [`Attribution`] lets a
//!   loopback connection through only with its run's `Proxy-Authorization`
//!   token **and** an owning process (`GetExtendedTcpTable`) inside its
//!   run's Job (`IsProcessInJob`).
//!   The tier's pool of package SIDs, and the administrator setup that
//!   holds them to the broker's port, are [`pool`]'s.
//!
//! What a node never does: install or change a firewall or WFP rule or a
//! loopback exemption (all need an administrator, and the owner's yes).
//! Only [`pool::setup`] and [`pool::teardown`] do, for one install's own
//! package SIDs, and only when an administrator runs them. This module's
//! own [`offline_capability`] and [`proxied_capability`] never say
//! [`PlatformCapability::Available`]: the live N1–N16 matrix ([`probe`])
//! decides per Windows build, and the node keeps the list of builds.
//!
//! **One process per package SID per logon station.** [`SWITCH`] counts,
//! in this process only, how many of its [`Desktop`]s rely on the entry a
//! package SID was given on this logon's own window station, and takes the
//! entry off when the last goes. The kernel keeps one such entry per
//! (station, SID) for every process: were two processes to share a package
//! SID on one station, the first to drop its last desktop would take the
//! entry off under the other's running children (their next `user32` start
//! fails with `0xC0000142`), and neither count would know. So every caller
//! must keep a package SID to one process per logon station: `pill-node`
//! by its `node.lock` (one node per data folder) and install-scoped
//! profiles ([`install_profile_prefix`], [`network_profile_name`]); the
//! probe by a per-process nonce in every profile it makes
//! (`Pill.Probe.<nonce>`). Within one process any number of desktops may
//! share a SID.
//!
//! What is left, said plainly: AppContainer has no exec allowlist. Whatever
//! `ALL APPLICATION PACKAGES` may read and run (System32's `cmd`,
//! `powershell`, `curl.exe`) runs inside, and a file the run writes in its
//! own folder may be run by it; every such child is in the same Job with the
//! same token, so the network confinement holds for it.

use std::ffi::{c_void, OsStr, OsString};
use std::fs::File;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::core::{HRESULT, PWSTR};
use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FileRenameInformation, NtCreateFile, NtSetInformationFile, FILE_CREATE, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_REPARSE_POINT, FILE_RENAME_INFORMATION, FILE_SYNCHRONOUS_IO_NONALERT,
};
use windows_sys::Win32::Foundation::{
    GetLastError, LocalFree, RtlNtStatusToDosError, ERROR_ALREADY_EXISTS, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_FILES, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, GENERIC_ALL, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, OBJ_DONT_REPARSE,
    STATUS_DELETE_PENDING, UNICODE_STRING, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCP_STATE_ESTAB, TCP_TABLE_OWNER_PID_ALL};
use windows_sys::Win32::NetworkManagement::WindowsFirewall::NetworkIsolationGetAppContainerConfig;
use windows_sys::Win32::Networking::WinSock::AF_INET;
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW, GetNamedSecurityInfoW, GetSecurityInfo, SetEntriesInAclW, SetNamedSecurityInfoW, SetSecurityInfo, EXPLICIT_ACCESS_W, GRANT_ACCESS, NO_MULTIPLE_TRUSTEE,
    REVOKE_ACCESS, SDDL_REVISION_1, SET_ACCESS, SE_FILE_OBJECT, SE_REGISTRY_KEY, SE_WINDOW_OBJECT, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use windows_sys::Win32::Security::Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName};
use windows_sys::Win32::Security::{
    CopySid, DeriveCapabilitySidsFromName, EqualSid, FreeSid, GetAce, GetLengthSid, GetSecurityDescriptorControl, GetTokenInformation, IsValidSid, SetKernelObjectSecurity, TokenAppContainerSid, TokenOwner, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION,
    NO_INHERITANCE, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES, SE_DACL_PROTECTED, SID_AND_ATTRIBUTES,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_APPCONTAINER_INFORMATION, TOKEN_OWNER, TOKEN_QUERY, UNPROTECTED_DACL_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, FileAttributeTagInfo, FileDispositionInfoEx, FileFullDirectoryInfo, FileFullDirectoryRestartInfo, GetFileInformationByHandle, GetFileInformationByHandleEx, SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ADD_FILE,
    FILE_ADD_SUBDIRECTORY, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_DELETE_CHILD, FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_FULL_DIR_INFO, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_INFO_BY_HANDLE_CLASS, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FILE_WRITE_ATTRIBUTES, OPEN_EXISTING, READ_CONTROL, SYNCHRONIZE, WRITE_DAC, WRITE_OWNER,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, IsProcessInJob, JobObjectBasicProcessIdList, JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject, JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS,
    JOB_OBJECT_UILIMIT_HANDLES, JOB_OBJECT_UILIMIT_READCLIPBOARD, JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS, KEY_CREATE_LINK, KEY_CREATE_SUB_KEY, KEY_READ, REG_OPTION_OPEN_LINK, REG_SZ};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, CloseWindowStation, CreateDesktopW, CreateWindowStationW, GetProcessWindowStation, GetUserObjectInformationW, OpenWindowStationW, SetProcessWindowStation, HDESK, HWINSTA,
};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, DETACHED_PROCESS, GetCurrentProcess, GetExitCodeProcess, InitializeProcThreadAttributeList, OpenProcess, OpenProcessToken, ResumeThread, UpdateProcThreadAttribute, WaitForSingleObject,
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, INFINITE, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    STARTUPINFOW,
};

use crate::storage::windows::{sid_text, Local, User};
use crate::PlatformCapability;

mod judge;
pub mod pool;
pub mod probe;
mod wfp;

pub use judge::{in_rounds, Patience, Setup, Slot, Swept, BROKER_PORTS, DEFAULT_BROKER_PORT, DEFAULT_POOL_SIZE, POOL_SIZES};
pub use judge::{check_job_limit_flags, console_flag, install_hash, install_profile_prefix, network_profile_name, valid_name, validate_reconcile_prefix, PROFILE_PREFIX};

// The Job flag rule `judge` tests on every OS names Windows' own values.
const _: () = assert!(judge::KILL_ON_JOB_CLOSE == JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE);
const _: () = assert!(judge::BREAKAWAY_OK == JOB_OBJECT_LIMIT_BREAKAWAY_OK);
const _: () = assert!(judge::SILENT_BREAKAWAY_OK == JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK);
const _: () = assert!(judge::CREATE_NO_WINDOW == CREATE_NO_WINDOW);
const _: () = assert!(judge::DETACHED_PROCESS == DETACHED_PROCESS);
const _: () = assert!(judge::ATTRIBUTE_DIRECTORY == FILE_ATTRIBUTE_DIRECTORY && judge::ATTRIBUTE_REPARSE_POINT == FILE_ATTRIBUTE_REPARSE_POINT);

/// `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)`: the profile is there.
const HR_ALREADY_EXISTS: HRESULT = 0x8007_00B7_u32 as HRESULT;
/// `HRESULT_FROM_WIN32` of `ERROR_FILE_NOT_FOUND`, `ERROR_PATH_NOT_FOUND`
/// and `ERROR_NOT_FOUND`: no such profile (a delete that has nothing to do).
const HR_NOT_THERE: [HRESULT; 3] = [0x8007_0002_u32 as HRESULT, 0x8007_0003_u32 as HRESULT, 0x8007_0490_u32 as HRESULT];

/// `SE_GROUP_ENABLED` (winnt.h), as a capability's attribute.
const SE_GROUP_ENABLED: u32 = 0x4;

/// `PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT` and
/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED` (winbase.h; windows-sys keeps
/// them under `WindowsProgramming`, not worth a feature for two constants).
const ALL_APPLICATION_PACKAGES_OPT_OUT: u32 = 0x1;
const CHILD_PROCESS_RESTRICTED: u32 = 0x1;

/// `CWF_CREATE_ONLY` (winuser.h): fail if the window station is there.
const CWF_CREATE_ONLY: u32 = 0x1;

/// Every right on a window station (`WINSTA_ALL_ACCESS` and the standard
/// rights) and on a desktop (`DESKTOP_*` all, and the standard rights),
/// for SYSTEM and the node's user.
const WINSTA_ALL: u32 = 0x37F | 0xF_0000;
const DESKTOP_ALL: u32 = 0x1FF | 0xF_0000;
/// What the container's package SID gets on its own window station:
/// `WINSTA_ENUMDESKTOPS | WINSTA_READATTRIBUTES | WINSTA_ACCESSCLIPBOARD |
/// WINSTA_ACCESSGLOBALATOMS | WINSTA_ENUMERATE | READ_CONTROL` (what
/// `user32`'s start needs; its clipboard and atoms are this window
/// station's alone), never `WINSTA_EXITWINDOWS`, `WINSTA_READSCREEN`,
/// `WINSTA_CREATEDESKTOP` or `WRITE_DAC`.
const WINSTA_PACKAGE: u32 = 0x1 | 0x2 | 0x4 | 0x20 | 0x100 | 0x2_0000;
/// And on its desktop: `DESKTOP_READOBJECTS | DESKTOP_CREATEWINDOW |
/// DESKTOP_CREATEMENU | DESKTOP_ENUMERATE | DESKTOP_WRITEOBJECTS |
/// READ_CONTROL`, never `DESKTOP_HOOKCONTROL`, the journal rights or
/// `DESKTOP_SWITCHDESKTOP`.
const DESKTOP_PACKAGE: u32 = 0x1 | 0x2 | 0x4 | 0x40 | 0x80 | 0x2_0000;

/// The mitigation policy every confined child starts with
/// (`PROCESS_CREATION_MITIGATION_POLICY_*_ALWAYS_ON`, winbase.h): heap
/// corruption terminates, bottom-up and high-entropy ASLR, strict handle
/// checks, no legacy extension points (AppInit DLLs, IMEs, hooks), and no
/// image loaded from a remote share or with a low integrity label. Never
/// `WIN32K_SYSTEM_CALL_DISABLE`, `PROHIBIT_DYNAMIC_CODE` or
/// `BLOCK_NON_MICROSOFT_BINARIES`, which a CLI (Node's JIT, `user32`)
/// cannot run under.
pub const DEFAULT_MITIGATIONS: u64 = HEAP_TERMINATE | BOTTOM_UP_ASLR | HIGH_ENTROPY_ASLR | STRICT_HANDLE_CHECKS | EXTENSION_POINT_DISABLE | IMAGE_LOAD_NO_REMOTE | IMAGE_LOAD_NO_LOW_LABEL;
const HEAP_TERMINATE: u64 = 1 << 12;
const BOTTOM_UP_ASLR: u64 = 1 << 16;
const HIGH_ENTROPY_ASLR: u64 = 1 << 20;
const STRICT_HANDLE_CHECKS: u64 = 1 << 24;
const EXTENSION_POINT_DISABLE: u64 = 1 << 32;
const IMAGE_LOAD_NO_REMOTE: u64 = 1 << 52;
const IMAGE_LOAD_NO_LOW_LABEL: u64 = 1 << 56;

/// Where Windows keeps each AppContainer profile of this user: a key per
/// package SID, its `Moniker` the profile's name.
const MAPPINGS: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer\Mappings";

/// And each profile's own registry hive, by its name in lowercase.
const STORAGE: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer\Storage";

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

fn wide_str(text: &str) -> Vec<u16> {
    wide(OsStr::new(text))
}

fn owned(handle: HANDLE) -> OwnedHandle {
    // SAFETY: every caller passes a handle it just made and owns alone.
    unsafe { OwnedHandle::from_raw_handle(handle as RawHandle) }
}

fn last_error(what: &str) -> io::Error {
    // SAFETY: reads this thread's last error code.
    let code = unsafe { GetLastError() };
    io::Error::new(io::Error::from_raw_os_error(code as i32).kind(), format!("{what} failed (Windows error {code})"))
}

fn win32(what: &str, code: u32) -> io::Error {
    io::Error::new(io::Error::from_raw_os_error(code as i32).kind(), format!("{what} failed (Windows error {code})"))
}

fn hresult(what: &str, hr: HRESULT) -> io::Error {
    // A Win32 error wrapped as an HRESULT keeps its kind.
    let kind = if (hr as u32) & 0xFFFF_0000 == 0x8007_0000 { io::Error::from_raw_os_error((hr as u32 & 0xFFFF) as i32).kind() } else { io::ErrorKind::Other };
    io::Error::new(kind, format!("{what} failed (HRESULT {:#010x})", hr as u32))
}

// ------------------------------------------------------------------ SIDs

/// A SID, copied into memory of its own (so nothing Windows allocated has
/// to be freed the right way later).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Sid(Vec<u32>);

impl Sid {
    /// A copy of the SID at `sid`.
    ///
    /// # Safety
    /// `sid` points at a SID valid for the length of the call.
    unsafe fn copy(sid: PSID) -> io::Result<Sid> {
        // SAFETY: as the caller says.
        unsafe {
            if sid.is_null() || IsValidSid(sid) == 0 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "not a valid SID"));
            }
            let len = GetLengthSid(sid);
            let mut buf = vec![0u32; (len as usize).div_ceil(4)];
            if CopySid(len, buf.as_mut_ptr().cast(), sid) == 0 {
                return Err(last_error("CopySid"));
            }
            Ok(Sid(buf))
        }
    }

    /// The SID written `S-1-…`.
    pub fn parse(text: &str) -> io::Result<Sid> {
        let text = wide_str(text);
        let mut sid: PSID = null_mut();
        // SAFETY: a NUL-ended string; the SID given is LocalAlloc'd and
        // freed by `Local` after the copy.
        unsafe {
            if ConvertStringSidToSidW(text.as_ptr(), &mut sid) == 0 {
                return Err(last_error("ConvertStringSidToSidW"));
            }
            let _sid = Local(sid);
            Sid::copy(sid)
        }
    }

    /// The SID as the calls take it, valid while `self` is.
    pub fn as_psid(&self) -> PSID {
        self.0.as_ptr() as PSID
    }
}

impl std::fmt::Display for Sid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&sid_text(self.as_psid()))
    }
}

impl std::fmt::Debug for Sid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Sid({self})")
    }
}

/// The capability SID named `name` (`DeriveCapabilitySidsFromName`): no OS
/// profile, no setup; the same name gives the same SID on every machine.
/// One per integration profile (`pill.profile.<id>`), so a run whose token
/// carries its own reads its own profile's folders and no other's.
pub fn capability_sid(name: &str) -> io::Result<Sid> {
    if name.is_empty() || name.contains('\0') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a capability's name is empty or holds a NUL"));
    }
    let name = wide_str(name);
    let (mut groups, mut group_count, mut caps, mut cap_count): (*mut PSID, u32, *mut PSID, u32) = (null_mut(), 0, null_mut(), 0);
    // SAFETY: plain out-parameters; every SID and both arrays are
    // LocalAlloc'd by the call and freed here once, after the copy.
    unsafe {
        if DeriveCapabilitySidsFromName(name.as_ptr(), &mut groups, &mut group_count, &mut caps, &mut cap_count) == 0 {
            return Err(last_error("DeriveCapabilitySidsFromName"));
        }
        let copied = if cap_count >= 1 && !caps.is_null() { Sid::copy(*caps) } else { Err(io::Error::new(io::ErrorKind::NotFound, "no capability SID was derived")) };
        for (array, count) in [(groups, group_count), (caps, cap_count)] {
            if array.is_null() {
                continue;
            }
            for i in 0..count as usize {
                LocalFree(*array.add(i));
            }
            LocalFree(array.cast());
        }
        copied
    }
}

fn check_name(name: &str) -> io::Result<()> {
    if valid_name(name) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{name:?} is not an AppContainer profile's name (1 to 64 of A-Z a-z 0-9 . - _)")))
    }
}

// --------------------------------------------------------------- profiles

/// An AppContainer profile of this user: its name and package SID.
///
/// Its package SID must be used by **one process per logon station** (see
/// the module's notes and [`SWITCH`]): the window-station entry a
/// [`Desktop`] gives the SID is counted per process, while the kernel keeps
/// one per (station, SID). Name a profile so no other process can make the
/// same one: per install ([`install_profile_prefix`], under `pill-node`'s
/// `node.lock`) or per process (the probe's `Pill.Probe.<nonce>`).
#[derive(Clone, Debug)]
pub struct Profile {
    name: String,
    sid: Sid,
}

impl Profile {
    /// The profile `name`, made if it is not there yet (with no
    /// capability: the token a child gets says which, [`Launch::capabilities`]),
    /// found again if it is, and its programs kept from making keys in its
    /// part of the registry ([`hold_registry`]) either way: an error, and no
    /// profile to run in, where they cannot be. Idempotent.
    pub fn ensure(name: &str, display: &str, description: &str) -> io::Result<Profile> {
        let profile = Profile::made(name, display, description)?;
        hold_registry(&profile).map_err(|err| io::Error::new(err.kind(), format!("the registry of the AppContainer profile {name} could not be held: {err}")))?;
        Ok(profile)
    }

    fn made(name: &str, display: &str, description: &str) -> io::Result<Profile> {
        check_name(name)?;
        let (wname, wdisplay, wdescription) = (wide_str(name), wide_str(display), wide_str(description));
        let mut sid: PSID = null_mut();
        // SAFETY: NUL-ended strings and no capabilities; the SID given is
        // freed with FreeSid after the copy.
        let hr = unsafe { CreateAppContainerProfile(wname.as_ptr(), wdisplay.as_ptr(), wdescription.as_ptr(), null(), 0, &mut sid) };
        if hr == HR_ALREADY_EXISTS {
            return Profile::derive(name);
        }
        if hr < 0 {
            return Err(hresult("CreateAppContainerProfile", hr));
        }
        // SAFETY: the SID the call gave, copied, then freed once.
        let copied = unsafe { Sid::copy(sid) };
        // SAFETY: as above.
        unsafe { FreeSid(sid) };
        Ok(Profile { name: name.to_owned(), sid: copied? })
    }

    /// The profile `name`'s package SID, derived from its name alone
    /// (nothing on the machine is read or made).
    pub fn derive(name: &str) -> io::Result<Profile> {
        check_name(name)?;
        let wname = wide_str(name);
        let mut sid: PSID = null_mut();
        // SAFETY: a NUL-ended string; the SID given is freed with FreeSid.
        let hr = unsafe { DeriveAppContainerSidFromAppContainerName(wname.as_ptr(), &mut sid) };
        if hr < 0 {
            return Err(hresult("DeriveAppContainerSidFromAppContainerName", hr));
        }
        // SAFETY: the SID the call gave, copied, then freed once.
        let copied = unsafe { Sid::copy(sid) };
        // SAFETY: as above.
        unsafe { FreeSid(sid) };
        Ok(Profile { name: name.to_owned(), sid: copied? })
    }

    /// Deletes the profile `name`: its folders, all a program in it left
    /// there included, and its part of the registry. One that is not there
    /// is no error; one of which anything is still there is, whatever
    /// Windows' call said (it may leave a folder in which a file is open).
    /// Only once no process of the profile's runs. For one no hostile program
    /// ran in: what had to be moved away is said by [`Profile::delete_within`].
    pub fn delete(name: &str) -> io::Result<()> {
        Profile::delete_within(name, &mut Patience::new(), &mut None)
    }

    /// [`Profile::delete`], waiting for what another program holds no longer
    /// than is left of `patience`. It says a profile is gone only where it
    /// is, however little is left. What this user may not delete is moved out
    /// of the container ([`shut`]) into one folder, named in `aside` from then
    /// on, an error after it or not: for the log. Given again to another try
    /// of the same deletion, it is the folder that one moves things to too.
    pub fn delete_within(name: &str, patience: &mut Patience, aside: &mut Option<PathBuf>) -> io::Result<()> {
        check_name(name)?;
        let folder = container_folder(name)?;
        let sid = Profile::derive(name)?.sid;
        // First, by a walk that takes a link for the link it is: what a run
        // left may hold a junction to a folder of the person's, and Windows
        // says nowhere that its call would not follow one.
        if let Some(folder) = &folder {
            clear_folder(folder, &sid, patience, aside)?;
        }
        let wname = wide_str(name);
        // SAFETY: a NUL-ended string.
        let hr = unsafe { DeleteAppContainerProfile(wname.as_ptr()) };
        if hr < 0 && !HR_NOT_THERE.contains(&hr) {
            return Err(hresult("DeleteAppContainerProfile", hr));
        }
        if let Some(folder) = &folder {
            remove_tree(folder, &sid, patience, aside)?;
        }
        for key in [format!(r"{STORAGE}\{}", name.to_ascii_lowercase()), format!(r"{MAPPINGS}\{sid}")] {
            if RegKey::open(HKEY_CURRENT_USER, &key)?.is_some() {
                return Err(io::Error::other(format!("the registry of the AppContainer profile {name} is still there: HKCU\\{key}")));
            }
        }
        Ok(())
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its package SID.
    pub fn sid(&self) -> &Sid {
        &self.sid
    }
}

/// Where Windows keeps the container's own folders of the profile `name`,
/// for this user: `%LOCALAPPDATA%\Packages\<name>` (`AC` and `AC\Temp` in
/// it). None for a name that is not one of Pill's own, or not a folder's
/// (Windows drops a dot at a name's end): never cleared here.
fn container_folder(name: &str) -> io::Result<Option<PathBuf>> {
    let ours = name.to_ascii_lowercase().starts_with(&PROFILE_PREFIX.to_ascii_lowercase());
    if !ours || name.ends_with('.') || name.contains("..") {
        return Ok(None);
    }
    Ok(Some(known_folder(KnownFolder::LocalAppData)?.join("Packages").join(name)))
}

/// Empties the container `sid`'s own folder, its `AC` left there, empty, for
/// Windows' own call to find.
fn clear_folder(folder: &Path, sid: &Sid, patience: &mut Patience, aside: &mut Option<PathBuf>) -> io::Result<()> {
    if std::fs::symlink_metadata(folder).is_err_and(|err| err.kind() == io::ErrorKind::NotFound) {
        return Ok(());
    }
    remove_tree(folder, sid, patience, aside)?;
    std::fs::create_dir_all(folder.join("AC"))
}

/// Deletes the container `sid`'s folder `path` and all in it, following no
/// link; not there is no error. What the container shut this user out of is
/// opened up and deleted too, or moved out of it ([`shut::remove`], into
/// `aside`). A file another program holds for a moment (a virus scanner) is
/// tried again for as long as is left of `patience`; one Windows still refuses
/// to delete after all that waiting is moved too. Where there is no room to
/// move it to, no waiting makes any: an error at once, and one that says so to
/// a sweep too ([`judge::is_full`]). `Ok` only once it is gone.
fn remove_tree(path: &Path, sid: &Sid, patience: &mut Patience, aside: &mut Option<PathBuf>) -> io::Result<()> {
    remove_tree_into(path, sid, left_behind, patience, aside)
}

/// [`remove_tree`], moving what it has to into the folder `away` says, asked
/// for only then.
fn remove_tree_into(path: &Path, sid: &Sid, away: impl Fn() -> io::Result<PathBuf>, patience: &mut Patience, aside: &mut Option<PathBuf>) -> io::Result<()> {
    let (mut waited, mut last) = (false, false);
    loop {
        let removed = match std::fs::remove_dir_all(path) {
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => away().and_then(|away| shut::remove(path, Some(sid), &away, last, aside)),
            removed => removed,
        };
        let failed = match removed {
            Err(err) if err.kind() != io::ErrorKind::NotFound => err,
            _ => match std::fs::symlink_metadata(path) {
                Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(err) => err,
                Ok(_) => io::Error::other("still there once deleted"),
            },
        };
        let wait = if judge::is_full(&failed) { None } else { patience.next_wait() };
        match wait {
            Some(wait) => {
                std::thread::sleep(wait);
                waited = true;
            }
            // Refused all along: no scanner's moment.
            None if waited && !last && failed.kind() == io::ErrorKind::PermissionDenied && !judge::is_full(&failed) => last = true,
            None => return Err(judge::said_of(&failed, failed.kind(), format!("{} could not be deleted: {failed}", path.display()))),
        }
    }
}

/// Where what this user may not delete is moved out of a container to: a
/// folder of Pill's own beside Windows' folder of containers, so on the same
/// volume, and in none of them.
fn left_behind() -> io::Result<PathBuf> {
    Ok(known_folder(KnownFolder::LocalAppData)?.join("Pill.LeftBehind"))
}

/// Deletes the folder `path`, one a confined run was let write in, and all in
/// it, following no link, where the run may have shut this user out of what
/// it made there ([`shut`]). What can be neither opened up nor deleted is
/// moved into a folder of its own in `away`, which must be on the same volume
/// and which no run is ever granted: named in `aside` from then on, an error
/// after it or not, for the log. Not there is no error.
pub fn remove_shut(path: &Path, away: &Path, aside: &mut Option<PathBuf>) -> io::Result<()> {
    match shut::remove(path, None, away, false, aside) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => match std::fs::symlink_metadata(path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
            Ok(_) => Err(io::Error::other(format!("{} is still there once deleted", path.display()))),
        },
    }
}

/// What a start's look at what earlier deletions moved away came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Retried {
    /// The deletions all of whose leavings are gone now.
    pub deleted: usize,
    /// Those of which something could not be deleted: a program still has it
    /// open, or only an administrator may.
    pub kept: usize,
    /// Those there was no time left for, tried in part or not at all, and
    /// those past the most one start looks at (then at least so many; one,
    /// where Windows would not say): nothing is said of whether they can be
    /// deleted.
    pub untried: usize,
    /// The folder of the first of those `kept`, and why it could not be.
    pub first: Option<(PathBuf, String)>,
}

/// Tries again to delete what earlier deletions moved out of this user's
/// containers: a file that was only open for a while then, or anything an
/// administrator has opened up since, whoever owns it now. What still cannot
/// be deleted stays where it is. For a node's start, which it holds up for no
/// longer than [`shut::RETRY_MOST`]. An error, and nothing touched, where the
/// folder they were moved to is not this user's own.
pub fn retry_left_behind() -> io::Result<Retried> {
    retry_shut(&left_behind()?)
}

/// The same for the folder `away` that [`remove_shut`] was given.
pub fn retry_shut(away: &Path) -> io::Result<Retried> {
    shut::retry(away)
}

/// Deleting what a run shut this user out of. A run has every right in its
/// container's own folders, and may give what it makes in any folder it
/// writes the access list it likes: one that lets no one list a folder or
/// delete in it. The plain walk stops at the first. The run ran as this
/// user, who owns what it made and may write its access list again.
///
/// **Nothing outside the folder is touched, nor read:**
/// - Each name is opened relative to the handle of the folder it is in
///   (`NtCreateFile`, `RootDirectory`), one name at a time and never through
///   a link (`FILE_OPEN_REPARSE_POINT`, `OBJ_DONT_REPARSE`): there is no path
///   for anyone to change under the walk.
/// - What stands for something elsewhere (a link, a junction, a mount point:
///   [`judge::is_link`], by the tag its own handle gives) is deleted as the
///   name it is. Only a folder with its own contents is gone into, whatever
///   other tag a run may have put on it.
/// - An access list is written through the handle just looked at, to that
///   one folder or file (`SetKernelObjectSecurity`: Windows' other calls
///   pass a list on to what is inside, by path), and only where this user or
///   the container owns it. What was moved away and an administrator took for
///   his own since is deleted only as far as the list he gave it lets.
/// - A file is deleted by its name alone, which its folder lets this user
///   do: its own list is written only where that is refused, and only when
///   it has no other name (a hard link's list and attributes are those of
///   the file elsewhere).
///
/// **What cannot be opened up is moved away.** A list that names `OWNER
/// RIGHTS` takes from the owner the right to write it, and only an
/// administrator may then empty the folder. But its name is its parent's to
/// give: the folder is moved, by handle and unopened, into one of Pill's own
/// ([`left_behind`]) that only this user, the system and administrators may
/// enter. All one deletion moves goes into one folder made for it there, under
/// a name no one can guess, however much it is and however often it is tried:
/// so a run costs one of the [`shut::AWAY_MOST`] kept there, not one for each
/// folder it made. Past that it is an error, and what they were in counts as
/// not deleted. Each start tries them again ([`shut::retry`]).
///
/// **A file that is only in use is not moved.** Windows says "access denied"
/// too of a program that is running, or loaded in one, whatever its list:
/// tried again first, and moved only by a deletion's last try.
mod shut {
    use super::*;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;

    /// The most deletions whose leavings are kept for an administrator.
    pub(super) const AWAY_MOST: usize = 32;
    /// The longest a start tries what is kept there again.
    pub(super) const RETRY_MOST: Duration = Duration::from_secs(2);
    /// The least of what is kept there that a start looks at: well past what
    /// can be, were several processes to pass [`AWAY_MOST`] at once.
    pub(super) const RETRIED_LEAST: usize = 4 * AWAY_MOST;
    /// Held from counting what is kept there to making one more, so deletions
    /// that end at once do not pass [`AWAY_MOST`] together. This process's
    /// alone: another's (a setup's) may still, by one.
    static ROOM: Mutex<()> = Mutex::new(());
    /// The most names one deletion takes: past any run's, and an end to one
    /// that something else keeps filling.
    const NAMES_MOST: usize = 5_000_000;
    /// What going into a folder takes.
    const INTO: u32 = FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE;

    /// Whose folders and files this process may open up: this user's (first),
    /// and what its token makes its own.
    fn owners() -> io::Result<Vec<Sid>> {
        let user = User::current()?;
        // SAFETY: the token's own user, valid while `user` is.
        Ok(vec![unsafe { Sid::copy(user.sid()) }?, default_owner()?])
    }

    /// The owner this process's token gives what it makes.
    fn default_owner() -> io::Result<Sid> {
        let mut token: HANDLE = null_mut();
        // SAFETY: this process's own token, owned below; the buffer is sized
        // by the first call and aligned for the structure, whose SID points
        // inside it.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(last_error("OpenProcessToken"));
            }
            let token = owned(token);
            let mut len = 0u32;
            GetTokenInformation(token.as_raw_handle() as HANDLE, TokenOwner, null_mut(), 0, &mut len);
            let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
            if GetTokenInformation(token.as_raw_handle() as HANDLE, TokenOwner, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut len) == 0 {
                return Err(last_error("GetTokenInformation (owner)"));
            }
            Sid::copy((*(buf.as_ptr() as *const TOKEN_OWNER)).Owner)
        }
    }

    /// `name` in the folder held as `within`, itself: never where a link
    /// there leads. With `access` and no more: a list that lets no one in
    /// refuses even `SYNCHRONIZE`.
    fn open(within: &OwnedHandle, name: &[u16], access: u32, options: u32) -> io::Result<OwnedHandle> {
        open_or_make(within, name, None, access, options, None)
    }

    /// The folder `held` holds, open again with `access`: that one, whatever
    /// is at its path by now (an empty name in it is itself). `path` is what
    /// an error calls it, and nothing else.
    pub(super) fn again(held: &OwnedHandle, path: &Path, access: u32) -> io::Result<OwnedHandle> {
        open_or_make(held, &[], Some(path), access, FILE_DIRECTORY_FILE, None)
    }

    /// `name` in `within` as [`open`] gives it; or with `list` a new one made,
    /// that list its own from the first: an error where the name is taken. An
    /// error calls it `called`, or by its name.
    fn open_or_make(within: &OwnedHandle, name: &[u16], called: Option<&Path>, access: u32, options: u32, list: Option<&Descriptor>) -> io::Result<OwnedHandle> {
        let called = || called.map_or_else(|| text(name), |path| path.display().to_string());
        let bytes = u16::try_from(name.len() * 2).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a name too long"))?;
        // None for an empty name, as `RtlInitUnicodeString` has it: a slice's
        // own pointer would dangle.
        let buffer = if name.is_empty() { null_mut() } else { name.as_ptr().cast_mut() };
        let object = UNICODE_STRING { Length: bytes, MaximumLength: bytes, Buffer: buffer };
        let attributes = OBJECT_ATTRIBUTES {
            Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: within.as_raw_handle() as HANDLE,
            ObjectName: &object,
            Attributes: OBJ_DONT_REPARSE,
            SecurityDescriptor: list.map_or(null(), |list| list.0 .0.cast_const().cast()),
            SecurityQualityOfService: null(),
        };
        let mut handle: HANDLE = null_mut();
        // SAFETY: plain data, written by the call.
        let mut said: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
        let how = if list.is_some() { FILE_CREATE } else { FILE_OPEN };
        // SAFETY: the name, the attributes and the list they point to live
        // across the call, which writes the handle and status; no extended
        // attributes are given.
        let status = unsafe {
            NtCreateFile(&mut handle, access, &attributes, &mut said, null(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, how, options | FILE_OPEN_REPARSE_POINT, null(), 0)
        };
        if status == STATUS_DELETE_PENDING {
            // Windows' own word for it would be "access denied".
            return Err(io::Error::other(format!("{} is deleted, and still open in another program", called())));
        }
        if status < 0 {
            // SAFETY: a pure lookup of a status code.
            return Err(win32(&called(), unsafe { RtlNtStatusToDosError(status) }));
        }
        Ok(owned(handle))
    }

    fn text(name: &[u16]) -> String {
        String::from_utf16_lossy(name)
    }

    /// What a handle itself says it holds: its attributes and reparse tag.
    fn look(held: &OwnedHandle) -> io::Result<(u32, u32)> {
        let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
        // SAFETY: an open handle; the class's own structure, as long as said.
        if unsafe { GetFileInformationByHandleEx(held.as_raw_handle() as HANDLE, FileAttributeTagInfo, (&mut info as *mut FILE_ATTRIBUTE_TAG_INFO).cast(), std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32) } == 0 {
            return Err(last_error("GetFileInformationByHandleEx (tag)"));
        }
        Ok((info.FileAttributes, info.ReparseTag))
    }

    /// How many names what `held` holds has.
    fn links(held: &OwnedHandle) -> io::Result<u32> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: an open handle and the call's own structure.
        if unsafe { GetFileInformationByHandle(held.as_raw_handle() as HANDLE, &mut info) } == 0 {
            return Err(last_error("GetFileInformationByHandle"));
        }
        Ok(info.nNumberOfLinks)
    }

    /// The folder at `path` itself, with `more` than [`INTO`]: refused where
    /// a link, or anything with a tag, stands in its place.
    fn folder_itself(path: &Path, more: u32) -> io::Result<OwnedHandle> {
        let held: OwnedHandle = std::fs::OpenOptions::new().access_mode(INTO | more).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path)?.into();
        let (attributes, _) = look(&held)?;
        if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 || attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::other(format!("{} is not a folder of its own", path.display())));
        }
        Ok(held)
    }

    fn set_list(held: &OwnedHandle, list: &Descriptor) -> io::Result<()> {
        set(held, DACL_SECURITY_INFORMATION, list)
    }

    /// Gives what `held` holds the part `what` of `to`: its handle open with
    /// the right to (`WRITE_DAC` a list, `WRITE_OWNER` an owner).
    fn set(held: &OwnedHandle, what: u32, to: &Descriptor) -> io::Result<()> {
        // SAFETY: an open handle and a descriptor alive for the call.
        if unsafe { SetKernelObjectSecurity(held.as_raw_handle() as HANDLE, what, to.attributes().lpSecurityDescriptor) } == 0 {
            return Err(last_error("SetKernelObjectSecurity"));
        }
        Ok(())
    }

    fn units(name: &OsStr) -> Vec<u16> {
        name.encode_wide().collect()
    }

    /// Takes the name `name` out of `within`: a file's, a link's itself, or
    /// an empty folder's; read-only or not.
    fn take_out(within: &OwnedHandle, name: &[u16]) -> io::Result<()> {
        // With the right to change its attributes where it is given, which
        // Windows may ask for to take a read-only file.
        let held = match open(within, name, DELETE | FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES, 0) {
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => open(within, name, DELETE | FILE_READ_ATTRIBUTES, 0)?,
            held => held?,
        };
        // Gone at once, whoever else has it open; its attributes, which its
        // other names share, are not changed.
        let how = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE };
        // SAFETY: an open handle; the class's own structure, as long as said.
        let done = unsafe { SetFileInformationByHandle(held.as_raw_handle() as HANDLE, FileDispositionInfoEx, (&how as *const FILE_DISPOSITION_INFO_EX).cast(), std::mem::size_of::<FILE_DISPOSITION_INFO_EX>() as u32) };
        if done == 0 {
            return Err(last_error(&format!("{}: deleting it", text(name))));
        }
        Ok(())
    }

    /// Names in `folder`, from its first: `least` of them, or all there are
    /// (none only where it is empty). As they are, whatever Windows' own
    /// calls would make of them.
    fn names(folder: &OwnedHandle, least: usize) -> io::Result<Vec<Vec<u16>>> {
        names_from(folder, FileFullDirectoryRestartInfo, least)
    }

    /// Some of the names in `folder` after those [`names`] gave last by this
    /// same handle; none where it gave them all.
    fn names_after(folder: &OwnedHandle) -> io::Result<Vec<Vec<u16>>> {
        names_from(folder, FileFullDirectoryInfo, 1)
    }

    fn names_from(folder: &OwnedHandle, mut class: FILE_INFO_BY_HANDLE_CLASS, least: usize) -> io::Result<Vec<Vec<u16>>> {
        let mut buffer = vec![0u64; 64 * 1024 / 8];
        let mut names = Vec::new();
        while names.len() < least {
            // SAFETY: a buffer as long as said; a handle held open.
            if unsafe { GetFileInformationByHandleEx(folder.as_raw_handle() as HANDLE, class, buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32) } == 0 {
                // SAFETY: reads this thread's last error code.
                if unsafe { GetLastError() } == ERROR_NO_MORE_FILES {
                    break;
                }
                return Err(last_error("GetFileInformationByHandleEx (names)"));
            }
            class = FileFullDirectoryInfo;
            let mut offset = 0usize;
            loop {
                // SAFETY: each entry lies in the buffer, at an offset the
                // last one gave, its name running past the structure: read
                // through a raw pointer to the whole buffer, and unaligned,
                // as not every file system aligns them (rust#104530).
                let (name, next) = unsafe {
                    let entry = buffer.as_ptr().cast::<u8>().add(offset).cast::<FILE_FULL_DIR_INFO>();
                    let units = std::ptr::addr_of!((*entry).FileNameLength).read_unaligned() as usize / 2;
                    let first = std::ptr::addr_of!((*entry).FileName).cast::<u16>();
                    let name: Vec<u16> = (0..units).map(|at| first.add(at).read_unaligned()).collect();
                    (name, std::ptr::addr_of!((*entry).NextEntryOffset).read_unaligned() as usize)
                };
                if name != [b'.' as u16] && name != [b'.' as u16; 2] {
                    names.push(name);
                }
                if next == 0 {
                    break;
                }
                offset += next;
            }
        }
        Ok(names)
    }

    /// One deletion, or several one after another ([`retry_in`]): what it
    /// takes, worked out once, and what it has done.
    struct Walk<'a> {
        /// Whose folders and files may be opened up: this user's (first),
        /// what this process's token makes its own (the Administrators' where
        /// elevated), the container's.
        owners: Vec<Sid>,
        /// What it makes a folder or file it opens up: this user's alone,
        /// and not passed on (each folder gets its own as it is come to).
        list: Descriptor,
        /// The list of the folder things are moved away to, passed on, and
        /// its owner: this user, also where it is an elevated process that
        /// makes it, which Windows would make the Administrators'.
        away_list: Descriptor,
        /// Where things are moved away to; `None`: nothing is.
        away: Option<&'a Path>,
        /// Whether a file this user may delete, and is refused, is moved
        /// too: nothing tries it again after this.
        last: bool,
        /// The one folder in `away` this deletion moves things to, once it has.
        aside: &'a mut Option<PathBuf>,
        /// Those come to so far in the folder being deleted.
        names: usize,
        /// When it is given up on, where it is.
        until: Option<Instant>,
    }

    impl<'a> Walk<'a> {
        fn new(container: Option<&Sid>, away: Option<&'a Path>, last: bool, until: Option<Instant>, aside: &'a mut Option<PathBuf>) -> io::Result<Walk<'a>> {
            let mut owners = owners()?;
            let user = owners[0].to_string();
            owners.extend(container.cloned());
            let kept = format!("O:{user}D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
            Ok(Walk {
                owners,
                // What is already moved away stays an administrator's to delete.
                list: Descriptor::from_sddl(&if away.is_some() { format!("D:P(A;;FA;;;{user})") } else { kept.clone() })?,
                away_list: Descriptor::from_sddl(&kept)?,
                away,
                last,
                aside,
                names: 0,
                until,
            })
        }

        /// Deletes the folder `name` of `above`, and all in it. `above` is
        /// Windows' or the node's own: a folder no run may change.
        fn delete(&mut self, above: &OwnedHandle, name: &[u16]) -> io::Result<()> {
            self.names = 0;
            let Some(top) = self.enter(above, name)? else { return Ok(()) };
            // The folders gone into, each with its name in the one before: kept
            // here, never on the stack, as a run may make them thousands deep.
            let mut into: Vec<(OwnedHandle, Vec<u16>)> = vec![(top, name.to_vec())];
            while let Some((folder, _)) = into.last() {
                let names = names(folder, 1)?;
                let mut deeper = None;
                for name in &names {
                    if let Some(held) = self.enter(folder, name)? {
                        deeper = Some((held, name.clone()));
                        break;
                    }
                }
                if let Some(deeper) = deeper {
                    into.push(deeper);
                } else if names.is_empty() {
                    let Some((folder, name)) = into.pop() else { break };
                    drop(folder);
                    take_out(into.last().map_or(above, |(folder, _)| folder), &name)?;
                }
            }
            Ok(())
        }

        /// Lets this user, and no one else, into `name` in `within`: a folder
        /// where `folder`, else a file with no other name. "Access denied"
        /// where the run saw to it that he may not; any other error where it
        /// is not his to open.
        fn let_in(&self, within: &OwnedHandle, name: &[u16], folder: bool) -> io::Result<()> {
            let held = open(within, name, READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES, if folder { FILE_DIRECTORY_FILE } else { FILE_NON_DIRECTORY_FILE })?;
            let (attributes, tag) = look(&held)?;
            if judge::is_link(attributes, tag) || judge::is_folder(attributes, tag) != folder {
                return Err(io::Error::other(format!("{} is not what it was a moment ago", text(name))));
            }
            if !self.own(&held)? {
                return Err(io::Error::other(format!("{} is another user's: its access list is left as it is", text(name))));
            }
            if !folder && links(&held)? != 1 {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} has another name elsewhere: its access list is left as it is", text(name))));
            }
            set_list(&held, &self.list).map_err(|err| io::Error::new(err.kind(), format!("{}: {err}", text(name))))
        }

        /// The folder `name` of `within`, open to go into with the rights its
        /// list gives.
        fn go_into(within: &OwnedHandle, name: &[u16]) -> io::Result<OwnedHandle> {
            let held = open(within, name, INTO, FILE_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT)?;
            let (attributes, tag) = look(&held)?;
            if !judge::is_folder(attributes, tag) {
                return Err(io::Error::other(format!("{} is not what it was a moment ago", text(name))));
            }
            Ok(held)
        }

        fn own(&self, held: &OwnedHandle) -> io::Result<bool> {
            Walk::owned_by(held, &self.owners)
        }

        fn owned_by(held: &OwnedHandle, owners: &[Sid]) -> io::Result<bool> {
            let mut owner: PSID = null_mut();
            let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
            // SAFETY: a handle open with READ_CONTROL; the descriptor given
            // (which the owner points into) is freed by `Local`.
            let error = unsafe { GetSecurityInfo(held.as_raw_handle() as HANDLE, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, null_mut(), null_mut(), null_mut(), &mut descriptor) };
            if error != ERROR_SUCCESS {
                return Err(win32("GetSecurityInfo (owner)", error));
            }
            let _descriptor = Local(descriptor);
            // SAFETY: valid SIDs, the owner inside the descriptor held above.
            Ok(!owner.is_null() && owners.iter().any(|sid| unsafe { EqualSid(owner, sid.as_psid()) } != 0))
        }

        /// Goes into the folder `name` of `within`, let in first; `None`
        /// where it is no folder, and gone then, or one that could not be
        /// opened up: gone too, deleted if it was empty, else moved away.
        fn enter(&mut self, within: &OwnedHandle, name: &[u16]) -> io::Result<Option<OwnedHandle>> {
            self.names += 1;
            if self.names > NAMES_MOST {
                return Err(io::Error::other(format!("more than {NAMES_MOST} names in it")));
            }
            if self.until.is_some_and(|until| Instant::now() >= until) {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "given up on for now"));
            }
            let denied = |err: &io::Error| err.kind() == io::ErrorKind::PermissionDenied;
            let (attributes, tag) = look(&open(within, name, FILE_READ_ATTRIBUTES, 0)?)?;
            let shut = if judge::is_folder(attributes, tag) {
                match self.let_in(within, name, true) {
                    Ok(()) => return Walk::go_into(within, name).map(Some),
                    // Moved away before, and an administrator's by now, who
                    // may have let this user in: gone into as it is, its list
                    // and its owner left alone.
                    Err(err) if self.away.is_none() => match Walk::go_into(within, name) {
                        Ok(held) => return Ok(Some(held)),
                        Err(_) => err,
                    },
                    Err(err) if denied(&err) => err,
                    Err(err) => return Err(err),
                }
            } else {
                match take_out(within, name) {
                    Err(err) if denied(&err) && !judge::is_link(attributes, tag) => match self.let_in(within, name, false) {
                        // This user may delete it, so it is in use (a program
                        // that runs): an error, for another try, while there is one.
                        Ok(()) if !self.last => return take_out(within, name).map(|()| None),
                        Ok(()) => err,
                        Err(why) if denied(&why) => why,
                        Err(why) => return Err(why),
                    },
                    Err(err) if denied(&err) => err,
                    done => return done.map(|()| None),
                }
            };
            if take_out(within, name).is_err() {
                if self.away.is_none() {
                    return Err(shut);
                }
                self.move_away(within, name).map_err(|moving| judge::said_of(&moving, shut.kind(), format!("{shut}; nor could it be moved away: {moving}")))?;
            }
            Ok(None)
        }

        /// Moves `name` out of `within`, unopened, into this deletion's own
        /// folder of those kept for an administrator.
        fn move_away(&mut self, within: &OwnedHandle, name: &[u16]) -> io::Result<()> {
            let Some(away) = self.away else { return Err(io::Error::other("it is moved nowhere")) };
            let held = open(within, name, DELETE, 0)?;
            let root = self.away_folder(away)?;
            let (path, to) = self.aside_folder(away, &root)?;
            let moved = Walk::rename_into(&held, &to);
            drop(to);
            match (&moved, path.file_name()) {
                (Ok(()), _) => *self.aside = Some(path),
                // Made for nothing: it would count. Kept where it is not empty.
                (Err(_), Some(made)) => drop(take_out(&root, &units(made))),
                _ => {}
            }
            moved
        }

        /// The folder in `root` (the folder `away`) this deletion moves things
        /// to: the one it has, else a new one where there is room.
        fn aside_folder(&self, away: &Path, root: &OwnedHandle) -> io::Result<(PathBuf, OwnedHandle)> {
            const FOLDER: u32 = FILE_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT;
            const FILL: u32 = INTO | FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY;
            if let Some((path, name)) = self.aside.as_ref().filter(|path| path.parent() == Some(away)).and_then(|path| Some((path, path.file_name()?))) {
                match open(root, &units(name), FILL, FOLDER) {
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    held => return Ok((path.clone(), held?)),
                }
            }
            let _room = ROOM.lock().unwrap_or_else(|err| err.into_inner());
            if names(root, AWAY_MOST)?.len() >= AWAY_MOST {
                return Err(judge::Full::error(io::ErrorKind::Other, format!("{} is full: an administrator has to delete what is in it", away.display())));
            }
            let name = random_name()?;
            let held = open_or_make(root, &units(name.as_ref()), None, FILL, FOLDER, Some(&self.away_list))?;
            Ok((away.join(name), held))
        }

        /// Moves what `held` holds into the folder `to`, under a new name.
        fn rename_into(held: &OwnedHandle, to: &OwnedHandle) -> io::Result<()> {
            let units = units(random_name()?.as_ref());
            // Never less than the structure itself; u64s, so it is aligned
            // for the handle it holds.
            let size = (std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName) + units.len() * 2).max(std::mem::size_of::<FILE_RENAME_INFORMATION>());
            let mut buffer = vec![0u64; size.div_ceil(8)];
            let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
            // SAFETY: the buffer holds the structure, zeroed (so it replaces
            // nothing), and the name after it, written in place before the
            // call reads it; both handles are held open.
            let status = unsafe {
                (*info).RootDirectory = to.as_raw_handle() as HANDLE;
                (*info).FileNameLength = (units.len() * 2) as u32;
                std::ptr::copy_nonoverlapping(units.as_ptr(), std::ptr::addr_of_mut!((*info).FileName).cast::<u16>(), units.len());
                let mut said: IO_STATUS_BLOCK = std::mem::zeroed();
                NtSetInformationFile(held.as_raw_handle() as HANDLE, &mut said, info as *const c_void, size as u32, FileRenameInformation)
            };
            if status < 0 {
                // SAFETY: a pure lookup of a status code.
                return Err(win32("NtSetInformationFile (rename)", unsafe { RtlNtStatusToDosError(status) }));
            }
            Ok(())
        }

        /// The folder things are moved away to: made where it is not there,
        /// this user's own, no link, and closed to everyone but him, the
        /// system and administrators whatever it was before.
        fn away_folder(&self, away: &Path) -> io::Result<OwnedHandle> {
            let wpath = wide(away.as_os_str());
            // SAFETY: a NUL-ended path and a descriptor alive for the call.
            if unsafe { CreateDirectoryW(wpath.as_ptr(), &self.away_list.attributes()) } == 0 {
                // SAFETY: reads this thread's last error code.
                let code = unsafe { GetLastError() };
                if code != ERROR_ALREADY_EXISTS {
                    return Err(win32(&format!("{}: CreateDirectoryW", away.display()), code));
                }
            }
            let held = folder_itself(away, FILE_ADD_SUBDIRECTORY | READ_CONTROL | WRITE_DAC).map_err(|err| judge::shut_out_of(away, err))?;
            if !self.own(&held)? {
                return Err(not_this_users(away));
            }
            set_list(&held, &self.away_list)?;
            // The Administrators', which only an elevated process gets past
            // the check above with: this user's again, or their node, which
            // is not elevated, would be refused there. By the handle checked,
            // never the path again.
            if !Walk::owned_by(&held, &self.owners[..1])? {
                set(&again(&held, away, WRITE_OWNER)?, OWNER_SECURITY_INFORMATION, &self.away_list)?;
            }
            Ok(held)
        }
    }

    /// Deletes `path`, a folder a run wrote in, and all in it (see the
    /// module's notes): the folder of the container `container`, or one it
    /// was granted. What had to be moved goes into one folder in `away`, named
    /// in `aside` whatever comes after: the one there, where a try before this
    /// one made it. Stops at the first thing it can do neither with, a file
    /// that is only in use among them unless this is the `last` try.
    pub(super) fn remove(path: &Path, container: Option<&Sid>, away: &Path, last: bool, aside: &mut Option<PathBuf>) -> io::Result<()> {
        let (Some(above), Some(name)) = (path.parent(), path.file_name()) else { return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a run's folder")) };
        let mut walk = Walk::new(container, Some(away), last, None, aside)?;
        // On a way to it no run may change, and no link itself.
        let above = folder_itself(above, 0)?;
        walk.delete(&above, &units(name))
    }

    /// Tries again to delete each folder in `away`, one an earlier deletion
    /// moved things to: as far as the first thing in it that cannot be, which
    /// keeps it, and for [`RETRY_MOST`] in all. Moves nothing.
    pub(super) fn retry(away: &Path) -> io::Result<Retried> {
        retry_until(away, Instant::now() + RETRY_MOST)
    }

    /// [`retry`], given up on at `until`, which is looked at before each.
    pub(super) fn retry_until(away: &Path, until: Instant) -> io::Result<Retried> {
        match own_folder(away) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Retried::default()),
            held => retry_in(&held?, away, until),
        }
    }

    /// [`retry_until`] in the folder `held` holds: that one to the last,
    /// whatever is at its path `away` by then, which only names what it says.
    pub(super) fn retry_in(held: &OwnedHandle, away: &Path, until: Instant) -> io::Result<Retried> {
        retry_listed(held, away, until, names_after)
    }

    /// [`retry_in`], with what lists those past the first it looks at
    /// ([`names_after`]): where that fails, the first are tried all the same.
    pub(super) fn retry_listed(held: &OwnedHandle, away: &Path, until: Instant, after: impl FnOnce(&OwnedHandle) -> io::Result<Vec<Vec<u16>>>) -> io::Result<Retried> {
        let kept = names(held, RETRIED_LEAST)?;
        let past = judge::untried_past(kept.len(), RETRIED_LEAST, || after(held).map(|more| more.len()));
        let mut retried = Retried { untried: past, ..Retried::default() };
        let mut nowhere = None;
        let mut walk = Walk::new(None, None, false, Some(until), &mut nowhere)?;
        for (at, name) in kept.iter().enumerate() {
            if Instant::now() >= until {
                retried.untried += kept.len() - at;
                break;
            }
            match walk.delete(held, name) {
                Ok(()) => retried.deleted += 1,
                Err(err) if err.kind() == io::ErrorKind::TimedOut && Instant::now() >= until => retried.untried += 1,
                Err(err) => {
                    retried.kept += 1;
                    retried.first.get_or_insert_with(|| (away.join(OsString::from_wide(name)), err.to_string()));
                }
            }
        }
        Ok(retried)
    }

    /// The folder at `path` itself, open to list; an error where it is
    /// another user's.
    pub(super) fn own_folder(path: &Path) -> io::Result<OwnedHandle> {
        let held = folder_itself(path, READ_CONTROL).map_err(|err| judge::shut_out_of(path, err))?;
        if !Walk::owned_by(&held, &owners()?)? {
            return Err(not_this_users(path));
        }
        Ok(held)
    }

    /// Said of the folder things are moved away to where it is not this
    /// user's: an administrator may have taken it with what is in it.
    fn not_this_users(away: &Path) -> io::Error {
        io::Error::other(format!("{} itself is another user's or the administrators': nothing is deleted in it, nor moved to it, until an administrator makes this user the owner of that folder again, not only of what is in it", away.display()))
    }

    fn random_name() -> io::Result<String> {
        Ok(format!("{:016x}{:016x}", random_u64()?, random_u64()?))
    }

    /// Gives `path` itself the list `sddl`, as a run would.
    #[cfg(test)]
    pub(super) fn give_list(path: &Path, sddl: &str) {
        let held: OwnedHandle = std::fs::OpenOptions::new().access_mode(WRITE_DAC).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path).unwrap().into();
        give_list_by(&held, sddl);
    }

    /// The same by a handle that has the right to.
    #[cfg(test)]
    pub(super) fn give_list_by(held: &OwnedHandle, sddl: &str) {
        try_list_by(held, sddl).unwrap();
    }

    #[cfg(test)]
    pub(super) fn try_list_by(held: &OwnedHandle, sddl: &str) -> io::Result<()> {
        set_list(held, &Descriptor::from_sddl(sddl)?)
    }

    #[cfg(test)]
    pub(super) fn is_owned_by(path: &Path, owner: &Sid) -> bool {
        Walk::owned_by(&folder_itself(path, READ_CONTROL).unwrap(), std::slice::from_ref(owner)).unwrap()
    }
}

/// Keeps a program in the container from making a key in the profile's part
/// of the registry, or a link, or from changing a key's list or owner there.
/// Windows gives its package SID every right on both of the profile's keys
/// (`Storage\<name>`, `Mappings\<sid>\Children`), and what is made in them
/// may be given a list that keeps even Windows' own call from deleting the
/// profile (live on build 26300: an empty one under `Mappings`, one that
/// names `OWNER RIGHTS` under either). A value may still be written, and
/// goes with its key. Every key there now is held, by handle and through no
/// link, and read again after. A key that is not there holds nothing.
///
/// It may still delete them (not `Mappings\<sid>`, which Windows refuses it):
/// whichever it does, the profile is deleted, found and made again all the same
/// (live on build 26300, every combination).
fn hold_registry(profile: &Profile) -> io::Result<()> {
    for path in [format!(r"{STORAGE}\{}", profile.name.to_ascii_lowercase()), format!(r"{MAPPINGS}\{}\Children", profile.sid)] {
        if let Some(key) = RegKey::open_with(HKEY_CURRENT_USER, &path, KEY_READ | READ_CONTROL | WRITE_DAC)? {
            hold_key(&key, &profile.sid, 0).map_err(|err| io::Error::new(err.kind(), format!("HKCU\\{path}: {err}")))?;
        }
    }
    Ok(())
}

/// What a container may not do to a key of its profile's.
const KEY_WITHHELD: u32 = KEY_CREATE_SUB_KEY | KEY_CREATE_LINK | WRITE_DAC | WRITE_OWNER;

fn hold_key(key: &RegKey, sid: &Sid, depth: usize) -> io::Result<()> {
    if depth > 16 {
        return Err(io::Error::other("its keys go too deep"));
    }
    if key.lets(sid, KEY_WITHHELD)? {
        key.set_entry(sid, KEY_ALL_ACCESS & !KEY_WITHHELD)?;
        if key.lets(sid, KEY_WITHHELD)? {
            return Err(io::Error::other("its container may still make keys in it"));
        }
    }
    for name in key.subkeys()? {
        if let Some(inner) = RegKey::open_with(key.0, &name, KEY_READ | READ_CONTROL | WRITE_DAC)? {
            hold_key(&inner, sid, depth + 1).map_err(|err| io::Error::new(err.kind(), format!("{name}: {err}")))?;
        }
    }
    Ok(())
}

/// A folder Windows itself says the place of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownFolder {
    /// This user's `%LOCALAPPDATA%`, under which their containers' own
    /// folders are.
    LocalAppData,
    /// Every user's `%ProgramData%`.
    ProgramData,
}

/// Where `folder` is (`SHGetKnownFolderPath`): what Windows says, never what
/// an environment variable does, which whoever starts a program may set.
pub fn known_folder(folder: KnownFolder) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, FOLDERID_ProgramData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let id = match folder {
        KnownFolder::LocalAppData => FOLDERID_LocalAppData,
        KnownFolder::ProgramData => FOLDERID_ProgramData,
    };
    let mut text: PWSTR = null_mut();
    // SAFETY: this process's own user (no token); the NUL-ended string given
    // is copied, then freed once, as the call says even where it fails.
    unsafe {
        let hr = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT as u32, null_mut(), &mut text);
        let path = if hr < 0 || text.is_null() {
            Err(hresult("SHGetKnownFolderPath", hr))
        } else {
            let len = (0..).take_while(|&at| *text.add(at) != 0).count();
            Ok(PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(text, len))))
        };
        CoTaskMemFree(text.cast());
        path.and_then(|path| if path.is_absolute() { Ok(path) } else { Err(io::Error::other(format!("{folder:?} is not an absolute path"))) })
    }
}

/// The AppContainer profiles of this user whose name starts with `prefix`
/// (which must start with [`PROFILE_PREFIX`]; case aside): `(name, package
/// SID)`, the name as Windows keeps it (lowercased), read from the user's
/// own registry (Windows has no call that lists them).
pub fn profiles(prefix: &str) -> io::Result<Vec<(String, String)>> {
    // Windows keeps a profile's name lowercased (its `Moniker`), and names
    // are told apart without case.
    let prefix = prefix.to_ascii_lowercase();
    if !prefix.starts_with(&PROFILE_PREFIX.to_ascii_lowercase()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("only profiles named {PROFILE_PREFIX}… are Pill's")));
    }
    let mut found = Vec::new();
    let Some(mappings) = RegKey::open(HKEY_CURRENT_USER, MAPPINGS)? else { return Ok(found) };
    for sid in mappings.subkeys()? {
        let Some(key) = RegKey::open(mappings.0, &sid)? else { continue };
        if let Some(name) = key.string("Moniker")? {
            if name.to_ascii_lowercase().starts_with(&prefix) {
                found.push((name, sid));
            }
        }
    }
    Ok(found)
}

/// Deletes every profile named `prefix…` but those in `keep`: what a run
/// that crashed or a node that was killed left behind. Called at start;
/// gives back the names deleted. One that cannot be deleted holds up none
/// after it; the error then names each that could not ([`Swept::whole`]).
///
/// `prefix` must be one of the two scopes a sweep is for
/// ([`validate_reconcile_prefix`]): `Pill.Probe.`, or one install's
/// [`install_profile_prefix`] (`Pill.Run.<hash>.`). Bare `Pill.` and bare
/// `Pill.Run.` (every install's profiles, and so another node's running
/// ones), `Pill.Integrations.…` (an install's network profile) and any
/// other scope are refused with [`io::ErrorKind::InvalidInput`]. A node
/// sweeps its own install alone with [`sweep_install`].
pub fn reconcile(prefix: &str, keep: &[&str]) -> io::Result<Vec<String>> {
    swept(prefix, keep, &mut Patience::new())?.whole()
}

/// [`reconcile`] for the install whose data folder is `data`: its own
/// per-run profiles ([`install_profile_prefix`]) but those in `keep`, never
/// another install's.
pub fn reconcile_install(data: &Path, keep: &[&str]) -> io::Result<Vec<String>> {
    sweep_install(data, keep, &mut Patience::new())?.whole()
}

/// [`reconcile_install`], saying both what was deleted and what could not
/// be: every one is tried before any is waited for, and the waiting is no
/// longer in all than is left of `patience`. An error only where the
/// profiles could not be listed.
pub fn sweep_install(data: &Path, keep: &[&str], patience: &mut Patience) -> io::Result<Swept> {
    swept(&install_profile_prefix(data), keep, patience)
}

fn swept(prefix: &str, keep: &[&str], patience: &mut Patience) -> io::Result<Swept> {
    validate_reconcile_prefix(prefix)?;
    let ours = profiles(prefix)?.into_iter().map(|(name, _)| name).filter(|name| valid_name(name) && !keep.iter().any(|kept| kept.eq_ignore_ascii_case(name)));
    Ok(judge::sweep(ours.collect(), patience, std::thread::sleep, |name, aside| Profile::delete_within(name, &mut Patience::none(), aside)))
}

/// A registry key opened for reading, closed once.
struct RegKey(HKEY);

impl RegKey {
    fn open(parent: HKEY, path: &str) -> io::Result<Option<RegKey>> {
        RegKey::open_with(parent, path, KEY_READ)
    }

    /// With `access`; the key `path` names itself, never where a link there
    /// leads.
    fn open_with(parent: HKEY, path: &str, access: u32) -> io::Result<Option<RegKey>> {
        let wpath = wide_str(path);
        let mut key: HKEY = null_mut();
        // SAFETY: a NUL-ended path; the key given is closed by Drop.
        let error = unsafe { RegOpenKeyExW(parent, wpath.as_ptr(), REG_OPTION_OPEN_LINK, access, &mut key) };
        match error {
            ERROR_SUCCESS => Ok(Some(RegKey(key))),
            2 | 3 => Ok(None),
            code => Err(win32("RegOpenKeyExW", code)),
        }
    }

    fn subkeys(&self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for index in 0.. {
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            // SAFETY: the buffer is as long as said.
            let error = unsafe { RegEnumKeyExW(self.0, index, buf.as_mut_ptr(), &mut len, null(), null_mut(), null_mut(), null_mut()) };
            match error {
                ERROR_SUCCESS => names.push(String::from_utf16_lossy(&buf[..len as usize])),
                ERROR_NO_MORE_ITEMS => break,
                code => return Err(win32("RegEnumKeyExW", code)),
            }
        }
        Ok(names)
    }

    fn string(&self, value: &str) -> io::Result<Option<String>> {
        let wvalue = wide_str(value);
        let mut kind = 0u32;
        let mut buf = [0u16; 512];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: the buffer is as long as said, in bytes.
        let error = unsafe { RegQueryValueExW(self.0, wvalue.as_ptr(), null(), &mut kind, buf.as_mut_ptr().cast(), &mut len) };
        match error {
            ERROR_SUCCESS if kind == REG_SZ => {
                let units = &buf[..(len as usize / 2).min(buf.len())];
                let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
                Ok(Some(String::from_utf16_lossy(&units[..end])))
            }
            ERROR_SUCCESS | 2 => Ok(None),
            code => Err(win32("RegQueryValueExW", code)),
        }
    }
}

impl RegKey {
    /// Its access list, and the descriptor that holds it.
    fn list(&self) -> io::Result<(*mut ACL, Local)> {
        let mut dacl: *mut ACL = null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: a key open with READ_CONTROL; the descriptor given (which
        // the list points into) is freed by `Local`.
        let error = unsafe { GetSecurityInfo(self.0 as HANDLE, SE_REGISTRY_KEY, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut dacl, null_mut(), &mut descriptor) };
        if error != ERROR_SUCCESS {
            return Err(win32("GetSecurityInfo (key)", error));
        }
        if dacl.is_null() {
            return Err(io::Error::other("it has no access list: anyone may change it"));
        }
        Ok((dacl, Local(descriptor)))
    }

    /// Whether an entry of its list lets `sid` do any of `rights`.
    fn lets(&self, sid: &Sid, rights: u32) -> io::Result<bool> {
        /// `INHERIT_ONLY_ACE` (winnt.h): an entry only for what is made inside.
        const INHERIT_ONLY: u8 = 0x8;
        let (dacl, _descriptor) = self.list()?;
        // SAFETY: the list inside the descriptor held above; an allowed
        // entry (type 0) is read as such.
        unsafe {
            for index in 0..u32::from((*dacl).AceCount) {
                let mut ace: *mut c_void = null_mut();
                if GetAce(dacl, index, &mut ace) == 0 {
                    return Err(last_error("GetAce"));
                }
                let header = &*(ace as *const ACE_HEADER);
                if header.AceType != 0 || header.AceFlags & INHERIT_ONLY != 0 {
                    continue;
                }
                let allowed = &*(ace as *const ACCESS_ALLOWED_ACE);
                if allowed.Mask & (rights | GENERIC_WRITE | GENERIC_ALL) != 0 && EqualSid(std::ptr::addr_of!(allowed.SidStart) as PSID, sid.as_psid()) != 0 {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Makes `sid`'s one entry of its own on it, passed on to the keys in it,
    /// `mask`; the others, and its protection from inheritance, stay.
    fn set_entry(&self, sid: &Sid, mask: u32) -> io::Result<()> {
        let (dacl, descriptor) = self.list()?;
        let mut control = 0u16;
        let mut revision = 0u32;
        // SAFETY: the descriptor read above.
        if unsafe { GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision) } == 0 {
            return Err(last_error("GetSecurityDescriptorControl"));
        }
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: mask,
            grfAccessMode: SET_ACCESS,
            grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
            Trustee: TRUSTEE_W { pMultipleTrustee: null_mut(), MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE, TrusteeForm: TRUSTEE_IS_SID, TrusteeType: TRUSTEE_IS_UNKNOWN, ptstrName: sid.as_psid().cast() },
        };
        let mut new_acl: *mut ACL = null_mut();
        // SAFETY: the entry and its SID outlive the call; the list it makes
        // is LocalAlloc'd and freed by `Local`.
        let error = unsafe { SetEntriesInAclW(1, &entry, dacl, &mut new_acl) };
        if error != ERROR_SUCCESS {
            return Err(win32("SetEntriesInAclW", error));
        }
        let _new_acl = Local(new_acl.cast());
        let protection = if control & SE_DACL_PROTECTED != 0 { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
        // SAFETY: a key open with WRITE_DAC and the list made above.
        let error = unsafe { SetSecurityInfo(self.0 as HANDLE, SE_REGISTRY_KEY, DACL_SECURITY_INFORMATION | protection, null_mut(), null_mut(), new_acl, null()) };
        if error != ERROR_SUCCESS {
            return Err(win32("SetSecurityInfo (key)", error));
        }
        Ok(())
    }
}

impl Drop for RegKey {
    fn drop(&mut self) {
        // SAFETY: a key opened by `open`, closed once.
        unsafe { RegCloseKey(self.0) };
    }
}

// ------------------------------------------------------- folder access lists

/// What a SID is granted on a file or folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Read, never run: a run's secret files, a profile's read-only data.
    Read,
    /// Read and run: a Pill-managed program and its folder.
    ReadExecute,
    /// Read, write, make and delete inside, never run: a run's own folder,
    /// its profile's.
    ReadWrite,
}

impl Access {
    fn mask(self) -> u32 {
        match self {
            Access::Read => FILE_GENERIC_READ,
            Access::ReadExecute => FILE_GENERIC_READ | FILE_GENERIC_EXECUTE,
            Access::ReadWrite => FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE | FILE_DELETE_CHILD,
        }
    }
}

/// Grants `sid` `access` on `path` (and, for a folder, everything made in
/// it): an explicit entry added to its access list, the rest kept, its
/// protection from inheritance kept as it was.
///
/// The Win32 named-security calls this makes (`GetNamedSecurityInfoW`,
/// `SetNamedSecurityInfoW`) follow a reparse point **at `path` itself**: a
/// junction or symbolic link there has its *target*'s access list changed.
/// So grant only paths the node made itself and still holds (a run's
/// folder, a profile's, a Pill-managed program), or the real path, its links
/// followed just before, of a program this machine had already and the run
/// starts (one on the `PATH`, such as `node.exe`); never one a run or
/// another user could replace with a link.
pub fn grant(path: &Path, sid: &Sid, access: Access) -> io::Result<()> {
    let inherit = if path.is_dir() { SUB_CONTAINERS_AND_OBJECTS_INHERIT } else { NO_INHERITANCE };
    set_entry(path, sid, access.mask(), GRANT_ACCESS, inherit)
}

/// Takes the **explicit** entries naming `sid` off `path`'s access list
/// (`REVOKE_ACCESS`): what [`grant`] added there. Entries `path` inherits
/// from a parent naming `sid` stay until they are revoked on that parent
/// (inherited entries are the parent's to change). As [`grant`], it
/// follows a reparse point at `path` itself: only for a path [`grant`] may
/// be given.
pub fn revoke(path: &Path, sid: &Sid) -> io::Result<()> {
    set_entry(path, sid, 0, REVOKE_ACCESS, NO_INHERITANCE)
}

/// Whether an **explicit** entry of `path`'s access list names `sid`: what
/// [`grant`] adds and [`revoke`] takes off, even one that failed partway.
/// Never where a parent's entry is inherited.
pub fn names(path: &Path, sid: &Sid) -> io::Result<bool> {
    /// `INHERITED_ACE` (winnt.h).
    const INHERITED: u8 = 0x10;
    let wpath = wide(path.as_os_str());
    let mut dacl: *mut ACL = null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: a NUL-ended path; the descriptor given (which the list points
    // into) is LocalAlloc'd and freed by `Local`.
    let error = unsafe { GetNamedSecurityInfoW(wpath.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut dacl, null_mut(), &mut descriptor) };
    if error != ERROR_SUCCESS {
        return Err(win32(&format!("{}: GetNamedSecurityInfoW", path.display()), error));
    }
    let _descriptor = Local(descriptor);
    if dacl.is_null() {
        return Ok(false);
    }
    // SAFETY: the list inside the descriptor held above; only the entry
    // kinds whose SID follows the mask (allowed, denied) are read as such.
    unsafe {
        for index in 0..u32::from((*dacl).AceCount) {
            let mut ace: *mut c_void = null_mut();
            if GetAce(dacl, index, &mut ace) == 0 {
                return Err(last_error("GetAce"));
            }
            let header = &*(ace as *const ACE_HEADER);
            if header.AceType <= 1 && header.AceFlags & INHERITED == 0 {
                let named = std::ptr::addr_of!((*(ace as *const ACCESS_ALLOWED_ACE)).SidStart) as PSID;
                if EqualSid(named, sid.as_psid()) != 0 {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// Has everything in the folder `dir` take the access its own folder has:
/// each file or folder in it whose access list is protected from inheritance
/// is given an empty one that is not, so that [`grant`] on `dir` opens it
/// too. An installer may leave such files (uv does, where two packages have
/// the same one). `dir` itself is left as it is, and so is a link or junction
/// in it, with all it leads to. How many were changed.
///
/// A file with a second name elsewhere is one file with one list: only for a
/// folder an installer was told to copy into.
pub fn inherit_within(dir: &Path) -> io::Result<usize> {
    use std::os::windows::fs::MetadataExt;
    // Its real path is the `\\?\` form, which Windows' own calls take past
    // 260 characters, as deep a package goes.
    let mut folders = vec![std::fs::canonicalize(dir)?];
    let mut changed = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let path = entry?.path();
            let meta = std::fs::symlink_metadata(&path)?;
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            // A folder before what is in it, which then takes its new list.
            changed += usize::from(take_inherited(&path)?);
            if meta.is_dir() {
                folders.push(path);
            }
        }
    }
    Ok(changed)
}

/// [`inherit_within`]'s change to one file or folder that is no link.
fn take_inherited(path: &Path) -> io::Result<bool> {
    let _held = ACL_EDIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let wpath = wide(path.as_os_str());
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: a NUL-ended path; the descriptor given is LocalAlloc'd and
    // freed by `Local`.
    let error = unsafe { GetNamedSecurityInfoW(wpath.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), null_mut(), null_mut(), &mut descriptor) };
    if error != ERROR_SUCCESS {
        return Err(win32(&format!("{}: GetNamedSecurityInfoW", path.display()), error));
    }
    let _descriptor = Local(descriptor);
    let (mut control, mut revision) = (0u16, 0u32);
    // SAFETY: the descriptor read above.
    if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
        return Err(last_error("GetSecurityDescriptorControl"));
    }
    if control & SE_DACL_PROTECTED == 0 {
        return Ok(false);
    }
    let none = ACL { AclRevision: 2, Sbz1: 0, AclSize: std::mem::size_of::<ACL>() as u16, AceCount: 0, Sbz2: 0 };
    // SAFETY: a NUL-ended path and a list with no entries; to it the call
    // adds those the parent folder passes down.
    let error = unsafe { SetNamedSecurityInfoW(wpath.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION | UNPROTECTED_DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &none, null()) };
    if error != ERROR_SUCCESS {
        return Err(win32(&format!("{}: SetNamedSecurityInfoW", path.display()), error));
    }
    Ok(true)
}

/// Held across a file access list's read, change and write, so two threads
/// of this process granting at once never lose each other's entry.
static ACL_EDIT: Mutex<()> = Mutex::new(());

fn set_entry(path: &Path, sid: &Sid, mask: u32, mode: i32, inherit: u32) -> io::Result<()> {
    let _held = ACL_EDIT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let wpath = wide(path.as_os_str());
    let mut dacl: *mut ACL = null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: a NUL-ended path; the descriptor given (which the list points
    // into) is LocalAlloc'd and freed by `Local`.
    let error = unsafe { GetNamedSecurityInfoW(wpath.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut dacl, null_mut(), &mut descriptor) };
    if error != ERROR_SUCCESS {
        return Err(win32(&format!("{}: GetNamedSecurityInfoW", path.display()), error));
    }
    let _descriptor = Local(descriptor);
    let mut control = 0u16;
    let mut revision = 0u32;
    // SAFETY: the descriptor read above.
    if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
        return Err(last_error("GetSecurityDescriptorControl"));
    }
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: mask,
        grfAccessMode: mode,
        grfInheritance: inherit,
        Trustee: TRUSTEE_W { pMultipleTrustee: null_mut(), MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE, TrusteeForm: TRUSTEE_IS_SID, TrusteeType: TRUSTEE_IS_UNKNOWN, ptstrName: sid.as_psid().cast() },
    };
    let mut new_acl: *mut ACL = null_mut();
    // SAFETY: the entry and its SID outlive the call; the list it makes
    // is LocalAlloc'd and freed by `Local`.
    let error = unsafe { SetEntriesInAclW(1, &entry, dacl, &mut new_acl) };
    if error != ERROR_SUCCESS {
        return Err(win32(&format!("{}: SetEntriesInAclW", path.display()), error));
    }
    let _new_acl = Local(new_acl.cast());
    // Kept as it was: a protected list stays protected (an owner-only
    // folder never starts taking what is granted above it).
    let protection = if control & SE_DACL_PROTECTED != 0 { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
    // SAFETY: a NUL-ended path and the list made above.
    let error = unsafe { SetNamedSecurityInfoW(wpath.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION | protection, null_mut(), null_mut(), new_acl, null()) };
    if error != ERROR_SUCCESS {
        return Err(win32(&format!("{}: SetNamedSecurityInfoW", path.display()), error));
    }
    Ok(())
}

// ----------------------------------------------------------------- desktops

/// A desktop of a confined child's own (see the module's notes: the
/// `0xC0000142` fix), on a window station of its own where this logon may
/// make one, else on this process's window station, which is then made to
/// let the container in. Its access lists name SYSTEM, the node's user, and
/// the SIDs it was made for; closed when dropped (the objects live on while
/// a process is still on them).
///
/// Making a window station needs a right a standard user's network logon
/// (an SSH session, a service's) lacks in session 0; there the desktop is
/// made on the logon's own `Service-0x0-<luid>$` station, and that station
/// is given one entry for the package SID ([`WINSTA_PACKAGE`]: enough for
/// `user32` to start, never `WINSTA_READSCREEN`, `WINSTA_EXITWINDOWS` or
/// `WRITE_DAC`), counted per package SID in this process ([`SWITCH`]) and
/// taken off again when its last desktop here goes, so the station's list
/// never grows with each run. The Job's UI limits keep the child off that
/// station's clipboard, atoms and other desktops.
///
/// That count is this process's alone, while the kernel's entry is one per
/// (station, package SID): a package SID must be used by **one process per
/// logon station** (the module's notes), or one process's last drop takes
/// the entry off under another's running children.
pub struct Desktop {
    /// Ours alone; null when the desktop is on this process's own station.
    station: HWINSTA,
    desktop: HDESK,
    /// `<station>\<desktop>`, NUL-ended, as `STARTUPINFOW.lpDesktop`.
    path: Vec<u16>,
    /// On this process's own station: its name and the package SIDs it was
    /// let in for, given back on drop.
    granted: Option<(String, Vec<Sid>)>,
}

// SAFETY: window station and desktop handles are plain kernel handles,
// usable from any thread; this value only closes them.
unsafe impl Send for Desktop {}
// SAFETY: as above; nothing is mutated through `&Desktop`.
unsafe impl Sync for Desktop {}

/// Held while this process's window station is switched to make a desktop
/// on another (`CreateDesktopW` makes it on the calling process's own), and
/// while a desktop is made on its own or given back. It holds how many of
/// this process's desktops rely on each (station, package SID) entry
/// [`Desktop::this_station`] added.
///
/// Per process, by design: the kernel's station entry is per (station,
/// SID) across every process, so this count is right only while each
/// package SID is used by **one process per logon station** (the module's
/// notes). Lock order: `SWITCH` is never taken under
/// [`crate::process::spawn_lock`] ([`spawn`] makes its [`Desktop`] first,
/// and a failed spawn gives the lock back before the desktop drops), nor
/// with `ACL_EDIT` held.
static SWITCH: Mutex<Vec<(String, Sid, usize)>> = Mutex::new(Vec::new());

/// `UOI_NAME` (winuser.h): an object's name.
const UOI_NAME: i32 = 2;
/// `READ_CONTROL | WRITE_DAC`: what admitting a package to this process's
/// window station opens it with.
const STATION_DAC: u32 = 0x2_0000 | 0x4_0000;

impl Desktop {
    /// A new desktop, `packages` let in as a confined child needs
    /// (`user32`'s start), never to hook, record, switch or exit.
    ///
    /// Each of `packages` must be used by this process alone on this logon
    /// station (**one process per package SID per logon station**: see
    /// [`SWITCH`]). Takes `SWITCH`; never call it holding
    /// [`crate::process::spawn_lock`].
    pub fn new(packages: &[&Sid]) -> io::Result<Desktop> {
        match Desktop::own_station(packages) {
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => Desktop::this_station(packages),
            made => made,
        }
    }

    /// Whether it is on a window station of its own.
    pub fn has_own_station(&self) -> bool {
        !self.station.is_null()
    }

    fn sddl(all: u32, package: u32, packages: &[&Sid]) -> io::Result<Descriptor> {
        let user = User::current()?;
        let user = sid_text(user.sid());
        let mut sddl = format!("D:P(A;;{all:#x};;;SY)(A;;{all:#x};;;{user})");
        for sid in packages {
            sddl.push_str(&format!("(A;;{package:#x};;;{sid})"));
        }
        Descriptor::from_sddl(&sddl)
    }

    fn own_station(packages: &[&Sid]) -> io::Result<Desktop> {
        let station_sd = Desktop::sddl(WINSTA_ALL, WINSTA_PACKAGE, packages)?;
        let desktop_sd = Desktop::sddl(DESKTOP_ALL, DESKTOP_PACKAGE, packages)?;
        let name = format!("pill-ac-{}-{:016x}", std::process::id(), random_u64()?);
        let wname = wide_str(&name);
        let wdesktop = wide_str("confined");
        let _held = SWITCH.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY: NUL-ended names and descriptors alive for the calls; the
        // process's window station is switched back on every path, under
        // `SWITCH`; the handles made are owned by the value returned, or
        // closed here.
        unsafe {
            let previous = GetProcessWindowStation();
            if previous.is_null() {
                return Err(last_error("GetProcessWindowStation"));
            }
            let station = CreateWindowStationW(wname.as_ptr(), CWF_CREATE_ONLY, WINSTA_ALL, &station_sd.attributes());
            if station.is_null() {
                return Err(last_error("CreateWindowStationW"));
            }
            if SetProcessWindowStation(station) == 0 {
                let error = last_error("SetProcessWindowStation");
                CloseWindowStation(station);
                return Err(error);
            }
            let desktop = CreateDesktopW(wdesktop.as_ptr(), null(), null(), 0, DESKTOP_ALL, &desktop_sd.attributes());
            let error = last_error("CreateDesktopW");
            if SetProcessWindowStation(previous) == 0 {
                // Never left on the new one: that would change what every
                // later window of this process sees.
                let restore = last_error("SetProcessWindowStation (restore)");
                if !desktop.is_null() {
                    CloseDesktop(desktop);
                }
                CloseWindowStation(station);
                return Err(restore);
            }
            if desktop.is_null() {
                CloseWindowStation(station);
                return Err(error);
            }
            Ok(Desktop { station, desktop, path: wide_str(&format!("{name}\\confined")), granted: None })
        }
    }

    fn this_station(packages: &[&Sid]) -> io::Result<Desktop> {
        let desktop_sd = Desktop::sddl(DESKTOP_ALL, DESKTOP_PACKAGE, packages)?;
        let name = format!("pill-ac-{}-{:016x}", std::process::id(), random_u64()?);
        let wname = wide_str(&name);
        let mut grants = SWITCH.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY: this process's own station handle is never closed; buffers
        // are as long as said; the desktop made is owned by the value
        // returned.
        unsafe {
            let current = GetProcessWindowStation();
            if current.is_null() {
                return Err(last_error("GetProcessWindowStation"));
            }
            let mut buf = [0u16; 256];
            let mut needed = 0u32;
            if GetUserObjectInformationW(current, UOI_NAME, buf.as_mut_ptr().cast(), (buf.len() * 2) as u32, &mut needed) == 0 {
                return Err(last_error("GetUserObjectInformationW"));
            }
            let len = buf.iter().position(|u| *u == 0).unwrap_or(buf.len());
            let station_name = String::from_utf16_lossy(&buf[..len]);
            // Only the SIDs no desktop of this process has let in yet.
            let new: Vec<&Sid> = packages.iter().copied().filter(|sid| !grants.iter().any(|(st, s, _)| *st == station_name && s == *sid)).collect();
            if !new.is_empty() {
                station_entries(&station_name, &new, GRANT_ACCESS)?;
            }
            let desktop = CreateDesktopW(wname.as_ptr(), null(), null(), 0, DESKTOP_ALL, &desktop_sd.attributes());
            if desktop.is_null() {
                let error = last_error("CreateDesktopW");
                if !new.is_empty() {
                    let _ = station_entries(&station_name, &new, REVOKE_ACCESS);
                }
                return Err(error);
            }
            for sid in packages {
                match grants.iter_mut().find(|(st, s, _)| *st == station_name && s == *sid) {
                    Some(entry) => entry.2 += 1,
                    None => grants.push((station_name.clone(), (*sid).clone(), 1)),
                }
            }
            let granted = Some((station_name.clone(), packages.iter().map(|sid| (*sid).clone()).collect()));
            Ok(Desktop { station: null_mut(), desktop, path: wide_str(&format!("{station_name}\\{name}")), granted })
        }
    }

    /// `<station>\<desktop>`, as a child is started on it.
    pub fn path(&self) -> String {
        String::from_utf16_lossy(&self.path[..self.path.len() - 1])
    }
}

/// Adds (`GRANT_ACCESS`, [`WINSTA_PACKAGE`]) or takes off (`REVOKE_ACCESS`)
/// an entry for each of `packages` on the window station `name`'s access
/// list, the rest kept. Called under [`SWITCH`].
fn station_entries(name: &str, packages: &[&Sid], mode: i32) -> io::Result<()> {
    let wname = wide_str(name);
    // SAFETY: a NUL-ended name; the station opened is closed below.
    let station = unsafe { OpenWindowStationW(wname.as_ptr(), 0, STATION_DAC) };
    if station.is_null() {
        return Err(last_error(&format!("OpenWindowStationW ({name}, to let the container in or out)")));
    }
    let changed = change_station(station, packages, mode);
    // SAFETY: the station opened above, closed once.
    unsafe { CloseWindowStation(station) };
    changed
}

fn change_station(station: HWINSTA, packages: &[&Sid], mode: i32) -> io::Result<()> {
    let mut dacl: *mut ACL = null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: a station handle with READ_CONTROL; the descriptor given (the
    // list points into it) is LocalAlloc'd and freed by `Local`.
    let error = unsafe { GetSecurityInfo(station, SE_WINDOW_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), &mut dacl, null_mut(), &mut descriptor) };
    if error != ERROR_SUCCESS {
        return Err(win32("GetSecurityInfo (window station)", error));
    }
    let _descriptor = Local(descriptor);
    let entries: Vec<EXPLICIT_ACCESS_W> = packages
        .iter()
        .map(|sid| EXPLICIT_ACCESS_W {
            grfAccessPermissions: if mode == GRANT_ACCESS { WINSTA_PACKAGE } else { 0 },
            grfAccessMode: mode,
            grfInheritance: NO_INHERITANCE,
            Trustee: TRUSTEE_W { pMultipleTrustee: null_mut(), MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE, TrusteeForm: TRUSTEE_IS_SID, TrusteeType: TRUSTEE_IS_UNKNOWN, ptstrName: sid.as_psid().cast() },
        })
        .collect();
    let mut new_acl: *mut ACL = null_mut();
    // SAFETY: the entries and their SIDs outlive the call; the list made is
    // LocalAlloc'd and freed by `Local`.
    let error = unsafe { SetEntriesInAclW(entries.len() as u32, entries.as_ptr(), dacl, &mut new_acl) };
    if error != ERROR_SUCCESS {
        return Err(win32("SetEntriesInAclW (window station)", error));
    }
    let _new_acl = Local(new_acl.cast());
    // SAFETY: a station handle with WRITE_DAC and the list made above.
    let error = unsafe { SetSecurityInfo(station, SE_WINDOW_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), new_acl, null()) };
    if error != ERROR_SUCCESS {
        return Err(win32("SetSecurityInfo (window station)", error));
    }
    Ok(())
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: handles made by `new`, closed once; this process's own
        // station (a null `station`) is never closed.
        unsafe {
            CloseDesktop(self.desktop);
            if !self.station.is_null() {
                CloseWindowStation(self.station);
            }
        }
        // The entries this desktop relied on, taken off once no desktop of
        // this process does. Best effort: one that cannot be taken off stays
        // (as narrow as it was), never more.
        if let Some((station, sids)) = self.granted.take() {
            let mut grants = SWITCH.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut last: Vec<Sid> = Vec::new();
            for sid in sids {
                if let Some(at) = grants.iter().position(|(st, s, _)| *st == station && *s == sid) {
                    grants[at].2 -= 1;
                    if grants[at].2 == 0 {
                        last.push(grants.remove(at).1);
                    }
                }
            }
            // Still under the lock: no other desktop may count on an entry
            // while it is taken off.
            if !last.is_empty() {
                let refs: Vec<&Sid> = last.iter().collect();
                let _ = station_entries(&station, &refs, REVOKE_ACCESS);
            }
            drop(grants);
        }
    }
}

/// A self-relative security descriptor made from SDDL, freed once.
struct Descriptor(Local);

impl Descriptor {
    fn from_sddl(sddl: &str) -> io::Result<Descriptor> {
        let wsddl = wide_str(sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: a NUL-ended string; the descriptor is LocalAlloc'd and
        // freed by `Local`.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(wsddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()) } == 0 {
            return Err(last_error("ConvertStringSecurityDescriptorToSecurityDescriptorW"));
        }
        Ok(Descriptor(Local(descriptor)))
    }

    /// Not inherited; valid while `self` is.
    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: self.0 .0, bInheritHandle: 0 }
    }
}

/// Eight bytes from the system's preferred random number generator.
fn random_u64() -> io::Result<u64> {
    let mut bytes = [0u8; 8];
    random_bytes(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

fn random_bytes(bytes: &mut [u8]) -> io::Result<()> {
    // SAFETY: the buffer is as long as said; no algorithm handle with
    // BCRYPT_USE_SYSTEM_PREFERRED_RNG.
    let status = unsafe { BCryptGenRandom(null_mut(), bytes.as_mut_ptr(), bytes.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status < 0 {
        return Err(io::Error::other(format!("BCryptGenRandom failed (NTSTATUS {:#010x})", status as u32)));
    }
    Ok(())
}

// --------------------------------------------------------------------- jobs

/// What a confined child's [`Job`] caps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobLimits {
    /// At most this many processes at once; `None`: no cap.
    pub active_processes: Option<u32>,
    /// At most this many bytes committed by all of them; `None`: no cap.
    pub job_memory: Option<usize>,
}

impl Default for JobLimits {
    /// 64 processes, 4 GiB: room for an npm CLI, not for a fork bomb.
    fn default() -> JobLimits {
        JobLimits { active_processes: Some(64), job_memory: Some(4 << 30) }
    }
}

/// A Job holding a confined child and all it starts: killed whole when its
/// last handle closes (`KILL_ON_JOB_CLOSE`), none let out (never
/// `BREAKAWAY_OK` nor `SILENT_BREAKAWAY_OK`), a crash ending the process
/// rather than waiting on a dialog, and every UI restriction: no USER
/// handle from outside it, no clipboard, no global atoms, no desktop
/// switch or creation, no system parameters, display settings or exit.
pub struct Job(OwnedHandle);

impl Job {
    pub fn new(limits: &JobLimits) -> io::Result<Job> {
        // SAFETY: no attributes, no name.
        let handle = unsafe { CreateJobObjectW(null(), null()) };
        if handle.is_null() {
            return Err(last_error("CreateJobObjectW"));
        }
        let job = Job(owned(handle));
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        if let Some(count) = limits.active_processes {
            info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            info.BasicLimitInformation.ActiveProcessLimit = count;
        }
        if let Some(bytes) = limits.job_memory {
            info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_JOB_MEMORY;
            info.JobMemoryLimit = bytes;
        }
        // SAFETY: the structure is the class's own, alive for the call.
        if unsafe { SetInformationJobObject(job.raw(), JobObjectExtendedLimitInformation, (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), std::mem::size_of_val(&info) as u32) } == 0 {
            return Err(last_error("SetInformationJobObject (limits)"));
        }
        let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: JOB_OBJECT_UILIMIT_HANDLES
                | JOB_OBJECT_UILIMIT_READCLIPBOARD
                | JOB_OBJECT_UILIMIT_WRITECLIPBOARD
                | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
                | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
                | JOB_OBJECT_UILIMIT_GLOBALATOMS
                | JOB_OBJECT_UILIMIT_DESKTOP
                | JOB_OBJECT_UILIMIT_EXITWINDOWS,
        };
        // SAFETY: as above.
        if unsafe { SetInformationJobObject(job.raw(), JobObjectBasicUIRestrictions, (&ui as *const JOBOBJECT_BASIC_UI_RESTRICTIONS).cast(), std::mem::size_of_val(&ui) as u32) } == 0 {
            return Err(last_error("SetInformationJobObject (UI restrictions)"));
        }
        Ok(job)
    }

    /// The Job's handle, valid while `self` is.
    pub fn raw(&self) -> HANDLE {
        self.0.as_raw_handle() as HANDLE
    }

    /// The Job's limit flags as Windows reads them back
    /// (`QueryInformationJobObject`, `JobObjectExtendedLimitInformation`):
    /// what [`check_job_limit_flags`] holds a confined child's Job to.
    pub fn limit_flags(&self) -> io::Result<u32> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let mut len = 0u32;
        // SAFETY: the structure is the class's own, as long as said, alive
        // for the call; a Job handle this value owns.
        if unsafe { QueryInformationJobObject(self.raw(), JobObjectExtendedLimitInformation, (&mut info as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), std::mem::size_of_val(&info) as u32, &mut len) } == 0 {
            return Err(last_error("QueryInformationJobObject (limits)"));
        }
        Ok(info.BasicLimitInformation.LimitFlags)
    }

    /// Whether `process` (a handle with `PROCESS_QUERY_LIMITED_INFORMATION`)
    /// is in this Job.
    pub fn holds(&self, process: BorrowedHandle<'_>) -> io::Result<bool> {
        let mut inside = 0;
        // SAFETY: both handles are valid for the call.
        if unsafe { IsProcessInJob(process.as_raw_handle() as HANDLE, self.raw(), &mut inside) } == 0 {
            return Err(last_error("IsProcessInJob"));
        }
        Ok(inside != 0)
    }

    /// Whether the process `pid` is in this Job (false when it cannot be
    /// opened at all: gone, or not this user's).
    pub fn holds_pid(&self, pid: u32) -> io::Result<bool> {
        // SAFETY: a handle opened here, owned below.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Ok(false);
        }
        let process = owned(process);
        self.holds(process.as_handle())
    }

    /// The ids of the processes in the Job now (at most 1024).
    pub fn pids(&self) -> io::Result<Vec<u32>> {
        use windows_sys::Win32::System::JobObjects::JOBOBJECT_BASIC_PROCESS_ID_LIST;
        let ids_at = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList) / std::mem::size_of::<usize>();
        let mut buf = vec![0usize; ids_at + 1024];
        // SAFETY: the buffer is as long as said and aligned for the
        // structure (its ids are usizes, after two u32 counts).
        if unsafe { QueryInformationJobObject(self.raw(), JobObjectBasicProcessIdList, buf.as_mut_ptr().cast(), (buf.len() * std::mem::size_of::<usize>()) as u32, null_mut()) } == 0 {
            return Err(last_error("QueryInformationJobObject"));
        }
        // SAFETY: the call filled the structure at the buffer's start.
        let listed = unsafe { (*(buf.as_ptr() as *const JOBOBJECT_BASIC_PROCESS_ID_LIST)).NumberOfProcessIdsInList } as usize;
        Ok(buf[ids_at..ids_at + listed.min(buf.len() - ids_at)].iter().map(|pid| *pid as u32).collect())
    }

    /// Waits up to `timeout` until no process is left in the Job: whether
    /// none is. A terminated process stays in it until it has truly ended.
    pub fn wait_empty(&self, timeout: Duration) -> io::Result<bool> {
        let until = std::time::Instant::now() + timeout;
        loop {
            if self.pids()?.is_empty() {
                return Ok(true);
            }
            if std::time::Instant::now() >= until {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Ends every process in the Job with `code`.
    pub fn terminate(&self, code: u32) -> io::Result<()> {
        // SAFETY: a Job handle this value owns.
        if unsafe { TerminateJobObject(self.raw(), code) } == 0 {
            return Err(last_error("TerminateJobObject"));
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ spawning

/// One of a confined child's standard streams.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stdio {
    /// The `NUL` device.
    Null,
    /// A pipe whose other end the caller gets.
    Piped,
}

/// Which desktop a confined child starts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopMode {
    /// One of its own ([`Desktop`]): what every real run uses.
    Own,
    /// Its parent's: only to show the `0xC0000142` this module fixes.
    Inherited,
}

/// What [`spawn`] starts, and how. Its [`Launch::env`] must name
/// `USERPROFILE` and `LOCALAPPDATA`: Windows derives the container's own
/// folders from them (and gives the child its own `TEMP` and
/// `LOCALAPPDATA` under `…\Packages\<name>\AC`).
#[derive(Clone, Debug)]
pub struct Launch {
    /// The program, an absolute path to an `.exe` the container may read
    /// and run ([`grant`] [`Access::ReadExecute`]); never a batch file.
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Its folder, one the container may read.
    pub cwd: PathBuf,
    /// Its whole environment (nothing of the node's is passed on).
    pub env: Vec<(OsString, OsString)>,
    pub stdin: Stdio,
    pub stdout: Stdio,
    pub stderr: Stdio,
    /// The capability SIDs its token carries (a profile's, [`capability_sid`]);
    /// never a network one (the proxied tier needs none either: its package
    /// SID's loopback exemption is what lets it reach the broker).
    pub capabilities: Vec<Sid>,
    /// Less Privileged AppContainer: not let in where `ALL APPLICATION
    /// PACKAGES` is.
    pub lpac: bool,
    /// Never starts a process of its own (`CHILD_PROCESS_RESTRICTED`); it
    /// then gets no console at all (`DETACHED_PROCESS`, [`console_flag`]):
    /// a console's `conhost.exe` would be a child process too.
    pub no_child_processes: bool,
    pub desktop: DesktopMode,
    /// [`DEFAULT_MITIGATIONS`], or another set for a diagnosis.
    pub mitigations: u64,
    pub limits: JobLimits,
}

impl Launch {
    /// `program` in `cwd`, with no argument, no environment, no stream,
    /// no capability, and the defaults that hold it.
    pub fn new(program: impl Into<PathBuf>, cwd: impl Into<PathBuf>) -> Launch {
        Launch {
            program: program.into(),
            args: Vec::new(),
            cwd: cwd.into(),
            env: Vec::new(),
            stdin: Stdio::Null,
            stdout: Stdio::Null,
            stderr: Stdio::Null,
            capabilities: Vec::new(),
            lpac: false,
            no_child_processes: false,
            desktop: DesktopMode::Own,
            mitigations: DEFAULT_MITIGATIONS,
            limits: JobLimits::default(),
        }
    }
}

/// A child running confined. Dropped, its Job closes and every process in
/// it is killed.
pub struct Confined {
    pub pid: u32,
    process: OwnedHandle,
    pub stdin: Option<File>,
    pub stdout: Option<File>,
    pub stderr: Option<File>,
    job: Arc<Job>,
    /// False only in [`Confined::close_without_terminate`].
    terminate_on_drop: bool,
    // Last: closed after the Job has killed what was on it.
    desktop: Option<Desktop>,
}

impl Drop for Confined {
    /// Kills the child and all it started now, whoever else holds its Job (a
    /// broker's [`Attribution`]): a run that is gone runs nothing.
    fn drop(&mut self) {
        if self.terminate_on_drop {
            let _ = self.job.terminate(1);
        }
    }
}

impl Confined {
    /// Waits up to `timeout` (`None`: for ever) for the child itself to
    /// end: its exit code, or `None` while it runs.
    pub fn wait(&self, timeout: Option<Duration>) -> io::Result<Option<u32>> {
        let millis = timeout.map_or(INFINITE, |t| u32::try_from(t.as_millis()).unwrap_or(INFINITE - 1).min(INFINITE - 1));
        // SAFETY: a process handle this value owns.
        match unsafe { WaitForSingleObject(self.process.as_raw_handle() as HANDLE, millis) } {
            WAIT_OBJECT_0 => {
                let mut code = 0u32;
                // SAFETY: as above.
                if unsafe { GetExitCodeProcess(self.process.as_raw_handle() as HANDLE, &mut code) } == 0 {
                    return Err(last_error("GetExitCodeProcess"));
                }
                Ok(Some(code))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(last_error("WaitForSingleObject")),
        }
    }

    /// Kills the child and everything it started.
    pub fn kill(&self) -> io::Result<()> {
        self.job.terminate(1)
    }

    /// The desktop it was started on (`<station>\\<desktop>`), unless its
    /// parent's.
    pub fn desktop(&self) -> Option<String> {
        self.desktop.as_ref().map(Desktop::path)
    }

    /// Its Job (shared with a broker that checks who connects).
    pub fn job(&self) -> &Arc<Job> {
        &self.job
    }

    pub fn process(&self) -> &OwnedHandle {
        &self.process
    }

    /// Closes every handle of the child's, its Job's last among them,
    /// **without** `TerminateJobObject`: what a crash of this process does.
    /// Only the kernel's `KILL_ON_JOB_CLOSE` is then left to end the tree,
    /// which is what the probe proves (N13). Refused (and the child killed
    /// as a drop kills it) while anyone else holds the Job, whose handle
    /// would then stay open. Module-private: no caller outside the probe
    /// ever lets a child go unkilled by its drop.
    fn close_without_terminate(mut self) -> io::Result<()> {
        if Arc::strong_count(&self.job) != 1 {
            return Err(io::Error::other("another holder keeps the Job open: closing this handle alone ends nothing (killed instead)"));
        }
        self.terminate_on_drop = false;
        // Dropped here: the process handle, the streams, then the Job's
        // last handle (the kernel kills what is in it), then the desktop.
        drop(self);
        Ok(())
    }
}

/// A process attribute list of `count` entries, deleted when dropped. The
/// values the entries point at must outlive it (and the create call).
struct Attributes {
    buffer: Vec<u64>,
}

impl Attributes {
    fn new(count: u32) -> io::Result<Attributes> {
        let mut size = 0usize;
        // SAFETY: a size query; it fails with ERROR_INSUFFICIENT_BUFFER.
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size) };
        let mut buffer = vec![0u64; size.div_ceil(8).max(1)];
        // SAFETY: the buffer is at least `size` bytes, aligned for the list.
        if unsafe { InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), count, 0, &mut size) } == 0 {
            return Err(last_error("InitializeProcThreadAttributeList"));
        }
        Ok(Attributes { buffer })
    }

    fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buffer.as_mut_ptr().cast()
    }

    fn set<T>(&mut self, attribute: u32, value: &T) -> io::Result<()> {
        // SAFETY: an initialized list; the value outlives it (the caller's).
        if unsafe { UpdateProcThreadAttribute(self.list(), 0, attribute as usize, (value as *const T).cast::<c_void>(), std::mem::size_of::<T>(), null_mut(), null()) } == 0 {
            return Err(last_error("UpdateProcThreadAttribute"));
        }
        Ok(())
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: a list initialized by `new`, deleted once.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

/// One standard stream: the child's inheritable end, and the caller's.
fn stream(kind: Stdio, child_reads: bool) -> io::Result<(OwnedHandle, Option<File>)> {
    let inheritable = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: null_mut(), bInheritHandle: 1 };
    match kind {
        Stdio::Null => {
            let nul = wide_str(r"\\.\NUL");
            // SAFETY: a NUL-ended name; the handle is owned below.
            let handle = unsafe { CreateFileW(nul.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, &inheritable, OPEN_EXISTING, 0, null_mut()) };
            if handle == INVALID_HANDLE_VALUE {
                return Err(last_error("CreateFileW (NUL)"));
            }
            Ok((owned(handle), None))
        }
        Stdio::Piped => {
            let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
            // SAFETY: plain out-parameters; the handles are owned below.
            if unsafe { CreatePipe(&mut read, &mut write, null(), 0) } == 0 {
                return Err(last_error("CreatePipe"));
            }
            let (read, write) = (owned(read), owned(write));
            let (child, ours) = if child_reads { (read, write) } else { (write, read) };
            let child = inheritable_copy(child)?;
            Ok((child, Some(File::from(ours))))
        }
    }
}

/// `handle` made inheritable (a pipe is made not, so the caller's end
/// never is, not for a moment).
fn inheritable_copy(handle: OwnedHandle) -> io::Result<OwnedHandle> {
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    // SAFETY: a handle this function owns.
    if unsafe { SetHandleInformation(handle.as_raw_handle() as HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
        return Err(last_error("SetHandleInformation"));
    }
    Ok(handle)
}

/// The environment block: `NAME=value` pairs sorted as Windows keeps them,
/// UTF-16, double-NUL-ended. A name with `=` or a NUL anywhere is refused.
fn environment(env: &[(OsString, OsString)]) -> io::Result<Vec<u16>> {
    let mut vars: Vec<(Vec<u16>, Vec<u16>, String)> = Vec::new();
    for (name, value) in env {
        let (n, v): (Vec<u16>, Vec<u16>) = (name.encode_wide().collect(), value.encode_wide().collect());
        if n.is_empty() || n.contains(&0) || n.contains(&u16::from(b'=')) || v.contains(&0) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{name:?}: not a variable a child can be given")));
        }
        let key = name.to_string_lossy().to_uppercase();
        // A name given twice (case aside) keeps its last value, as setting
        // it twice would.
        match vars.iter_mut().find(|(_, _, k)| *k == key) {
            Some(var) => *var = (n, v, key),
            None => vars.push((n, v, key)),
        }
    }
    vars.sort_by(|a, b| a.2.cmp(&b.2));
    let mut block = Vec::new();
    for (name, value, _) in vars {
        block.extend(name);
        block.push(u16::from(b'='));
        block.extend(value);
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

/// Starts `launch` in `profile`'s container, as the module says: no network
/// capability, its streams the only handles it inherits, in a [`Job`] of its
/// own from its first instruction, on a [`Desktop`] of its own (unless
/// [`DesktopMode::Inherited`]), without a window. An error, and nothing runs.
pub fn spawn(profile: &Profile, launch: &Launch) -> io::Result<Confined> {
    spawn_in(profile, launch, Arc::new(Job::new(&launch.limits)?))
}

/// [`spawn`] in a Job made first, so a broker can know the run by it
/// ([`Attribution::bind`]) before its first instruction. `job` must be
/// empty and hold what is in it ([`check_job_limit_flags`]);
/// [`Launch::limits`] is then what it was made with, not read again.
pub fn spawn_in(profile: &Profile, launch: &Launch, job: Arc<Job>) -> io::Result<Confined> {
    check_job_limit_flags(job.limit_flags()?).map_err(io::Error::other)?;
    if !job.pids()?.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a confined child's Job already holds a process"));
    }
    let program = &launch.program;
    if !program.is_absolute() || !program.is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{}: not a program's absolute path", program.display())));
    }
    let name_ok = program.file_name().is_some_and(crate::terminal::program_name_ok);
    let batch = program.extension().is_some_and(|e| e.eq_ignore_ascii_case("bat") || e.eq_ignore_ascii_case("cmd"));
    if !name_ok || batch {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{}: only a program (never a batch file, nor a name Windows reads another way) runs confined", program.display())));
    }
    let app = wide(program.as_os_str());
    let mut line = crate::terminal::command_line(program.as_os_str(), &launch.args)?;
    let cwd = wide(launch.cwd.as_os_str());
    let env = environment(&launch.env)?;
    let desktop = match launch.desktop {
        DesktopMode::Own => Some(Desktop::new(&[profile.sid()])?),
        DesktopMode::Inherited => None,
    };
    let mut desktop_path = desktop.as_ref().map(|d| d.path.clone());

    // From the first inheritable handle to the last one closed: no other
    // spawn of this process (std's, the harness's, a terminal's) may
    // inherit one of the child's streams meanwhile (the process-wide
    // Windows spawn lock). Taken after the desktop (which takes `SWITCH`),
    // so the two never wait on each other; declared after it, so a failed
    // spawn gives the lock back before the desktop drops.
    let spawning = crate::process::spawn_lock();
    let (child_in, stdin) = stream(launch.stdin, true)?;
    let (child_out, stdout) = stream(launch.stdout, false)?;
    let (child_err, stderr) = stream(launch.stderr, false)?;
    let inherited = [child_in.as_raw_handle() as HANDLE, child_out.as_raw_handle() as HANDLE, child_err.as_raw_handle() as HANDLE];
    let jobs = [job.raw()];
    let mut capabilities: Vec<SID_AND_ATTRIBUTES> = launch.capabilities.iter().map(|sid| SID_AND_ATTRIBUTES { Sid: sid.as_psid(), Attributes: SE_GROUP_ENABLED }).collect();
    let security = SECURITY_CAPABILITIES {
        AppContainerSid: profile.sid().as_psid(),
        Capabilities: if capabilities.is_empty() { null_mut() } else { capabilities.as_mut_ptr() },
        CapabilityCount: capabilities.len() as u32,
        Reserved: 0,
    };
    let mitigations: u64 = launch.mitigations;
    let lpac: u32 = ALL_APPLICATION_PACKAGES_OPT_OUT;
    let child_policy: u32 = CHILD_PROCESS_RESTRICTED;

    let count = 4 + u32::from(launch.lpac) + u32::from(launch.no_child_processes);
    let mut attributes = Attributes::new(count)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &security)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &inherited)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &mitigations)?;
    if launch.lpac {
        attributes.set(PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, &lpac)?;
    }
    if launch.no_child_processes {
        attributes.set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &child_policy)?;
    }

    let mut info = STARTUPINFOEXW::default();
    info.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.StartupInfo.hStdInput = inherited[0];
    info.StartupInfo.hStdOutput = inherited[1];
    info.StartupInfo.hStdError = inherited[2];
    info.StartupInfo.lpDesktop = desktop_path.as_mut().map_or(null_mut(), |path| path.as_mut_ptr() as PWSTR);
    info.lpAttributeList = attributes.list();
    let mut process = PROCESS_INFORMATION::default();
    // No window either way; with no child process allowed, no console at
    // all: `CREATE_NO_WINDOW` starts a `conhost.exe` for the child, which
    // `CHILD_PROCESS_RESTRICTED` refuses (`0xC0000142` in its loader).
    let console = console_flag(launch.no_child_processes);
    // SAFETY: every pointer (program, line, environment, folder, the
    // attribute list and every value it points at, the desktop's name) is
    // alive for the call; only the three handles listed are inherited.
    let ok = unsafe {
        CreateProcessW(
            app.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | console | CREATE_SUSPENDED,
            env.as_ptr().cast(),
            cwd.as_ptr(),
            (&info as *const STARTUPINFOEXW).cast::<STARTUPINFOW>(),
            &mut process,
        )
    };
    let error = last_error(&format!("CreateProcessW ({})", program.display()));
    drop(attributes);
    drop((child_in, child_out, child_err));
    // The child's ends are closed here: nothing inheritable of it is left.
    drop(spawning);
    if ok == 0 {
        // ERROR_ENVVAR_NOT_FOUND: Windows sets a container's own folders
        // from the variables it is given, and is not given them.
        if error.raw_os_error() == Some(203) || error.to_string().contains("Windows error 203") {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{error}: a confined child's environment must name USERPROFILE and LOCALAPPDATA")));
        }
        return Err(error);
    }
    let process_handle = owned(process.hProcess);
    let thread = owned(process.hThread);
    let confined = Confined { pid: process.dwProcessId, process: process_handle, stdin, stdout, stderr, job, terminate_on_drop: true, desktop };
    // SAFETY: the child's first thread, owned here, suspended once. Should
    // it fail, `confined` drops and its Job kills the child.
    if unsafe { ResumeThread(thread.as_raw_handle() as HANDLE) } == u32::MAX {
        return Err(last_error("ResumeThread"));
    }
    Ok(confined)
}

// ------------------------------------------------------- who a process is

/// The package SID of the process `pid`'s token: `None` when it is not in
/// an AppContainer.
pub fn process_package(pid: u32) -> io::Result<Option<Sid>> {
    // SAFETY: handles opened here, closed on every path; the buffer is
    // sized by the first call and aligned for the structure.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err(last_error("OpenProcess"));
        }
        let process = owned(process);
        let mut token: HANDLE = null_mut();
        if OpenProcessToken(process.as_raw_handle() as HANDLE, TOKEN_QUERY, &mut token) == 0 {
            return Err(last_error("OpenProcessToken"));
        }
        let token = owned(token);
        let mut len = 0u32;
        GetTokenInformation(token.as_raw_handle() as HANDLE, TokenAppContainerSid, null_mut(), 0, &mut len);
        if len == 0 {
            return Err(last_error("GetTokenInformation (size)"));
        }
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        if GetTokenInformation(token.as_raw_handle() as HANDLE, TokenAppContainerSid, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut len) == 0 {
            return Err(last_error("GetTokenInformation"));
        }
        let sid = (*(buf.as_ptr() as *const TOKEN_APPCONTAINER_INFORMATION)).TokenAppContainer;
        if sid.is_null() {
            return Ok(None);
        }
        Sid::copy(sid).map(Some)
    }
}

/// The process that owns the open IPv4 TCP connection from `client` to
/// `server` (`GetExtendedTcpTable`, `TCP_TABLE_OWNER_PID_ALL`): its id, or
/// `None` when there is no such connection. One that is closing is none:
/// Windows may name no process for it, or the last that had its address.
/// Reads every connection of the machine: once for each, off a runtime's
/// threads.
pub fn tcp_owner(client: SocketAddrV4, server: SocketAddrV4) -> io::Result<Option<u32>> {
    let mut size = 0u32;
    let mut buf: Vec<u32> = Vec::new();
    for _ in 0..4 {
        // SAFETY: the buffer is `size` bytes (none on the first call, a
        // size query), aligned for the table (u32 fields).
        let error = unsafe { GetExtendedTcpTable(if buf.is_empty() { null_mut() } else { buf.as_mut_ptr().cast() }, &mut size, 0, u32::from(AF_INET), TCP_TABLE_OWNER_PID_ALL, 0) };
        match error {
            ERROR_SUCCESS if !buf.is_empty() => {
                let count = buf[0] as usize;
                let rows = &buf[1..];
                let width = std::mem::size_of::<MIB_TCPROW_OWNER_PID>() / 4;
                for i in 0..count.min(rows.len() / width) {
                    let row = &rows[i * width..(i + 1) * width];
                    let row = MIB_TCPROW_OWNER_PID { dwState: row[0], dwLocalAddr: row[1], dwLocalPort: row[2], dwRemoteAddr: row[3], dwRemotePort: row[4], dwOwningPid: row[5] };
                    let local = SocketAddrV4::new(Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()), u16::from_be(row.dwLocalPort as u16));
                    let remote = SocketAddrV4::new(Ipv4Addr::from(row.dwRemoteAddr.to_ne_bytes()), u16::from_be(row.dwRemotePort as u16));
                    if row.dwState == MIB_TCP_STATE_ESTAB as u32 && local == client && remote == server {
                        return Ok(Some(row.dwOwningPid));
                    }
                }
                return Ok(None);
            }
            ERROR_SUCCESS | ERROR_INSUFFICIENT_BUFFER => {
                buf = vec![0u32; (size as usize).div_ceil(4) + 64];
                size = (buf.len() * 4) as u32;
            }
            code => return Err(win32("GetExtendedTcpTable", code)),
        }
    }
    Err(io::Error::other("GetExtendedTcpTable: the table kept growing"))
}

// ------------------------------------------------------ the proxied tier (W1)

/// Why a connection to a run's broker was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It came from somewhere other than this machine's IPv4 loopback.
    NotLoopback,
    /// Its `Proxy-Authorization` is missing or not this run's.
    Token,
    /// No process owns it (it closed meanwhile).
    NoOwner,
    /// Its process is not in this run's Job.
    NotInJob(u32),
    /// Windows could not say who it is: refused, never guessed.
    Unknown(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NotLoopback => f.write_str("not a loopback connection"),
            Refusal::Token => f.write_str("no or another run's proxy credential"),
            Refusal::NoOwner => f.write_str("no process owns the connection"),
            Refusal::NotInJob(pid) => write!(f, "process {pid} is not in the run's Job"),
            Refusal::Unknown(why) => write!(f, "who connected cannot be told: {why}"),
        }
    }
}

/// Who may use one run's broker: whoever sends its per-run token in
/// `Proxy-Authorization` **from** a process in its Job. Either alone is
/// refused: a token leaked to another process, or another process of the
/// same user on the loopback, gets nothing.
pub struct Attribution {
    token: RunToken,
    job: Arc<Job>,
}

/// One run's proxy credential: 256 random bits, made before the run starts
/// (its environment carries them) and bound to its Job by
/// [`Attribution::bind`]. Says nothing of itself when printed.
#[derive(Clone)]
pub struct RunToken(String);

impl std::fmt::Debug for RunToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RunToken(..)")
    }
}

impl RunToken {
    pub fn new() -> io::Result<RunToken> {
        let mut bytes = [0u8; 32];
        random_bytes(&mut bytes)?;
        Ok(RunToken(bytes.iter().map(|b| format!("{b:02x}")).collect()))
    }

    /// The proxy URL the run's program is given (`HTTP(S)_PROXY`): its
    /// credential in it, as every client sends it back.
    pub fn proxy_url(&self, port: u16) -> String {
        let (user, password) = self.proxy_credentials();
        format!("http://{user}:{password}@127.0.0.1:{port}")
    }

    /// The same credential as a user and a password, for a program told its
    /// proxy in parts (`TELEGRAM_PROXY_USERNAME`, `TELEGRAM_PROXY_PASSWORD`).
    pub fn proxy_credentials(&self) -> (&'static str, &str) {
        ("run", &self.0)
    }
}

impl Attribution {
    /// A new run's: a fresh 256-bit token, the run's Job.
    pub fn new(job: Arc<Job>) -> io::Result<Attribution> {
        Ok(Attribution::bind(RunToken::new()?, job))
    }

    /// A run's whose token was made first: that token, from that Job.
    pub fn bind(token: RunToken, job: Arc<Job>) -> Attribution {
        Attribution { token, job }
    }

    /// [`RunToken::proxy_url`].
    pub fn proxy_url(&self, port: u16) -> String {
        self.token.proxy_url(port)
    }

    /// Whether the process `pid` is in this run's Job: with
    /// [`connection_owner`], which run a connection is, before a byte of it
    /// is read. Not enough to pass ([`Attribution::admits`]).
    pub fn holds(&self, pid: u32) -> Result<(), Refusal> {
        match self.job.holds_pid(pid) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Refusal::NotInJob(pid)),
            Err(err) => Err(Refusal::Unknown(err.to_string())),
        }
    }

    /// Whether a request carrying `header` may pass on a connection the
    /// process `pid` owns: this run's token, from a process still in its
    /// Job.
    pub fn admits(&self, pid: u32, header: Option<&str>) -> Result<(), Refusal> {
        if !self.token_matches(header) {
            return Err(Refusal::Token);
        }
        self.holds(pid)
    }

    /// Whether `header` (a `Proxy-Authorization` value) is this run's:
    /// `Basic base64(run:<token>)`, compared in constant time.
    pub fn token_matches(&self, header: Option<&str>) -> bool {
        let expected = format!("Basic {}", base64(format!("run:{}", self.token.0).as_bytes()));
        let Some(header) = header else { return false };
        let header = header.trim();
        let (a, b) = (expected.as_bytes(), header.as_bytes());
        let mut diff = a.len() ^ b.len();
        for (i, byte) in a.iter().enumerate() {
            diff |= usize::from(byte ^ b.get(i).copied().unwrap_or(0));
        }
        diff == 0
    }

    /// Checks one connection `client` → `broker` (both as the broker's
    /// socket sees them) carrying `header`: the process that owns it, when
    /// it may pass.
    pub fn check(&self, client: SocketAddr, broker: SocketAddr, header: Option<&str>) -> Result<u32, Refusal> {
        on_loopback(client, broker)?;
        if !self.token_matches(header) {
            return Err(Refusal::Token);
        }
        let pid = connection_owner(client, broker)?;
        self.holds(pid).map(|()| pid)
    }
}

/// `client` and `broker` where both are on this machine's IPv4 loopback.
fn on_loopback(client: SocketAddr, broker: SocketAddr) -> Result<(SocketAddrV4, SocketAddrV4), Refusal> {
    match (client, broker) {
        (SocketAddr::V4(client), SocketAddr::V4(broker)) if client.ip().is_loopback() && broker.ip().is_loopback() => Ok((client, broker)),
        _ => Err(Refusal::NotLoopback),
    }
}

/// The process that owns the connection `client` → `broker` (both as the
/// broker's socket sees them). Blocks, as [`tcp_owner`] does: asked once
/// for a connection, however many runs it may be.
pub fn connection_owner(client: SocketAddr, broker: SocketAddr) -> Result<u32, Refusal> {
    let (client, broker) = on_loopback(client, broker)?;
    tcp_owner(client, broker).map_err(|err| Refusal::Unknown(err.to_string()))?.ok_or(Refusal::NoOwner)
}

/// Standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Whether `sid` has a loopback exemption ([`loopback_exemptions`]).
pub fn loopback_exempt(sid: &Sid) -> io::Result<bool> {
    Ok(loopback_exemptions()?.contains(sid))
}

/// Every package SID with a loopback exemption, whoever's
/// (`NetworkIsolationGetAppContainerConfig`).
pub fn loopback_exemptions() -> io::Result<Vec<Sid>> {
    use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapFree};
    let mut count = 0u32;
    let mut sids: *mut SID_AND_ATTRIBUTES = null_mut();
    // SAFETY: plain out-parameters. The array and each SID in it are the
    // call's, from the process heap: freed here with HeapFree, each SID
    // and then the array, as its documentation says.
    unsafe {
        let error = NetworkIsolationGetAppContainerConfig(&mut count, &mut sids);
        if error != ERROR_SUCCESS {
            return Err(win32("NetworkIsolationGetAppContainerConfig", error));
        }
        if sids.is_null() {
            return Ok(Vec::new());
        }
        let mut found = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            let entry = &*sids.add(i);
            if !entry.Sid.is_null() {
                found.push(Sid::copy(entry.Sid));
                HeapFree(GetProcessHeap(), 0, entry.Sid);
            }
        }
        HeapFree(GetProcessHeap(), 0, sids.cast());
        // One that cannot be copied is an error, never left out: the list
        // is written back whole (`pool`).
        found.into_iter().collect()
    }
}

/// The offline tier (W0: a run that names no host, no network at all,
/// loopback included; no administrator setup). Never
/// [`PlatformCapability::Available`] in this build: it opens only once the
/// N1–N16 matrix has passed live on this Windows build and a later wave
/// records it.
pub fn offline_capability() -> PlatformCapability {
    PlatformCapability::BlockedBySecurityPolicy {
        reason: "AppContainer confinement waits for its live bypass tests (N1-N16) to pass on this Windows build".into(),
        remediation: None,
    }
}

/// Whether a proxied run may use the package SID `network` on the strength
/// of its loopback exemption alone: never. An exemption by itself opens
/// every loopback port, so only a pool whose filters are checked too
/// ([`pool::capability`]) holds one; this says which half is missing for a
/// SID of no pool.
pub fn proxied_capability(network: &Sid) -> PlatformCapability {
    match loopback_exempt(network) {
        Ok(false) => PlatformCapability::RequiresAdministratorSetup {
            reason: Some("integration calls with network access need a one-time administrator setup on Windows (a loopback exemption and firewall filters for Pill's integrations)".into()),
            remediation: None,
        },
        Ok(true) => PlatformCapability::blocked("a loopback exemption for Pill's integrations is there, but the firewall filters that must hold it to the broker's port are not verified: no call is run"),
        Err(err) => PlatformCapability::blocked(format!("whether Pill's integrations have a loopback exemption cannot be read ({err}): no call is run")),
    }
}

/// Whether an address is one W1's broker could ever be reached on.
pub fn broker_address(addr: IpAddr) -> bool {
    addr == IpAddr::V4(Ipv4Addr::LOCALHOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run's credential in parts is the one in its proxy's address, and
    /// what a client makes of either passes: only that run's.
    #[test]
    fn a_runs_proxy_credentials_are_the_ones_its_broker_takes() {
        let token = RunToken::new().unwrap();
        let (user, password) = token.proxy_credentials();
        assert_eq!((user, password.len()), ("run", 64));
        assert_eq!(token.proxy_url(4190), format!("http://{user}:{password}@127.0.0.1:4190"));
        let header = format!("Basic {}", base64(format!("{user}:{password}").as_bytes()));
        let attribution = Attribution::bind(token.clone(), Arc::new(Job::new(&JobLimits::default()).unwrap()));
        assert!(attribution.token_matches(Some(&header)));
        assert!(!Attribution::bind(RunToken::new().unwrap(), Arc::new(Job::new(&JobLimits::default()).unwrap())).token_matches(Some(&header)), "another run's");
        assert!(!format!("{token:?}").contains(password), "never printed");
    }

    /// Step 5 `r1`: what a run shut this user out of is deleted, and what
    /// lies outside its folder, a junction or a second name away, is as it
    /// was: its contents, its access list, its attributes.
    #[test]
    fn a_folder_this_user_is_shut_out_of_is_deleted_and_nothing_outside_it() {
        use std::process::Command;
        let root = std::env::temp_dir().join(format!("pill-shut-{}-{:016x}", std::process::id(), random_u64().unwrap()));
        let (container, outside) = (root.join("container"), root.join("outside"));
        let shut = container.join("AC").join("shut");
        std::fs::create_dir_all(shut.join("in")).unwrap();
        std::fs::create_dir_all(outside.join("inner")).unwrap();
        let (canary, twice) = (outside.join("inner").join("canary.txt"), outside.join("twice.txt"));
        std::fs::write(&canary, "kept").unwrap();
        std::fs::write(&twice, "kept too").unwrap();
        let read_only = |path: &Path| {
            let mut to = std::fs::metadata(path).unwrap().permissions();
            to.set_readonly(true);
            std::fs::set_permissions(path, to).unwrap();
        };
        read_only(&twice);
        // A junction and a second name inside what is about to be shut; a
        // name Windows' own calls would trim; read-only files, one shut too.
        for link in [shut.join("junction"), shut.join("in").join("junction"), container.join("AC").join("junction")] {
            let made = Command::new("cmd.exe").args(["/d", "/c", "mklink", "/J"]).arg(&link).arg(&outside).output().unwrap();
            assert!(made.status.success(), "{made:?}");
        }
        std::fs::hard_link(&twice, shut.join("in").join("second-name.txt")).unwrap();
        std::fs::write(format!(r"\\?\{}\trimmed.", shut.join("in").display()), "x").unwrap();
        for name in ["plain.txt", "read-only.txt"] {
            std::fs::write(shut.join("in").join(name), "x").unwrap();
        }
        read_only(&shut.join("in").join("read-only.txt"));
        std::fs::create_dir(shut.join("empty")).unwrap();
        let listed = |path: &Path| String::from_utf8_lossy(&Command::new("icacls.exe").arg(path).output().unwrap().stdout).into_owned();
        let before = [&outside, &canary, &twice].map(|path| listed(path));
        // From the inside out: an empty list lets no one in, everyone denied
        // keeps out whoever another entry lets in, and a list that names
        // OWNER RIGHTS keeps out even its owner (but the folder is empty).
        for name in ["plain.txt", "read-only.txt"] {
            shut::give_list(&shut.join("in").join(name), "D:P");
        }
        shut::give_list(&shut.join("empty"), "D:P(D;;FA;;;S-1-3-4)");
        shut::give_list(&shut.join("in"), "D:P(D;;FA;;;WD)(A;;FA;;;WD)");
        shut::give_list(&shut, "D:P");
        assert_eq!(std::fs::read_dir(&shut).unwrap_err().kind(), io::ErrorKind::PermissionDenied, "shut out");
        assert_eq!(std::fs::remove_dir_all(&container).unwrap_err().kind(), io::ErrorKind::PermissionDenied, "a plain walk stops there");

        let sid = Profile::derive("Pill.Probe.shut").unwrap().sid;
        let mut aside = None;
        remove_tree(&container, &sid, &mut Patience::new(), &mut aside).unwrap();
        assert!(std::fs::symlink_metadata(&container).is_err());
        assert_eq!(aside, None, "all of it could be deleted");
        assert_eq!(std::fs::read_to_string(&canary).unwrap(), "kept");
        assert_eq!(std::fs::read_to_string(&twice).unwrap(), "kept too");
        assert!(std::fs::metadata(&twice).unwrap().permissions().readonly(), "its attributes too");
        assert_eq!([&outside, &canary, &twice].map(|path| listed(path)), before, "and every access list");
        remove_tree(&container, &sid, &mut Patience::new(), &mut aside).expect("not there is no error");
        remove_shut(&outside, &root.join("away"), &mut aside).expect("the read-only file goes with its folder");
        remove_shut(&outside, &root.join("away"), &mut aside).expect("nor here");
        assert!(aside.is_none() && !root.join("away").exists(), "nothing there, nothing made");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// What an installer shut its folder's access out of is opened with the
    /// folder again, however deep; the folder's own list, and what a junction
    /// in it leads to, stay as they were.
    #[test]
    fn what_is_in_a_folder_takes_its_access_and_a_junction_is_not_followed() {
        use std::process::Command;
        let root = std::env::temp_dir().join(format!("pill-inherit-{}-{:016x}", std::process::id(), random_u64().unwrap()));
        let (dir, outside) = (root.join("dir"), root.join("outside"));
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let owner = sid_text(User::current().unwrap().sid());
        let (own, own_dir) = (format!("D:P(A;;FA;;;{owner})"), format!("D:P(A;OICI;FA;;;{owner})"));
        shut::give_list(&dir, &own_dir);
        let (open, locked, canary) = (dir.join("open.txt"), sub.join("locked.txt"), outside.join("canary.txt"));
        // Past the 260 characters an ordinary path may have.
        let deep = (0..6).fold(std::fs::canonicalize(&sub).unwrap(), |path, _| path.join("d".repeat(50)));
        std::fs::create_dir_all(&deep).unwrap();
        let deep = deep.join("locked.txt");
        for file in [&open, &locked, &canary, &deep] {
            std::fs::write(file, "x").unwrap();
        }
        let made = Command::new("cmd.exe").args(["/d", "/c", "mklink", "/J"]).arg(dir.join("junction")).arg(&outside).output().unwrap();
        assert!(made.status.success(), "{made:?}");
        for file in [&locked, &canary, &deep] {
            shut::give_list(file, &own);
        }
        shut::give_list(&sub, &own_dir);
        let listed = |path: &Path| String::from_utf8_lossy(&Command::new("icacls.exe").arg(path).output().unwrap().stdout).into_owned();
        let before = [&dir, &outside, &canary].map(|path| listed(path));

        assert_eq!(inherit_within(&dir).unwrap(), 3, "the folder and its two files");
        assert_eq!([&dir, &outside, &canary].map(|path| listed(path)), before);
        assert_eq!(inherit_within(&dir).unwrap(), 0, "once");

        // What is granted on the folder now reaches each, and goes again.
        let sid = Profile::derive("Pill.Probe.inherit").unwrap().sid;
        let named = sid.to_string();
        let sddl = |path: &Path| {
            let script = "(Get-Acl -LiteralPath $env:PILL_ACL_OF).Sddl";
            let out = Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", script]).env("PILL_ACL_OF", path).output().unwrap();
            assert!(out.status.success(), "{out:?}");
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        grant(&dir, &sid, Access::ReadExecute).unwrap();
        for path in [&open, &sub, &locked, &deep] {
            assert!(sddl(path).contains(&named), "{}", path.display());
        }
        assert!(!sddl(&canary).contains(&named));
        revoke(&dir, &sid).unwrap();
        assert!(!sddl(&locked).contains(&named));
        assert_eq!(std::fs::read_to_string(&deep).unwrap(), "x", "and it is still its owner's");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Folders no one but an administrator may delete, as a run makes them:
    /// not empty, their owner's rights taken. Each held open from before with
    /// the right to undo that, so a test cleans up after itself: when dropped
    /// too, as where the test fails before it does.
    struct Theirs(Vec<OwnedHandle>);

    impl Drop for Theirs {
        fn drop(&mut self) {
            for held in &self.0 {
                let undone = shut::try_list_by(held, "D:P(A;OICI;FA;;;WD)");
                assert!(undone.is_ok() || std::thread::panicking(), "{undone:?}");
            }
        }
    }

    impl Theirs {
        fn make(within: &Path, names: std::ops::Range<usize>) -> Theirs {
            let mut theirs = Theirs(Vec::new());
            for n in names {
                let path = within.join(format!("theirs-{n}"));
                std::fs::create_dir_all(path.join("in")).unwrap();
                theirs.shut(&path, "D:P(D;;FA;;;S-1-3-4)");
                assert_eq!(std::fs::remove_dir_all(&path).unwrap_err().kind(), io::ErrorKind::PermissionDenied, "shut, else this proves nothing");
            }
            theirs
        }

        /// Gives the folder `path` the list `sddl`, by a handle opened before:
        /// once a list lets no one in, not even its owner opens it by its path
        /// to write another (`CreateFileW` asks for `SYNCHRONIZE` too).
        fn shut(&mut self, path: &Path, sddl: &str) {
            use std::os::windows::fs::OpenOptionsExt;
            let held = std::fs::OpenOptions::new().access_mode(WRITE_DAC).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path).unwrap();
            self.0.push(held.into());
            shut::give_list_by(&self.0[self.0.len() - 1], sddl);
        }

        fn undo(self) {
            drop(self);
        }
    }

    fn entries(folder: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(folder).map(|entries| entries.map(|entry| entry.unwrap().path()).collect()).unwrap_or_default()
    }

    /// W1 Review 2 R-1: however much a deletion has to move away, and however
    /// often it is tried, it costs one of the places kept for that; past the
    /// last, it is an error. A start deletes what can be by then.
    #[test]
    fn all_one_deletion_moves_away_costs_one_place() {
        let root = std::env::temp_dir().join(format!("pill-shut-{}-{:016x}", std::process::id(), random_u64().unwrap()));
        let (run, away) = (root.join("run"), root.join("away"));
        let many = shut::AWAY_MOST + 1;
        let first = Theirs::make(&run, 0..many);
        let mut aside = None;
        remove_shut(&run, &away, &mut aside).unwrap();
        let place = aside.clone().expect("said where");
        assert!(!run.exists());
        assert_eq!((entries(&away), entries(&place).len()), (vec![place.clone()], many));
        // Another try of the same one: the same place, with no other left.
        for n in 1..shut::AWAY_MOST {
            std::fs::create_dir(away.join(format!("filler-{n}"))).unwrap();
        }
        let second = Theirs::make(&run, 0..2);
        remove_shut(&run, &away, &mut aside).unwrap();
        assert_eq!((aside.as_ref(), entries(&place).len()), (Some(&place), many + 2));
        // Another deletion: none left for it, and nothing of it is lost.
        let third = Theirs::make(&run, 0..1);
        let mut none = None;
        let err = remove_shut(&run, &away, &mut none).unwrap_err();
        assert!(err.kind() == io::ErrorKind::PermissionDenied && err.to_string().contains("administrator"), "{err}");
        assert!(none.is_none() && run.join("theirs-0").exists() && entries(&away).len() == shut::AWAY_MOST);
        // At a start: what can be deleted is, what cannot stays as it was.
        let retried = retry_shut(&away).unwrap();
        let why = retried.first.clone().expect("said why").1;
        assert!(why.contains("Windows error 5)") && !why.contains("moved"), "{why}");
        assert_eq!(retried, Retried { deleted: shut::AWAY_MOST - 1, kept: 1, untried: 0, first: Some((place.clone(), why)) });
        assert_eq!((entries(&away), entries(&place).len()), (vec![place.clone()], many + 2));
        remove_shut(&run, &away, &mut none).expect("there is room again");
        assert_ne!(none.expect("said where"), place, "a place of its own");
        for theirs in [first, second, third] {
            theirs.undo();
        }
        assert_eq!(retry_shut(&away).unwrap(), Retried { deleted: 2, ..Retried::default() });
        assert_eq!(retry_shut(&away).unwrap(), Retried::default());
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(retry_shut(&away).unwrap(), Retried::default(), "not there is no error");
    }

    /// A program that runs, ended with this: Windows refuses to delete its
    /// file, to an administrator too, and lets it be moved.
    struct Running(std::process::Child);

    impl Running {
        fn start(at: &Path) -> Running {
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::copy(PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe"), at).unwrap();
            // Waits for what is never said.
            let running = Running(std::process::Command::new(at).args(["/d", "/q", "/k"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap());
            assert_eq!(std::fs::remove_file(at).unwrap_err().kind(), io::ErrorKind::PermissionDenied, "refused, else this proves nothing");
            running
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Waits until `gone` says so: what has ended may take a moment to let go.
    fn gone_soon(mut gone: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while !gone() {
            assert!(Instant::now() < until, "let go in time");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// W1 Review 2 R-1: a file that is only in use is refused as if its list
    /// said so. It is tried again, never moved away before the last try.
    #[test]
    fn a_file_in_use_is_tried_again_before_it_is_moved() {
        let root = std::env::temp_dir().join(format!("pill-shut-{}-{:016x}", std::process::id(), random_u64().unwrap()));
        let (run, away) = (root.join("run"), root.join("away"));
        let file = run.join("held.exe");
        let running = Running::start(&file);
        let mut aside = None;
        assert_eq!(remove_shut(&run, &away, &mut aside).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(file.exists() && aside.is_none() && !away.exists(), "left where it is, for another try");
        // The last try of all moves it, and a start deletes it once let go.
        shut::remove(&run, None, &away, true, &mut aside).unwrap();
        assert!(!run.exists() && entries(aside.as_ref().unwrap()).len() == 1);
        let retried = retry_shut(&away).unwrap();
        assert_eq!((retried.deleted, retried.kept, retried.untried), (0, 1, 0));
        let (folder, why) = retried.first.expect("said which and why");
        assert_eq!(Some(&folder), aside.as_ref());
        assert!(why.contains("Windows error"), "{why}");
        drop(running);
        gone_soon(|| retry_shut(&away).unwrap() == Retried { deleted: 1, ..Retried::default() });
        assert!(entries(&away).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// W1 Review 2 Minor-2: the folder things are moved to is this user's
    /// own, where an elevated process made it too (Windows makes that one's the
    /// Administrators': run elevated, this proves it). The user's node, which
    /// is not elevated, refuses any other's.
    #[test]
    fn the_folder_things_are_moved_to_is_this_users_own() {
        let user = User::current().unwrap();
        // SAFETY: the token's own user, valid while `user` is.
        let user = unsafe { Sid::copy(user.sid()) }.unwrap();
        println!("elevated: {}", pool::elevated().unwrap());
        for there in [false, true] {
            let root = std::env::temp_dir().join(format!("pill-shut-{}-{:016x}", std::process::id(), random_u64().unwrap()));
            let (run, away) = (root.join("run"), root.join("away"));
            if there {
                std::fs::create_dir_all(&away).unwrap();
                println!("made by this process, this user's own: {}", shut::is_owned_by(&away, &user));
            }
            // Not a folder shut to its owner: an administrator deletes that.
            let running = Running::start(&run.join("held.exe"));
            let mut aside = None;
            shut::remove(&run, None, &away, true, &mut aside).unwrap();
            for folder in [&away, aside.as_ref().unwrap()] {
                assert!(shut::is_owned_by(folder, &user), "{} (there before: {there})", folder.display());
            }
            drop(running);
            gone_soon(|| std::fs::remove_dir_all(&root).is_ok());
        }
    }

    fn fresh_root() -> PathBuf {
        std::env::temp_dir().join(format!("pill-shut-{}-{:016x}", std::process::id(), random_u64().unwrap()))
    }

    /// Residual `#58458` M1: what an administrator opened up is deleted at a
    /// start by what its list gives this user, who may not write that list (as
    /// where the administrator owns it now); what its list does not give stays.
    #[test]
    fn a_retry_goes_by_the_rights_an_administrator_gave() {
        use std::os::windows::fs::OpenOptionsExt;
        let away = fresh_root();
        let writable = |place: &str| std::fs::OpenOptions::new().access_mode(WRITE_DAC).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(away.join(place).join("theirs"));
        let mut held = Vec::new();
        for (place, list) in [("opened", "D:P(A;;RC;;;S-1-3-4)(A;;0x1301bf;;;WD)"), ("closed", "D:P(A;;RC;;;S-1-3-4)(A;;FR;;;WD)")] {
            std::fs::create_dir_all(away.join(place).join("theirs").join("in")).unwrap();
            std::fs::write(away.join(place).join("theirs").join("f.txt"), "x").unwrap();
            held.push(OwnedHandle::from(writable(place).unwrap()));
            shut::give_list(&away.join(place).join("theirs"), list);
            assert_eq!(writable(place).unwrap_err().kind(), io::ErrorKind::PermissionDenied, "{place}: its list is not this user's to write, else this proves nothing");
        }
        let retried = retry_shut(&away).unwrap();
        assert_eq!((retried.deleted, retried.kept, retried.untried), (1, 1, 0), "{retried:?}");
        assert_eq!(retried.first.unwrap().0, away.join("closed"));
        assert_eq!(entries(&away), vec![away.join("closed")]);
        shut::give_list_by(&held[1], "D:P(A;OICI;FA;;;WD)");
        drop(held);
        assert_eq!(retry_shut(&away).unwrap(), Retried { deleted: 1, ..Retried::default() });
        std::fs::remove_dir(&away).unwrap();
    }

    /// The same where the administrator owns it too, which no test makes
    /// itself: after `windows_appcontainer --checks-only`, an administrator
    /// takes what is in this user's `Pill.LeftBehind` and lets this user in.
    #[test]
    #[ignore = "live: Windows, once an administrator took and opened up what is left behind"]
    fn live_what_an_administrator_took_and_opened_up_is_deleted() {
        let away = left_behind().unwrap();
        let user = User::current().unwrap();
        // SAFETY: the token's own user, valid while `user` is.
        let user = unsafe { Sid::copy(user.sid()) }.unwrap();
        let theirs = entries(&away).iter().flat_map(|place| entries(place)).filter(|path| !shut::is_owned_by(path, &user)).count();
        assert!(theirs > 0, "none is another's: proves nothing");
        let retried = retry_left_behind().unwrap();
        println!("live: {theirs} another's; {retried:?}");
        assert!(retried.deleted > 0 && retried.kept == 0 && retried.untried == 0 && entries(&away).is_empty(), "{retried:?}");
    }

    /// Residual `#58458` M2, `#58441` M-b: with no time left nothing is tried,
    /// and that is not said to be an administrator's to delete.
    #[test]
    fn a_retry_out_of_time_says_so() {
        let away = fresh_root();
        for n in 0..3 {
            std::fs::create_dir_all(away.join(format!("place-{n}")).join("in")).unwrap();
        }
        assert_eq!(shut::retry_until(&away, Instant::now()).unwrap(), Retried { untried: 3, ..Retried::default() });
        assert_eq!(entries(&away).len(), 3);
        assert_eq!(retry_shut(&away).unwrap(), Retried { deleted: 3, ..Retried::default() });
        std::fs::remove_dir(&away).unwrap();
    }

    /// Residual `#59285` M1: a retry deletes in the folder it looked at, not
    /// in what has taken its path since.
    #[test]
    fn a_retry_stays_in_the_folder_it_looked_at() {
        let root = fresh_root();
        let (path, moved) = (root.join("away"), root.join("moved"));
        std::fs::create_dir_all(path.join("place").join("in")).unwrap();
        let held = shut::own_folder(&path).unwrap();
        std::fs::rename(&path, &moved).unwrap();
        std::fs::create_dir_all(path.join("place").join("in")).unwrap();
        assert_eq!(shut::retry_in(&held, &path, Instant::now() + shut::RETRY_MOST).unwrap(), Retried { deleted: 1, ..Retried::default() });
        assert!(entries(&moved).is_empty() && path.join("place").join("in").exists());
        drop(held);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Residual `#59285` M2: more than a start looks at is not said to be all.
    #[test]
    fn a_retry_says_there_is_more_than_it_looked_at() {
        // Names so long that not all of them come at once.
        const MANY: usize = 300;
        let away = fresh_root();
        for n in 0..MANY {
            std::fs::create_dir_all(away.join(format!("{n:0>200}"))).unwrap();
        }
        let retried = retry_shut(&away).unwrap();
        assert!(retried.untried > 0 && retried.kept == 0, "{retried:?}");
        assert_eq!(retried.deleted + entries(&away).len(), MANY);
        gone_soon(|| retry_shut(&away).unwrap() == Retried::default());
        std::fs::remove_dir(&away).unwrap();
    }

    /// Residual `#62119` Minor 1: where what is past the first cannot be
    /// listed, the first are deleted all the same, and that there may be more
    /// is said.
    #[test]
    fn a_retry_goes_on_where_the_rest_cannot_be_listed() {
        let away = fresh_root();
        for n in 0..shut::RETRIED_LEAST {
            std::fs::create_dir_all(away.join(format!("place-{n}"))).unwrap();
        }
        let held = shut::own_folder(&away).unwrap();
        let retried = shut::retry_listed(&held, &away, Instant::now() + Duration::from_secs(60), |_| Err(io::Error::other("not listed"))).unwrap();
        assert_eq!(retried, Retried { deleted: shut::RETRIED_LEAST, untried: 1, ..Retried::default() });
        assert!(entries(&away).is_empty());
        drop(held);
        std::fs::remove_dir(&away).unwrap();
    }

    /// Residual `#62125`: where this user is shut out of the folder things are
    /// moved to, a retry and a deletion both say which, and what mends it.
    #[test]
    fn a_folder_this_user_is_shut_out_of_is_named() {
        let root = fresh_root();
        let (run, away) = (root.join("run"), root.join("away"));
        std::fs::create_dir_all(&away).unwrap();
        let mut theirs = Theirs::make(&run, 0..1);
        theirs.shut(&away, "D:P");
        let mut aside = None;
        let refused = [retry_shut(&away).map(drop), remove_shut(&run, &away, &mut aside)];
        let left = aside.is_none() && run.join("theirs-0").exists();
        // Opened up and deleted before anything is asserted.
        theirs.undo();
        std::fs::remove_dir_all(&root).unwrap();
        for refused in refused {
            let err = refused.unwrap_err();
            let said = err.to_string();
            assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{said}");
            assert!(said.contains(&format!("{} itself", away.display())) && said.contains("the owner of that folder again"), "{said}");
        }
        assert!(left, "nothing of it is moved, nor lost");
    }

    /// Residual `#58441` M-b: only this user's own folder is looked into.
    #[test]
    fn a_retry_looks_into_no_other_users_folder() {
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let err = shut::own_folder(&windows).unwrap_err();
        assert!(err.to_string().contains("another user's") && err.to_string().contains("the owner of that folder again"), "says it is the folder itself: {err}");
        let own = fresh_root();
        std::fs::create_dir(&own).unwrap();
        shut::own_folder(&own).unwrap();
        std::fs::remove_dir(&own).unwrap();
    }

    /// Residual `#58458` M4, `#58441` M-a: a folder opened again by its handle
    /// is that one, whatever has taken its path since.
    #[test]
    fn a_folder_opened_again_is_the_one_held() {
        let user = User::current().unwrap();
        let mine = format!("D:P(A;;FA;;;{})", sid_text(user.sid()));
        let root = fresh_root();
        let (path, moved) = (root.join("away"), root.join("moved"));
        std::fs::create_dir_all(&path).unwrap();
        let held = shut::own_folder(&path).unwrap();
        std::fs::rename(&path, &moved).unwrap();
        std::fs::create_dir(&path).unwrap();
        let listed = |path: &Path| String::from_utf8_lossy(&std::process::Command::new("icacls.exe").arg(path).output().unwrap().stdout).lines().filter(|line| line.contains(":(")).count();
        let before = listed(&path);
        assert!(before > 1, "it inherits more than one entry: else this proves nothing");
        shut::give_list_by(&shut::again(&held, &path, WRITE_DAC).unwrap(), &mine);
        assert_eq!((listed(&moved), listed(&path)), (1, before));
        shut::again(&held, &path, WRITE_OWNER).expect("with the right an owner is given by");
        drop(held);
        // Residual `#59246` M4: an error names it, by the path it is given. A
        // file, which no one may open as a folder, elevated or not.
        let file = root.join("file");
        std::fs::write(&file, "x").unwrap();
        let err = shut::again(&std::fs::File::open(&file).unwrap().into(), &file, FILE_READ_ATTRIBUTES).unwrap_err();
        assert!(err.to_string().starts_with(&format!("{} failed (Windows error ", file.display())), "{err}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Residual `#58441` M-e: with no room to move anything to, a deletion
    /// fails at once, its patience left for what waiting mends.
    #[test]
    fn a_deletion_waits_for_no_room() {
        let root = fresh_root();
        let (run, away) = (root.join("run"), root.join("away"));
        for n in 0..shut::AWAY_MOST {
            std::fs::create_dir_all(away.join(format!("filler-{n}"))).unwrap();
        }
        let theirs = Theirs::make(&run, 0..1);
        let sid = Profile::derive("Pill.Probe.full").unwrap().sid;
        let (mut patience, mut aside) = (Patience::new(), None);
        let err = remove_tree_into(&run, &sid, || Ok(away.clone()), &mut patience, &mut aside).unwrap_err();
        assert!(err.kind() == io::ErrorKind::PermissionDenied && err.to_string().contains("is full"), "{err}");
        assert_eq!(patience.next_wait(), Patience::new().next_wait(), "none of it spent");
        // Nor does a sweep wait for it (residual `#59246` M2, `#59285` M4).
        let swept = in_rounds(vec![()], &mut Patience::new(), |_| panic!("waited"), |()| remove_tree_into(&run, &sid, || Ok(away.clone()), &mut Patience::none(), &mut None));
        assert!(swept[0].1.as_ref().is_err_and(judge::is_full), "{swept:?}");
        assert!(aside.is_none() && run.join("theirs-0").exists());
        // With room it goes, and without waiting either.
        std::fs::remove_dir(away.join("filler-0")).unwrap();
        remove_tree_into(&run, &sid, || Ok(away.clone()), &mut Patience::none(), &mut aside).unwrap();
        assert!(!run.exists() && aside.is_some());
        theirs.undo();
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Residual `#58441` M-d: deletions that end at once take no more places
    /// than there are.
    #[test]
    fn deletions_at_once_do_not_pass_the_most_kept() {
        const AT_ONCE: usize = 8;
        let root = fresh_root();
        let away = root.join("away");
        for n in 1..shut::AWAY_MOST {
            std::fs::create_dir_all(away.join(format!("filler-{n}"))).unwrap();
        }
        let theirs: Vec<Theirs> = (0..AT_ONCE).map(|n| Theirs::make(&root.join(format!("run-{n}")), 0..1)).collect();
        let start = std::sync::Barrier::new(AT_ONCE);
        let moved: usize = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..AT_ONCE)
                .map(|n| {
                    let (start, away, run) = (&start, &away, root.join(format!("run-{n}")));
                    scope.spawn(move || {
                        start.wait();
                        usize::from(remove_shut(&run, away, &mut None).is_ok())
                    })
                })
                .collect();
            runs.into_iter().map(|run| run.join().unwrap()).sum()
        });
        assert_eq!((moved, entries(&away).len()), (1, shut::AWAY_MOST));
        theirs.into_iter().for_each(Theirs::undo);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Review 1 P2-2: a folder with a tag of its own that stands for nothing
    /// elsewhere is gone into, a junction beside what is shut in it is not.
    #[test]
    fn a_tagged_folder_is_emptied_and_a_junction_in_it_is_not_followed() {
        use std::os::windows::fs::OpenOptionsExt;
        use std::process::Command;
        use windows_sys::Win32::System::IO::DeviceIoControl;
        /// `FSCTL_SET_REPARSE_POINT` (winioctl.h).
        const SET_REPARSE_POINT: u32 = 0x0009_00A4;
        let root = std::env::temp_dir().join(format!("pill-tagged-{}-{:016x}", std::process::id(), random_u64().unwrap()));
        let (container, outside) = (root.join("container"), root.join("outside"));
        let tagged = container.join("AC").join("tagged");
        std::fs::create_dir_all(tagged.join("shut").join("in")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("canary.txt"), "kept").unwrap();
        let made = Command::new("cmd.exe").args(["/d", "/c", "mklink", "/J"]).arg(tagged.join("junction")).arg(&outside).output().unwrap();
        assert!(made.status.success(), "{made:?}");
        shut::give_list(&tagged.join("shut"), "D:P");
        // No name surrogate, and with the bit that says it may hold files:
        // the tag, the length of its data, a GUID, the data.
        let tag: [u32; 7] = [0x1000_1234, 4, 0x5049_4C4C, 0x4A5B_1234, 0x8D7C_6B5A, 0x1122_3344, 7];
        let held = std::fs::OpenOptions::new().write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(&tagged).unwrap();
        let mut given = 0u32;
        // SAFETY: an open handle and a buffer as long as said.
        let set = unsafe { DeviceIoControl(held.as_raw_handle() as HANDLE, SET_REPARSE_POINT, tag.as_ptr().cast(), std::mem::size_of_val(&tag) as u32, null_mut(), 0, &mut given, null_mut()) };
        assert_ne!(set, 0, "{}", last_error("FSCTL_SET_REPARSE_POINT"));
        drop(held);

        let sid = Profile::derive("Pill.Probe.tagged").unwrap().sid;
        let mut aside = None;
        remove_tree(&container, &sid, &mut Patience::none(), &mut aside).unwrap();
        assert!(std::fs::symlink_metadata(&container).is_err() && aside.is_none());
        assert_eq!(std::fs::read_to_string(outside.join("canary.txt")).unwrap(), "kept", "the junction went as the name it is");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Review 1 P2-1: whatever a profile's keys let its container do as
    /// Windows makes them, it may make none there once the profile is ours,
    /// however often it is asked for.
    #[test]
    fn a_profiles_registry_is_held_against_its_own_container() {
        let name = format!("Pill.Probe.held-{:016x}", random_u64().unwrap());
        let withheld = |profile: &Profile| {
            [format!(r"{STORAGE}\{}", name.to_ascii_lowercase()), format!(r"{MAPPINGS}\{}\Children", profile.sid)].map(|path| {
                let key = RegKey::open(HKEY_CURRENT_USER, &path).unwrap().unwrap_or_else(|| panic!("{path} is there"));
                let mut lets = vec![key.lets(&profile.sid, KEY_WITHHELD).unwrap()];
                for inner in key.subkeys().unwrap() {
                    lets.push(RegKey::open(key.0, &inner).unwrap().unwrap().lets(&profile.sid, KEY_WITHHELD).unwrap());
                }
                assert!(key.lets(&profile.sid, KEY_READ).unwrap(), "it reads them still");
                lets
            })
        };
        let made = Profile::made(&name, "Pill probe", "held").unwrap();
        assert!(withheld(&made).iter().flatten().any(|lets| *lets), "Windows lets it: else this proves nothing");
        for _ in 0..2 {
            let profile = Profile::ensure(&name, "Pill probe", "held").unwrap();
            assert!(!withheld(&profile).iter().flatten().any(|lets| *lets), "held");
        }
        Profile::delete(&name).unwrap();
        assert!(profiles(&name).unwrap().is_empty());
    }

    #[test]
    fn base64_is_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"run:abc"), "cnVuOmFiYw==");
    }

    #[test]
    fn environment_blocks_are_sorted_and_checked() {
        let block = environment(&[("b".into(), "2".into()), ("A".into(), "1".into())]).unwrap();
        assert_eq!(String::from_utf16_lossy(&block), "A=1\0b=2\0\0");
        assert!(environment(&[("A=B".into(), "1".into())]).is_err());
        assert_eq!(environment(&[]).unwrap(), vec![0, 0]);
        let twice = environment(&[("A".into(), "1".into()), ("a".into(), "2".into())]).unwrap();
        assert_eq!(String::from_utf16_lossy(&twice), "a=2\0\0", "the last of a name given twice");
    }

    #[test]
    fn tiers_never_open_in_this_build() {
        assert!(offline_capability().is_blocked());
    }
}
