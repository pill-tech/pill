//! The system's own store for the hub's master key, one per OS:
//!
//! - macOS: the login keychain, through `/usr/bin/security`.
//! - Linux: the Freedesktop Secret Service (GNOME Keyring, KWallet, KeePassXC
//!   and the like), through `secret-tool`. No C library is linked, so a static
//!   musl build stays one file.
//! - Windows: the Credential Manager (`CredReadW` / `CredWriteW`).
//!
//! Each keeps one item per data folder, so two hubs on one machine keep two
//! keys. The key is never on a command line: `security` and `secret-tool`
//! are given it on standard input, and every program started here has the
//! master key's variables taken out of its environment ([`super::kek::scrub`]).
//!
//! Also here: the lock a data folder's key is found, made and kept under
//! ([`KeyLock`]), and the files only their owner may open ([`private_file`];
//! on Windows `windows::protect` and `windows::check_private`, what modes
//! 0600 and 0400 are on Unix: `pill-platform`'s owner-only access lists,
//! which the node's private files share).

use std::path::Path;

use zeroize::Zeroizing;

use super::seal::Kek;

/// The item's service (macOS, Linux) or the start of its target (Windows).
pub const SERVICE: &str = "pill-hub-master-key";

/// The label an item is kept under where the store shows one.
const LABEL: &str = "Pill Hub Master Key";

/// A system store that keeps the master key of a data folder.
pub trait Keystore {
    /// What it is called, in an error or a warning.
    fn name(&self) -> &'static str;
    /// Where the key for `data` is kept in it, in an error.
    fn locate(&self, data: &Path) -> String;
    /// The key it holds for `data`; None when it holds none.
    fn read(&self, data: &Path) -> Result<Option<Kek>, String>;
    /// Keeps a new key for `data` and returns the key it then holds. One it
    /// holds already is never written over: that one is returned. Only with
    /// the folder's [`KeyLock`] held, which is what keeps two openers of one
    /// folder from keeping a key each.
    fn store(&self, data: &Path, key: &Kek, held: &KeyLock) -> Result<Kek, String>;
}

/// The store of the OS this hub runs on; None where there is none.
pub fn native() -> Option<Box<dyn Keystore>> {
    #[cfg(target_os = "macos")]
    {
        Some(Box::new(macos::LoginKeychain))
    }
    #[cfg(target_os = "linux")]
    {
        Some(Box::new(SecretTool::from_env()))
    }
    #[cfg(target_os = "windows")]
    {
        Some(Box::new(windows::CredentialManager))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

/// The data folder as the item is named after it: its canonical path. On
/// Windows without the `\\?\` that making it canonical puts before a drive
/// or a share, so the name reads as the folder is written.
pub fn folder(data: &Path) -> String {
    let data = std::fs::canonicalize(data).unwrap_or_else(|_| data.to_path_buf());
    let shown = data.display().to_string();
    if cfg!(windows) {
        plain_path(&shown)
    } else {
        shown
    }
}

/// A Windows path without its verbatim prefix where it has an ordinary
/// form: `\\?\C:\x` is `C:\x`, `\\?\UNC\host\share` is `\\host\share`.
/// Anything else (a volume GUID path, say) is left as it is.
fn plain_path(path: &str) -> String {
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    if let Some(rest) = path.strip_prefix(r"\\?\") {
        let drive = rest.as_bytes();
        if drive.len() >= 2 && drive[0].is_ascii_alphabetic() && drive[1] == b':' && (drive.len() == 2 || drive[2] == b'\\') {
            return rest.to_owned();
        }
    }
    path.to_owned()
}

/// Held while a data folder's master key is found, made, kept and sealed
/// under: an exclusive lock the OS holds on `<data>/master.key.lock`
/// (`flock` on Unix, `LockFileEx` on Windows). A second opener of the folder,
/// in this process or another, waits for it. The OS lets it go when it is
/// dropped or its process ends however it ends, so there is nothing stale to
/// clean up, and the file itself is left in place.
pub struct KeyLock {
    _file: std::fs::File,
}

impl KeyLock {
    pub const NAME: &'static str = "master.key.lock";

    /// Waits for the lock on `data`'s key, and holds it until dropped.
    pub fn take(data: &Path) -> Result<KeyLock, String> {
        let path = data.join(Self::NAME);
        let mut options = std::fs::OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        // One an earlier hub made may be open to others, who could hold the
        // lock and keep this hub from starting. It holds nothing: said, never
        // refused.
        if let Err(err) = make_private(&file, &path) {
            eprintln!("pill-hub: warning: {err}");
        }
        file.lock().map_err(|err| format!("{}: {err}", path.display()))?;
        Ok(KeyLock { _file: file })
    }
}

/// Reads a key out of the bytes a store gave back.
fn key_of(bytes: &[u8], what: &str) -> Result<Kek, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| format!("the {what}'s item is not a master key"))?;
    Kek::from_hex(text).map_err(|_| format!("the {what}'s item is not a master key"))
}

/// Makes the open file `file` (at `path`) its owner's alone: whether others
/// could open it before. On Unix through the handle, so what is checked,
/// changed and then read is one file whatever becomes of its name; on
/// Windows by its name, whose access list `file` does not hold.
#[cfg(unix)]
pub fn make_private(file: &std::fs::File, path: &Path) -> Result<bool, String> {
    use std::os::unix::fs::PermissionsExt;
    let at = |err: std::io::Error| format!("{}: {err}", path.display());
    let mode = file.metadata().map_err(at)?.permissions().mode() & 0o7777;
    if mode & 0o077 == 0 {
        return Ok(false);
    }
    file.set_permissions(std::fs::Permissions::from_mode(mode & 0o700)).map_err(|err| format!("{}: others of this machine may open it, and that could not be taken from them: {err}", path.display()))?;
    Ok(true)
}

#[cfg(windows)]
pub fn make_private(_file: &std::fs::File, path: &Path) -> Result<bool, String> {
    if windows::check_private(path).is_ok() {
        return Ok(false);
    }
    windows::protect(path).map(|()| true)
}

/// A file only its owner may open, made if it is not there, and open for
/// writing: mode 0600 on Unix. On Windows one made here is opened shared with
/// nobody and given its owner-only access list (`windows::protect`) before
/// that handle is let go, so no one else holds a handle opened before it;
/// one that is there already is given the same list.
#[cfg(unix)]
pub fn private_file(path: &Path) -> Result<std::fs::File, String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|err| format!("{}: {err}", path.display()))?;
    // Through the handle: the file opened, never another put at its name.
    file.set_permissions(std::fs::Permissions::from_mode(0o600)).map_err(|err| format!("{}: {err}", path.display()))?;
    Ok(file)
}

#[cfg(windows)]
pub fn private_file(path: &Path) -> Result<std::fs::File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    match std::fs::OpenOptions::new().write(true).create_new(true).share_mode(0).open(path) {
        Ok(file) => match windows::protect(path) {
            Ok(()) => Ok(file),
            Err(err) => {
                drop(file);
                let _ = std::fs::remove_file(path);
                Err(err)
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let file = std::fs::OpenOptions::new().write(true).open(path).map_err(|err| format!("{}: {err}", path.display()))?;
            windows::protect(path)?;
            Ok(file)
        }
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

#[cfg(target_os = "macos")]
pub mod macos {
    //! The login keychain, through `/usr/bin/security`: the key is given on
    //! its standard input, never on its command line.

    use std::path::Path;

    use zeroize::Zeroizing;

    use super::{folder, KeyLock, Keystore, SERVICE};
    use crate::keys::kek::scrub;
    use crate::keys::seal::Kek;

    /// `security`'s exit when the item is there already (errSecDuplicateItem).
    const DUPLICATE: i32 = 45;
    /// `security`'s exit when there is no such item (errSecItemNotFound).
    const NOT_FOUND: i32 = 44;

    pub struct LoginKeychain;

    /// The keychain item's account: the data folder.
    fn account(data: &Path) -> Result<String, String> {
        let account = format!("pill-hub:{}", folder(data));
        if account.contains(['"', '\\', '\n', '\r']) {
            return Err("the data folder's path cannot name a keychain item".into());
        }
        Ok(account)
    }

    impl Keystore for LoginKeychain {
        fn name(&self) -> &'static str {
            "login keychain"
        }

        fn locate(&self, data: &Path) -> String {
            format!("in the login keychain as service `{SERVICE}`, account `{}`", account(data).unwrap_or_else(|_| "pill-hub:<data folder>".into()))
        }

        fn read(&self, data: &Path) -> Result<Option<Kek>, String> {
            let account = account(data)?;
            let out = scrub(&mut std::process::Command::new("/usr/bin/security"))
                .args(["find-generic-password", "-s", SERVICE, "-a", &account, "-w"])
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output()
                .map_err(|err| format!("security: {err}"))?;
            let stdout = Zeroizing::new(out.stdout);
            if out.status.code() == Some(NOT_FOUND) {
                return Ok(None);
            }
            if !out.status.success() {
                return Err(format!("security exited {}", out.status));
            }
            super::key_of(&stdout, "keychain").map(Some)
        }

        /// Kept with `security -i`, the key on its standard input, then read
        /// back. An item that is there already is never written over: the
        /// key it holds is returned instead.
        fn store(&self, data: &Path, key: &Kek, _held: &KeyLock) -> Result<Kek, String> {
            use std::io::Write;
            let account = account(data)?;
            let mut child = scrub(&mut std::process::Command::new("/usr/bin/security"))
                .arg("-i")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|err| format!("security: {err}"))?;
            {
                let mut stdin = child.stdin.take().ok_or("security: no standard input")?;
                let hex = Zeroizing::new(key.to_hex());
                let line = Zeroizing::new(format!("add-generic-password -s \"{SERVICE}\" -a \"{account}\" -w \"{}\"\n", hex.as_str()));
                stdin.write_all(line.as_bytes()).map_err(|err| format!("security: {err}"))?;
            }
            let status = child.wait().map_err(|err| format!("security: {err}"))?;
            let duplicate = status.code() == Some(DUPLICATE);
            if !status.success() && !duplicate {
                return Err(format!("security exited {status}"));
            }
            match self.read(data)? {
                Some(back) if duplicate => Ok(back),
                // Compared in hex that is wiped after, never left in memory.
                Some(back) if *Zeroizing::new(back.to_hex()) == *Zeroizing::new(key.to_hex()) => Ok(back),
                Some(_) => Err("the keychain holds another key for this folder".into()),
                None => Err("the keychain did not give the key back".into()),
            }
        }
    }
}

/// The Freedesktop Secret Service, through `secret-tool` (libsecret's own
/// command line tool): `lookup` to read, `store` with the key on its standard
/// input to keep. Its item: service [`SERVICE`], account `pill-hub:<data
/// folder>`, label [`LABEL`].
///
/// There is no session bus on a server (no `DBUS_SESSION_BUS_ADDRESS`, no
/// `$XDG_RUNTIME_DIR/bus`), often no `secret-tool`, and a keyring can be
/// locked with nobody there to unlock it: each is an error here, and every
/// call made through one `SecretTool` shares one budget of `timeout`, so the
/// hub is never held up longer than that before it keeps its key in
/// `<data>/master.key` instead (or says why it cannot open a sealed
/// `keys.db`).
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub struct SecretTool {
    /// The program, or why there is none.
    pub program: Result<std::path::PathBuf, String>,
    /// Whether a session bus is there to reach the service on, or why not.
    pub bus: Result<(), String>,
    /// How long all its calls may take together: a locked keyring asks to
    /// be unlocked, and nobody may be there to.
    pub timeout: std::time::Duration,
    /// When that time is up, from its first call.
    pub(crate) deadline: std::cell::Cell<Option<std::time::Instant>>,
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
impl SecretTool {
    /// How long its calls may take together by default: time to unlock a
    /// keyring when asked, and well inside the 120 seconds pill-watchdog
    /// gives a starting hub.
    pub const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

    /// How long its output may go on after it has ended: a program it
    /// started that kept its output open.
    const GRACE: std::time::Duration = std::time::Duration::from_secs(2);

    /// The most of its output kept, less than what is set aside for it, so
    /// the key read is never copied to a larger buffer and left behind.
    const OUTPUT: u64 = 4000;

    pub fn new(program: Result<std::path::PathBuf, String>, bus: Result<(), String>, timeout: std::time::Duration) -> SecretTool {
        SecretTool { program, bus, timeout, deadline: std::cell::Cell::new(None) }
    }

    /// `secret-tool` in a folder named by an absolute `PATH` entry (an empty
    /// or relative one would name the current folder), and the session bus
    /// this process was given.
    pub fn from_env() -> SecretTool {
        let program = std::env::var_os("PATH")
            .and_then(|path| std::env::split_paths(&path).filter(|dir| dir.is_absolute()).map(|dir| dir.join("secret-tool")).find(|candidate| is_program(candidate)))
            .ok_or_else(|| "secret-tool is not installed (libsecret-tools)".to_owned());
        let bus = session_bus(std::env::var_os("DBUS_SESSION_BUS_ADDRESS").as_deref(), std::env::var_os("XDG_RUNTIME_DIR").as_deref());
        SecretTool::new(program, bus, Self::TIMEOUT)
    }

    fn account(data: &Path) -> String {
        format!("pill-hub:{}", folder(data))
    }

    /// Runs `secret-tool` with `args`, `input` on its standard input, and
    /// stops it when the budget is spent.
    fn run(&self, args: &[&str], input: Option<&[u8]>) -> Result<Ran, String> {
        use std::io::Write;
        self.bus.clone()?;
        let program = self.program.clone()?;
        let deadline = match self.deadline.get() {
            Some(deadline) => deadline,
            None => {
                let deadline = std::time::Instant::now() + self.timeout;
                self.deadline.set(Some(deadline));
                deadline
            }
        };
        if std::time::Instant::now() >= deadline {
            return Err(format!("secret-tool gave no answer in {}s (is the keyring locked?)", self.timeout.as_secs()));
        }
        let mut child = super::kek::scrub(&mut std::process::Command::new(&program))
            .args(args)
            .stdin(if input.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() })
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|err| format!("secret-tool: {err}"))?;
        if let Some(input) = input {
            let mut stdin = child.stdin.take().ok_or("secret-tool: no standard input")?;
            let written = stdin.write_all(input);
            drop(stdin);
            if let Err(err) = written {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("secret-tool: {err}"));
            }
        }
        // What it says is small (a key, a line of error): read as it comes,
        // so a full pipe never stops it.
        let out = drain(child.stdout.take().ok_or("secret-tool: no standard output")?);
        let err = drain(child.stderr.take().ok_or("secret-tool: no standard error")?);
        let status = loop {
            match child.try_wait().map_err(|err| format!("secret-tool: {err}"))? {
                Some(status) => break status,
                None if std::time::Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("secret-tool gave no answer in {}s (is the keyring locked?)", self.timeout.as_secs()));
                }
                None => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        };
        let unended = || "secret-tool ended, but a program it started kept its output open".to_owned();
        let out = out.recv_timeout(Self::GRACE).map_err(|_| unended())?;
        let err = err.recv_timeout(Self::GRACE).map_err(|_| unended())?;
        let err = String::from_utf8_lossy(&err).trim().chars().take(300).collect();
        Ok(Ran { code: status.code(), out, err })
    }
}

/// Reads all of `from` (up to [`SecretTool::OUTPUT`]) on a thread of its
/// own, into a buffer set aside whole at the start and wiped when dropped,
/// and gives it over when its end is reached.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn drain<R: std::io::Read + Send + 'static>(mut from: R) -> std::sync::mpsc::Receiver<Zeroizing<Vec<u8>>> {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Zeroizing::new(Vec::with_capacity(4096));
        let _ = from.by_ref().take(SecretTool::OUTPUT).read_to_end(&mut buf);
        let _ = send.send(buf);
    });
    receive
}

/// What a run of `secret-tool` gave back: its exit code (None: stopped by a
/// signal), its output, wiped when dropped, and the start of its errors.
struct Ran {
    code: Option<i32>,
    out: Zeroizing<Vec<u8>>,
    err: String,
}

/// An error `secret-tool` printed, said once as its own: it names itself.
fn said(err: &str) -> String {
    if err.starts_with("secret-tool") {
        err.to_owned()
    } else {
        format!("secret-tool: {err}")
    }
}

/// Whether `path` is a file this user may run.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn is_program(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Whether there is a session bus to reach the Secret Service on: the
/// address the session gave, or the user bus systemd keeps at
/// `$XDG_RUNTIME_DIR/bus` (where GLib looks when none is given).
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub fn session_bus(address: Option<&std::ffi::OsStr>, runtime: Option<&std::ffi::OsStr>) -> Result<(), String> {
    if address.is_some_and(|address| !address.is_empty()) {
        return Ok(());
    }
    if runtime.filter(|dir| !dir.is_empty()).is_some_and(|dir| Path::new(dir).join("bus").exists()) {
        return Ok(());
    }
    Err("no session bus to reach the Secret Service on (DBUS_SESSION_BUS_ADDRESS is not set)".into())
}

impl Keystore for SecretTool {
    fn name(&self) -> &'static str {
        "Secret Service"
    }

    fn locate(&self, data: &Path) -> String {
        format!("in the Secret Service (secret-tool) as service `{SERVICE}`, account `{}`", Self::account(data))
    }

    fn read(&self, data: &Path) -> Result<Option<Kek>, String> {
        let account = Self::account(data);
        let Ran { code, out, err } = self.run(&["lookup", "service", SERVICE, "account", &account], None)?;
        match code {
            Some(0) => key_of(&out, "Secret Service").map(Some),
            // Nothing found: it exits 1 and says nothing. Said with a
            // message, it is an error (no service, a locked keyring).
            Some(1) if err.is_empty() && out.is_empty() => Ok(None),
            _ if !err.is_empty() => Err(said(&err)),
            Some(code) => Err(format!("secret-tool exited {code}")),
            None => Err("secret-tool was stopped".into()),
        }
    }

    /// `secret-tool store` writes over an item that is there, so the key is
    /// looked for first, under the folder's [`KeyLock`] another opener waits
    /// on, and read back after, so what is returned is what the service
    /// holds.
    fn store(&self, data: &Path, key: &Kek, _held: &KeyLock) -> Result<Kek, String> {
        if let Some(held) = self.read(data)? {
            return Ok(held);
        }
        let account = Self::account(data);
        let label = format!("--label={LABEL}");
        let hex = Zeroizing::new(key.to_hex());
        let Ran { code, err, .. } = self.run(&["store", &label, "service", SERVICE, "account", &account], Some(hex.as_bytes()))?;
        match code {
            Some(0) => {}
            _ if !err.is_empty() => return Err(said(&err)),
            Some(code) => return Err(format!("secret-tool exited {code}")),
            None => return Err("secret-tool was stopped".into()),
        }
        // What it holds now is the key, even where it is not the one given:
        // nothing has been sealed under either yet.
        self.read(data)?.ok_or_else(|| "the Secret Service did not give the key back".into())
    }
}

/// The text of a credential's blob: as kept here, hex in UTF-8; as Windows'
/// own tools keep a password (`cmdkey`, the Credential Manager, PowerShell),
/// hex in UTF-16LE, every second byte zero. Hex holds no zero byte, so the
/// two are never mistaken for each other.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn blob_text(bytes: &[u8]) -> Zeroizing<Vec<u8>> {
    let wide = bytes.len() >= 2 && bytes.len().is_multiple_of(2) && bytes.as_chunks::<2>().0.iter().all(|pair| pair[1] == 0);
    let mut text = Zeroizing::new(Vec::with_capacity(bytes.len()));
    if wide {
        text.extend(bytes.as_chunks::<2>().0.iter().map(|pair| pair[0]));
    } else {
        text.extend_from_slice(bytes);
    }
    text
}

#[cfg(windows)]
pub mod windows {
    //! The Credential Manager, and owner-only access lists for key files.

    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND, ERROR_NO_SUCH_LOGON_SESSION};
    use windows_sys::Win32::Security::Credentials::{CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC};
    use zeroize::Zeroizing;

    use super::{folder, KeyLock, Keystore, LABEL, SERVICE};
    use crate::keys::seal::Kek;

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// A Windows error code in words: the code, and what it means where it
    /// has a likely cause here.
    fn error_words(what: &str, code: u32) -> String {
        if code == ERROR_NO_SUCH_LOGON_SESSION {
            return format!(
                "{what} failed: this logon session has no Credential Manager (Windows error {code}; a service or a scheduled task with no loaded user profile has none). Set PILL_KEY_FILE or PILL_KEYCHAIN=0 for a hub run that way"
            );
        }
        format!("{what} failed (Windows error {code})")
    }

    fn last_error(what: &str) -> String {
        // SAFETY: GetLastError only reads this thread's last error code.
        error_words(what, unsafe { GetLastError() })
    }

    /// Gives `path` an access list that lets this user alone in, with
    /// nothing inherited from its folder: what mode 0600 is on Unix
    /// ([`pill_platform::storage::windows::protect`]).
    pub fn protect(path: &Path) -> Result<(), String> {
        pill_platform::storage::windows::protect(path).map_err(|err| err.to_string())
    }

    /// Refuses a key file owned by anyone but this user, SYSTEM or the
    /// Administrators, or that lets any other account read or change it:
    /// what `mode & 0o077` is on Unix. Each refusal names the `icacls`
    /// command that puts it right
    /// ([`pill_platform::storage::windows::check_owner_only`]).
    pub fn check_private(path: &Path) -> Result<(), String> {
        pill_platform::storage::windows::check_owner_only(path, "a master key file").map_err(|err| err.to_string())
    }

    /// The Credential Manager: a generic credential, target
    /// `pill-hub-master-key:<data folder>`, kept on this machine for this
    /// user, holding the key in hex.
    pub struct CredentialManager;

    impl CredentialManager {
        fn target(data: &Path) -> String {
            format!("{SERVICE}:{}", folder(data))
        }
    }

    impl Keystore for CredentialManager {
        fn name(&self) -> &'static str {
            "Windows Credential Manager"
        }

        fn locate(&self, data: &Path) -> String {
            format!("in the Windows Credential Manager as the generic credential `{}`", Self::target(data))
        }

        fn read(&self, data: &Path) -> Result<Option<Kek>, String> {
            let target = wide(OsStr::new(&Self::target(data)));
            let mut credential: *mut CREDENTIALW = null_mut();
            // SAFETY: `target` is NUL-ended; on success `credential` is
            // Windows' own, valid until CredFree.
            if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } == 0 {
                // SAFETY: reads this thread's last error code.
                let error = unsafe { GetLastError() };
                if error == ERROR_NOT_FOUND {
                    return Ok(None);
                }
                return Err(error_words("CredReadW", error));
            }
            // SAFETY: `credential` is valid until CredFree below; its blob is
            // CredentialBlobSize bytes, copied out, then wiped in place
            // before it is freed, once.
            let bytes = unsafe {
                let size = (*credential).CredentialBlobSize as usize;
                let blob = (*credential).CredentialBlob;
                let mut bytes = Zeroizing::new(Vec::with_capacity(size));
                if !blob.is_null() {
                    bytes.extend_from_slice(std::slice::from_raw_parts(blob, size));
                    for offset in 0..size {
                        std::ptr::write_volatile(blob.add(offset), 0);
                    }
                }
                CredFree(credential as *const c_void);
                bytes
            };
            super::key_of(&super::blob_text(&bytes), "Credential Manager").map(Some)
        }

        /// `CredWriteW` writes over a credential that is there, so the key
        /// is looked for first, under the folder's [`KeyLock`], and read
        /// back after.
        fn store(&self, data: &Path, key: &Kek, _held: &KeyLock) -> Result<Kek, String> {
            if let Some(held) = self.read(data)? {
                return Ok(held);
            }
            let mut target = wide(OsStr::new(&Self::target(data)));
            let mut comment = wide(OsStr::new(LABEL));
            let mut user = wide(OsStr::new("pill-hub"));
            let hex = Zeroizing::new(key.to_hex());
            let mut blob = Zeroizing::new(hex.as_bytes().to_vec());
            let credential = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: target.as_mut_ptr(),
                Comment: comment.as_mut_ptr(),
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                UserName: user.as_mut_ptr(),
                ..Default::default()
            };
            // SAFETY: every pointer in `credential` is into a buffer above
            // that outlives the call; CredWriteW copies what it keeps.
            if unsafe { CredWriteW(&credential, 0) } == 0 {
                return Err(last_error("CredWriteW"));
            }
            self.read(data)?.ok_or_else(|| "the Credential Manager did not give the key back".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-os-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_session_bus_is_the_address_given_or_the_user_bus() {
        use std::ffi::OsStr;
        assert!(session_bus(Some(OsStr::new("unix:path=/run/user/1000/bus")), None).is_ok());
        assert!(session_bus(Some(OsStr::new("")), None).is_err());
        assert!(session_bus(None, None).unwrap_err().contains("DBUS_SESSION_BUS_ADDRESS"));
        let dir = scratch("bus");
        assert!(session_bus(None, Some(dir.as_os_str())).is_err());
        std::fs::write(dir.join("bus"), b"").unwrap();
        assert!(session_bus(None, Some(dir.as_os_str())).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_lock_has_one_holder_at_a_time_and_its_file_stays() {
        let dir = scratch("lock");
        let first = KeyLock::take(&dir).unwrap();
        let (sent, got) = std::sync::mpsc::channel();
        let waiter = {
            let dir = dir.clone();
            std::thread::spawn(move || {
                let second = KeyLock::take(&dir).unwrap();
                sent.send(std::time::Instant::now()).unwrap();
                drop(second);
            })
        };
        // Held: the second waits, however long the first holds it.
        assert!(got.recv_timeout(std::time::Duration::from_millis(600)).is_err(), "taken while held");
        let freed = std::time::Instant::now();
        drop(first);
        let taken = got.recv_timeout(std::time::Duration::from_secs(10)).expect("never taken once freed");
        assert!(taken >= freed);
        waiter.join().unwrap();
        // Nothing to clean up: the file stays, and is taken again at once.
        assert!(dir.join(KeyLock::NAME).exists());
        drop(KeyLock::take(&dir).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_read_back_is_64_hex_characters_or_refused() {
        let key = Kek::random().unwrap();
        assert_eq!(key_of(format!("{}\n", key.to_hex()).as_bytes(), "store").unwrap().to_hex(), key.to_hex());
        assert!(key_of(b"not a key", "store").unwrap_err().contains("not a master key"));
        assert!(key_of(&[0xff, 0xfe], "store").is_err());
    }

    #[test]
    fn a_credential_kept_by_windows_own_tools_is_read_as_kept_here() {
        let key = Kek::random().unwrap();
        let hex = key.to_hex();
        let utf16: Vec<u8> = hex.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(utf16.len(), 128);
        assert_eq!(key_of(&blob_text(&utf16), "store").unwrap().to_hex(), hex);
        assert_eq!(key_of(&blob_text(hex.as_bytes()), "store").unwrap().to_hex(), hex);
        assert!(key_of(&blob_text(b"not a key"), "store").is_err());
    }

    #[test]
    fn a_windows_folder_is_named_without_its_verbatim_prefix() {
        assert_eq!(plain_path(r"\\?\C:\Users\me\pill"), r"C:\Users\me\pill");
        assert_eq!(plain_path(r"\\?\D:"), r"D:");
        assert_eq!(plain_path(r"\\?\UNC\host\share\pill"), r"\\host\share\pill");
        assert_eq!(plain_path(r"\\?\Volume{0b7e}\pill"), r"\\?\Volume{0b7e}\pill");
        assert_eq!(plain_path(r"C:\pill"), r"C:\pill");
        assert_eq!(plain_path("/home/me/pill"), "/home/me/pill");
    }

    #[test]
    fn what_secret_tool_says_is_said_once() {
        assert_eq!(said("secret-tool: Cannot autolaunch D-Bus"), "secret-tool: Cannot autolaunch D-Bus");
        assert_eq!(said("Cannot prompt"), "secret-tool: Cannot prompt");
    }

    #[test]
    #[cfg(unix)]
    fn a_private_file_is_its_owners_alone_and_open_to_write() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("private");
        let path = dir.join("local.key");
        private_file(&path).unwrap().write_all(b"abc").unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        // One there already is made private again, and kept as it was.
        drop(private_file(&path).unwrap());
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn a_private_file_is_its_owners_alone_and_open_to_write() {
        use std::io::Write;
        let dir = scratch("private");
        let path = dir.join("local.key");
        {
            let mut file = private_file(&path).unwrap();
            // Shared with nobody while it is being made.
            assert!(std::fs::File::open(&path).is_err());
            file.write_all(b"abc").unwrap();
        }
        windows::check_private(&path).unwrap();
        // Let others in, then made private again.
        let granted = std::process::Command::new("icacls").arg(&path).args(["/grant", "*S-1-1-0:R"]).output().unwrap();
        assert!(granted.status.success());
        assert!(windows::check_private(&path).unwrap_err().contains("S-1-1-0"));
        drop(private_file(&path).unwrap());
        windows::check_private(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
