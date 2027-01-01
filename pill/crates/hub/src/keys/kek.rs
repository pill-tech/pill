//! Where the hub's master key comes from, in this order:
//!
//! 1. `PILL_MASTER_KEY_HEX`: 64 hex characters.
//! 2. `PILL_KEY_FILE`: a file only its owner can read, holding the key in hex.
//! 3. `<data>/master.key`: the same, made earlier by this hub.
//! 4. The system's own key store, under the hub's data folder
//!    ([`super::os_store`]): the login keychain on macOS, the Secret Service
//!    on Linux, the Credential Manager on Windows. Never for a folder in the
//!    temporary directory (tests) unless `PILL_KEYCHAIN=1`, nor with
//!    `PILL_KEYCHAIN=0`.
//! 5. A new key: kept in that store where it can keep one, else written to a
//!    new `<data>/master.key` (mode 0400; on Windows an owner-only access
//!    list) with a warning.
//!
//! A new key is only made for a `keys.db` that has nothing sealed yet: one
//! that has is never given a key it was not sealed with.
//!
//! The key is never printed, and never on a command line: `security` and
//! `secret-tool` are given it on standard input, the Credential Manager in
//! memory. `pill-hub run` takes `PILL_MASTER_KEY_HEX` out of its own
//! environment before any thread starts ([`take_env`]), and every program
//! the hub starts has both variables removed from its environment
//! ([`scrub`]), so neither its node, its gateway nor any harness inherits
//! the key.

use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use super::os_store::{self, KeyLock, Keystore};
use super::seal::Kek;

pub const MASTER_FILE: &str = "master.key";

/// The variables that name or hold the master key: never passed on.
pub const SECRET_ENV: [&str; 2] = ["PILL_MASTER_KEY_HEX", "PILL_KEY_FILE"];

/// Removes [`SECRET_ENV`] from what a program the hub starts inherits.
pub fn scrub(command: &mut std::process::Command) -> &mut std::process::Command {
    for name in SECRET_ENV {
        command.env_remove(name);
    }
    command
}

/// Reads `PILL_MASTER_KEY_HEX` and takes it out of this process's
/// environment. Call it while the process has one thread, before a runtime
/// starts: the key then lives only in the hub's memory.
pub fn take_env() -> Result<Option<Kek>, String> {
    let Some(hex) = std::env::var_os("PILL_MASTER_KEY_HEX") else { return Ok(None) };
    std::env::remove_var("PILL_MASTER_KEY_HEX");
    let hex = Zeroizing::new(hex.into_string().map_err(|_| "PILL_MASTER_KEY_HEX: a master key is 64 hex characters".to_owned())?);
    Kek::from_hex(&hex).map(Some).map_err(|err| format!("PILL_MASTER_KEY_HEX: {err}"))
}

/// The master key for the `keys.db` in `data`. `may_make`: nothing in it is
/// sealed yet, so a key may be made.
pub fn resolve(data: &Path, may_make: bool) -> Result<Kek, String> {
    resolve_given(data, may_make, None)
}

/// [`resolve`], with a key taken from the environment at start ahead of
/// everything else. Holds the folder's [`KeyLock`] while it looks.
pub fn resolve_given(data: &Path, may_make: bool, given: Option<Kek>) -> Result<Kek, String> {
    let held = KeyLock::take(data)?;
    resolve_held(data, may_make, given, &held)
}

/// [`resolve_given`] for a caller that holds the folder's [`KeyLock`]
/// already: [`super::Keys::open_given`], which holds it from deciding
/// whether a key may be made until the file is sealed under the one found,
/// so two openers of one fresh folder never make a key each. It is never
/// taken again here (a second lock on the folder from the same opener would
/// wait on itself).
pub fn resolve_held(data: &Path, may_make: bool, given: Option<Kek>, held: &KeyLock) -> Result<Kek, String> {
    let native = os_store::native();
    let setting = std::env::var("PILL_KEYCHAIN").ok();
    resolve_in(data, may_make, given, native.as_deref(), setting.as_deref(), held)
}

/// [`resolve_held`], with the system's key store (None: there is none) and
/// `PILL_KEYCHAIN`'s value given, so a test can give its own.
fn resolve_in(data: &Path, may_make: bool, given: Option<Kek>, native: Option<&dyn Keystore>, setting: Option<&str>, held: &KeyLock) -> Result<Kek, String> {
    if let Some(key) = given {
        return Ok(key);
    }
    if let Some(hex) = std::env::var_os("PILL_MASTER_KEY_HEX") {
        let hex = Zeroizing::new(hex.into_string().map_err(|_| "PILL_MASTER_KEY_HEX: a master key is 64 hex characters".to_owned())?);
        let key = Kek::from_hex(&hex).map_err(|err| format!("PILL_MASTER_KEY_HEX: {err}"))?;
        return Ok(key);
    }
    if let Some(path) = std::env::var_os("PILL_KEY_FILE") {
        let path = PathBuf::from(path);
        return read_file(&path).map_err(|err| format!("PILL_KEY_FILE: {err}"));
    }
    let file = data.join(MASTER_FILE);
    if file.exists() {
        return read_file(&file);
    }
    let temporary = is_temporary(data);
    let store = native.filter(|_| keychain_choice(setting, temporary));
    let put_back = || format!("set PILL_MASTER_KEY_HEX or PILL_KEY_FILE, or put it back at {}", file.display());
    // Why the store could not be read, when it could not: a new key is then
    // never kept there. What it holds is unknown, and asking again would
    // only wait as long again.
    let mut unreadable = None;
    if let Some(store) = store {
        match store.read(data) {
            Ok(Some(key)) => return Ok(key),
            Ok(None) => {}
            Err(why) => {
                if !may_make {
                    return Err(format!(
                        "keys.db is sealed and its master key could not be read from the {}: {why}; {}, or make the key readable {}",
                        store.name(),
                        put_back(),
                        store.locate(data)
                    ));
                }
                unreadable = Some(why);
            }
        }
    }
    if !may_make {
        let keychain = store.map(|store| format!(", or {}", store.locate(data))).unwrap_or_default();
        return Err(format!("keys.db is sealed, and no master key was found: {}{keychain}", put_back()));
    }
    let key = Kek::random()?;
    if let Some(store) = store {
        let kept = match unreadable {
            Some(why) => Err(why),
            None => store.store(data, &key, held),
        };
        match kept {
            // What the store holds is the key, even where it is not the one
            // made here.
            Ok(kept) => return Ok(kept),
            Err(why) => eprintln!("pill-hub: warning: the {} could not keep the master key ({why}); it is kept in {} instead, readable by this user only", store.name(), file.display()),
        }
    } else if native.is_some() && !temporary {
        eprintln!("pill-hub: warning: the master key is kept in {} (PILL_KEYCHAIN=0)", file.display());
    } else if !temporary {
        eprintln!("pill-hub: warning: no keychain here; the master key is kept in {}, readable by this user only", file.display());
    }
    write_file(&file, &key)
}

/// A key file: 64 hex characters (or the 32 bytes themselves), readable by
/// its owner only: on Unix no bit for its group or others, on Windows no
/// entry in its access list that lets another account read or change it.
///
/// What is checked is what is read: one open file, whatever is put at its
/// name meanwhile.
pub fn read_file(path: &Path) -> Result<Kek, String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = file.metadata().map_err(|err| format!("{}: {err}", path.display()))?.permissions().mode() & 0o777;
        if mode & 0o077 != 0 {
            return Err(format!("{}: a master key file must be readable by its owner only (0400 or 0600), not {mode:o}", path.display()));
        }
    }
    #[cfg(windows)]
    os_store::windows::check_private(path)?;
    // Room for any key set aside whole, so none is left behind by a buffer
    // grown out of; one longer is no key.
    let mut bytes = Zeroizing::new(Vec::with_capacity(4096));
    file.by_ref().take(4096).read_to_end(&mut bytes).map_err(|err| format!("{}: {err}", path.display()))?;
    if bytes.len() == 32 {
        let mut raw = Zeroizing::new([0u8; 32]);
        raw.copy_from_slice(&bytes);
        return Ok(Kek::from_bytes(*raw));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| format!("{}: a master key is 64 hex characters", path.display()))?;
    Kek::from_hex(text).map_err(|err| format!("{}: {err}", path.display()))
}

/// Writes a new key file, mode 0400 (on Windows, an access list for its
/// owner alone, set before the key is in it), whole or not at all, and
/// returns the key the file holds. A file that is there already is never
/// written over: another hub opening the same folder made it first, and its
/// key is the one returned.
pub fn write_file(path: &Path, key: &Kek) -> Result<Kek, String> {
    let mut suffix = [0u8; 8];
    getrandom::fill(&mut suffix).map_err(|err| format!("no random bytes: {err}"))?;
    let tmp = path.with_extension(format!("key.new-{}-{}", std::process::id(), super::hex(&suffix)));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o400);
    }
    #[cfg(windows)]
    {
        // Shared with nobody while it is open: no one else opens it to
        // read between its making and its access list being set.
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let file = options.open(&tmp).map_err(|err| format!("{}: {err}", tmp.display()))?;
    if let Err(err) = fill(file, &tmp, key) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    // A link fails where a file is there already, where a rename would
    // write over it.
    let linked = std::fs::hard_link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(key.clone()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => read_file(path),
        Err(err) => Err(format!("{}: {err}", path.display())),
    }
}

/// Puts the key in the new file `tmp`, made only its owner's first on
/// Windows, and has it on disk before it is linked in.
fn fill(mut file: std::fs::File, tmp: &Path, key: &Kek) -> Result<(), String> {
    use std::io::Write;
    #[cfg(windows)]
    os_store::windows::protect(tmp)?;
    let hex = Zeroizing::new(key.to_hex());
    let line = Zeroizing::new(format!("{}\n", hex.as_str()));
    file.write_all(line.as_bytes()).map_err(|err| format!("{}: {err}", tmp.display()))?;
    file.sync_all().map_err(|err| format!("{}: {err}", tmp.display()))
}

/// Whether a folder is in the temporary directory: a test's. Both sides are
/// made canonical (on Windows, `\\?\C:\...`), so a path written either
/// way is found.
fn is_temporary(data: &Path) -> bool {
    let data = std::fs::canonicalize(data).unwrap_or_else(|_| data.to_path_buf());
    let temp = std::env::temp_dir();
    let mut roots = vec![temp.clone()];
    if let Ok(temp) = std::fs::canonicalize(&temp) {
        roots.push(temp);
    }
    #[cfg(unix)]
    roots.extend(["/tmp", "/private/tmp", "/var/folders", "/private/var/folders"].map(PathBuf::from));
    roots.iter().any(|root| data.starts_with(root))
}

/// Whether the system's key store is asked, given `PILL_KEYCHAIN`: off with
/// `0`, `off`, `false` or `no`; on with `1`, `on`, `true` or `yes`, even
/// for a test's folder; else on unless the folder is a test's.
fn keychain_choice(setting: Option<&str>, temporary: bool) -> bool {
    match setting.map(str::trim) {
        Some("0" | "off" | "false" | "no") => false,
        Some("1" | "on" | "true" | "yes") => true,
        _ => !temporary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_folder_never_asks_the_keychain() {
        let dir = std::env::temp_dir().join(format!("pill-kek-temp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(is_temporary(&dir));
        assert!(!keychain_choice(None, is_temporary(&dir)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pill_keychain_turns_the_store_off_and_on_alike_on_every_os() {
        for off in ["0", "off", "false", "no", " 0 "] {
            assert!(!keychain_choice(Some(off), false), "{off}");
            assert!(!keychain_choice(Some(off), true), "{off}");
        }
        for on in ["1", "on", "true", "yes", "1\n"] {
            assert!(keychain_choice(Some(on), false), "{on}");
            assert!(keychain_choice(Some(on), true), "{on}");
        }
        for unset in [None, Some(""), Some("maybe")] {
            assert!(keychain_choice(unset, false));
            assert!(!keychain_choice(unset, true));
        }
    }

    #[test]
    fn a_folder_not_there_yet_is_judged_by_its_name() {
        assert!(is_temporary(&std::env::temp_dir().join("pill-kek-not-there")));
        #[cfg(unix)]
        assert!(!is_temporary(Path::new("/pill-kek-not-there/data")));
        #[cfg(windows)]
        assert!(!is_temporary(Path::new(r"C:\pill-kek-not-there\data")));
    }

    #[test]
    #[cfg(unix)]
    fn a_key_file_others_can_read_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-kek-mode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(MASTER_FILE);
        let key = Kek::random().unwrap();
        write_file(&path, &key).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o400);
        assert_eq!(read_file(&path).unwrap().to_hex(), key.to_hex());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_file(&path).unwrap_err().contains("owner only"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn a_key_file_others_can_read_is_refused() {
        let dir = std::env::temp_dir().join(format!("pill-kek-mode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(MASTER_FILE);
        let key = Kek::random().unwrap();
        write_file(&path, &key).unwrap();
        os_store::windows::check_private(&path).unwrap();
        assert_eq!(read_file(&path).unwrap().to_hex(), key.to_hex());
        // Everyone (S-1-1-0) let in to read it.
        let granted = std::process::Command::new("icacls").arg(&path).args(["/grant", "*S-1-1-0:R"]).output().unwrap();
        assert!(granted.status.success());
        assert!(read_file(&path).unwrap_err().contains("owner only"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_file_that_is_there_is_never_written_over() {
        let dir = std::env::temp_dir().join(format!("pill-kek-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(MASTER_FILE);
        let first = Kek::random().unwrap();
        assert_eq!(write_file(&path, &first).unwrap().to_hex(), first.to_hex());
        // A second opener with its own new key gets the first one back.
        let second = Kek::random().unwrap();
        assert_eq!(write_file(&path, &second).unwrap().to_hex(), first.to_hex());
        assert_eq!(read_file(&path).unwrap().to_hex(), first.to_hex());
        // No half-written file is left beside it.
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(left, vec![std::ffi::OsString::from(MASTER_FILE)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_given_at_start_comes_before_everything_else() {
        let dir = std::env::temp_dir().join(format!("pill-kek-given-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let on_disk = Kek::random().unwrap();
        write_file(&dir.join(MASTER_FILE), &on_disk).unwrap();
        let given = Kek::random().unwrap();
        assert_eq!(resolve_given(&dir, false, Some(given.clone())).unwrap().to_hex(), given.to_hex());
        assert_eq!(resolve_given(&dir, false, None).unwrap().to_hex(), on_disk.to_hex());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn a_program_the_hub_starts_never_inherits_the_master_key() {
        let mut command = std::process::Command::new("env");
        command.env("PILL_MASTER_KEY_HEX", "aa").env("PILL_KEY_FILE", "/k");
        scrub(&mut command);
        let envs: Vec<(String, Option<String>)> = command
            .get_envs()
            .map(|(name, value)| (name.to_string_lossy().into_owned(), value.map(|value| value.to_string_lossy().into_owned())))
            .collect();
        for name in SECRET_ENV {
            assert!(envs.contains(&(name.to_owned(), None)), "{name} is passed on: {envs:?}");
        }
        // Run, it sees neither, even where they were set on it.
        let out = command.output().unwrap();
        let seen = String::from_utf8_lossy(&out.stdout);
        assert!(!seen.contains("PILL_MASTER_KEY_HEX") && !seen.contains("PILL_KEY_FILE"), "{seen}");
    }

    /// A stand-in `secret-tool` kept in its own folder: it notes each
    /// command line in `argv` and what it was given in `stdin`, and keeps
    /// one item in `held`.
    #[cfg(unix)]
    mod secret_tool {
        use std::path::{Path, PathBuf};
        use std::time::Duration;

        use super::super::*;
        use crate::keys::os_store::SecretTool;

        /// A store that counts what it is asked, however little of it a
        /// stand-in stopped at the end of its time got to note.
        struct Counted<'a> {
            tool: &'a SecretTool,
            reads: std::cell::Cell<usize>,
            stores: std::cell::Cell<usize>,
        }

        impl Keystore for Counted<'_> {
            fn name(&self) -> &'static str {
                self.tool.name()
            }

            fn locate(&self, data: &Path) -> String {
                self.tool.locate(data)
            }

            fn read(&self, data: &Path) -> Result<Option<Kek>, String> {
                self.reads.set(self.reads.get() + 1);
                self.tool.read(data)
            }

            fn store(&self, data: &Path, key: &Kek, held: &KeyLock) -> Result<Kek, String> {
                self.stores.set(self.stores.get() + 1);
                self.tool.store(data, key, held)
            }
        }

        /// Keeps what it is given, and finds it again.
        const KEEPS: &str = r#"#!/bin/sh
here=$(dirname "$0")
printf '%s\n' "$*" >> "$here/argv"
case "$1" in
lookup) if [ -f "$here/held" ]; then cat "$here/held"; exit 0; fi; exit 1 ;;
store) cat > "$here/stdin"; cp "$here/stdin" "$here/held"; exit 0 ;;
esac
exit 64
"#;

        /// No service to reach: what it says without a session bus.
        const NO_SERVICE: &str = r#"#!/bin/sh
here=$(dirname "$0")
printf '%s\n' "$*" >> "$here/argv"
echo 'secret-tool: Cannot autolaunch D-Bus without X11 $DISPLAY' >&2
exit 1
"#;

        /// Keeps another key than the one given, as a writer racing it would.
        const WRITTEN_OVER: &str = r#"#!/bin/sh
here=$(dirname "$0")
printf '%s\n' "$*" >> "$here/argv"
case "$1" in
lookup) if [ -f "$here/held" ]; then cat "$here/held"; exit 0; fi; exit 1 ;;
store) cat > "$here/stdin"; cp "$here/other" "$here/held"; exit 0 ;;
esac
exit 64
"#;

        /// Never answers: a locked keyring nobody unlocks.
        const HANGS: &str = "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$(dirname \"$0\")/argv\"\nexec sleep 30\n";

        /// Keeps what it is given, slowly: a keyring that asks to be
        /// unlocked first, and is.
        const SLOW_KEEPS: &str = r#"#!/bin/sh
here=$(dirname "$0")
printf '%s\n' "$*" >> "$here/argv"
case "$1" in
lookup) if [ -f "$here/held" ]; then cat "$here/held"; exit 0; fi; exit 1 ;;
store) sleep 1; cat > "$here/stdin"; cp "$here/stdin" "$here/held"; exit 0 ;;
esac
exit 64
"#;

        struct Mock {
            dir: PathBuf,
            data: PathBuf,
        }

        impl Mock {
            fn new(name: &str, script: &str) -> Mock {
                let dir = std::env::temp_dir().join(format!("pill-kek-st-{name}-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let data = dir.join("data");
                std::fs::create_dir_all(&data).unwrap();
                // Written by another process, so no file of this one is
                // open for writing on it when it is run ("text file busy").
                let program = dir.join("secret-tool");
                let mut writer = std::process::Command::new("/bin/sh")
                    .args(["-c", "cat > \"$1\" && chmod 700 \"$1\"", "sh"])
                    .arg(&program)
                    .stdin(std::process::Stdio::piped())
                    .spawn()
                    .unwrap();
                std::io::Write::write_all(&mut writer.stdin.take().unwrap(), script.as_bytes()).unwrap();
                assert!(writer.wait().unwrap().success());
                Mock { dir, data }
            }

            fn tool(&self) -> SecretTool {
                SecretTool::new(Ok(self.dir.join("secret-tool")), Ok(()), Duration::from_secs(20))
            }

            fn file(&self, name: &str) -> Option<String> {
                std::fs::read_to_string(self.dir.join(name)).ok()
            }

            fn hold(&self, name: &str, key: &Kek) {
                std::fs::write(self.dir.join(name), key.to_hex()).unwrap();
            }

            fn master(&self) -> PathBuf {
                self.data.join(MASTER_FILE)
            }
        }

        impl Drop for Mock {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }

        /// Resolves as an opener does: under the folder's lock.
        fn resolve(data: &Path, may_make: bool, tool: &SecretTool, setting: Option<&str>) -> Result<Kek, String> {
            let held = KeyLock::take(data).unwrap();
            resolve_in(data, may_make, None, Some(tool), setting, &held)
        }

        /// Keeps a key straight in the store, under the folder's lock.
        fn keep(tool: &SecretTool, data: &Path, key: &Kek) -> Result<Kek, String> {
            tool.store(data, key, &KeyLock::take(data).unwrap())
        }

        fn calls(mock: &Mock, verb: &str) -> usize {
            mock.file("argv").unwrap_or_default().lines().filter(|line| line.starts_with(verb)).count()
        }

        #[test]
        fn a_new_key_is_kept_on_standard_input_and_found_again() {
            let mock = Mock::new("roundtrip", KEEPS);
            let tool = mock.tool();
            assert!(tool.read(&mock.data).unwrap().is_none());
            let key = Kek::random().unwrap();
            assert_eq!(keep(&tool, &mock.data, &key).unwrap().to_hex(), key.to_hex());
            assert_eq!(tool.read(&mock.data).unwrap().unwrap().to_hex(), key.to_hex());
            // The key went in on standard input, and on no command line.
            assert_eq!(mock.file("stdin").unwrap(), key.to_hex());
            let argv = mock.file("argv").unwrap();
            assert!(!argv.contains(&key.to_hex()), "{argv}");
            let account = format!("pill-hub:{}", os_store::folder(&mock.data));
            assert!(argv.contains(&format!("store --label=Pill Hub Master Key service pill-hub-master-key account {account}")), "{argv}");
            assert!(argv.contains(&format!("lookup service pill-hub-master-key account {account}")), "{argv}");
            // The lock is let go: taken again at once.
            drop(KeyLock::take(&mock.data).unwrap());
        }

        #[test]
        fn a_key_the_service_holds_is_never_written_over() {
            let mock = Mock::new("held", KEEPS);
            let first = Kek::random().unwrap();
            mock.hold("held", &first);
            let second = Kek::random().unwrap();
            assert_eq!(keep(&mock.tool(), &mock.data, &second).unwrap().to_hex(), first.to_hex());
            assert_eq!(mock.file("held").unwrap(), first.to_hex());
            assert!(!mock.file("argv").unwrap().contains("store"), "it was asked to keep a key over one it holds");
        }

        #[test]
        fn a_key_written_in_by_another_is_the_one_returned() {
            let mock = Mock::new("over", WRITTEN_OVER);
            let other = Kek::random().unwrap();
            mock.hold("other", &other);
            let mine = Kek::random().unwrap();
            assert_eq!(keep(&mock.tool(), &mock.data, &mine).unwrap().to_hex(), other.to_hex());
        }

        #[test]
        fn hubs_opening_one_folder_at_once_get_one_key() {
            let mock = Mock::new("together", KEEPS);
            let keys: Vec<String> = std::thread::scope(|scope| {
                let opened: Vec<_> = (0..4).map(|_| scope.spawn(|| resolve(&mock.data, true, &mock.tool(), Some("1")).unwrap().to_hex())).collect();
                opened.into_iter().map(|one| one.join().unwrap()).collect()
            });
            assert!(keys.iter().all(|key| *key == keys[0]), "{keys:?}");
            assert_eq!(mock.file("held").unwrap(), keys[0]);
            assert!(!mock.master().exists());
        }

        #[test]
        fn a_key_is_found_in_the_service_and_never_made_twice() {
            let mock = Mock::new("resolve", KEEPS);
            // PILL_KEYCHAIN=1 asks it even for a test's folder.
            let made = resolve(&mock.data, true, &mock.tool(), Some("1")).unwrap();
            assert!(!mock.master().exists(), "a key the service kept is not written to a file too");
            // Sealed now: found, not made.
            assert_eq!(resolve(&mock.data, false, &mock.tool(), Some("1")).unwrap().to_hex(), made.to_hex());
            assert_eq!(resolve(&mock.data, true, &mock.tool(), Some("1")).unwrap().to_hex(), made.to_hex());
        }

        #[test]
        fn pill_keychain_0_never_asks_the_service() {
            let mock = Mock::new("off", KEEPS);
            let made = resolve(&mock.data, true, &mock.tool(), Some("0")).unwrap();
            assert_eq!(read_file(&mock.master()).unwrap().to_hex(), made.to_hex());
            assert!(mock.file("argv").is_none(), "asked: {:?}", mock.file("argv"));
        }

        #[test]
        fn a_tests_folder_never_asks_the_service_unless_told_to() {
            let mock = Mock::new("default", KEEPS);
            resolve(&mock.data, true, &mock.tool(), None).unwrap();
            assert!(mock.master().exists());
            assert!(mock.file("argv").is_none(), "asked: {:?}", mock.file("argv"));
        }

        #[test]
        fn a_key_file_comes_before_the_service() {
            let mock = Mock::new("filefirst", KEEPS);
            let on_disk = Kek::random().unwrap();
            write_file(&mock.master(), &on_disk).unwrap();
            mock.hold("held", &Kek::random().unwrap());
            assert_eq!(resolve(&mock.data, false, &mock.tool(), Some("1")).unwrap().to_hex(), on_disk.to_hex());
            assert!(mock.file("argv").is_none());
        }

        #[cfg(unix)]
        fn mode(path: &Path) -> u32 {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777
        }

        #[test]
        fn no_service_keeps_a_new_key_in_a_file_only_its_owner_reads() {
            let mock = Mock::new("noservice", NO_SERVICE);
            let made = resolve(&mock.data, true, &mock.tool(), Some("1")).unwrap();
            assert_eq!(read_file(&mock.master()).unwrap().to_hex(), made.to_hex());
            assert_eq!(mode(&mock.master()), 0o400);
            // And the next start finds it there, without asking again.
            std::fs::remove_file(mock.dir.join("argv")).unwrap();
            assert_eq!(resolve(&mock.data, false, &mock.tool(), Some("1")).unwrap().to_hex(), made.to_hex());
            assert!(mock.file("argv").is_none());
        }

        #[test]
        fn no_secret_tool_or_no_bus_keeps_a_new_key_in_a_file() {
            let mock = Mock::new("missing", KEEPS);
            let missing = SecretTool::new(Err("secret-tool is not installed (libsecret-tools)".into()), Ok(()), Duration::from_secs(5));
            let made = resolve(&mock.data, true, &missing, Some("1")).unwrap();
            assert_eq!(read_file(&mock.master()).unwrap().to_hex(), made.to_hex());

            let mock = Mock::new("nobus", KEEPS);
            let headless = SecretTool { bus: crate::keys::os_store::session_bus(None, None), ..mock.tool() };
            let made = resolve(&mock.data, true, &headless, Some("1")).unwrap();
            assert_eq!(read_file(&mock.master()).unwrap().to_hex(), made.to_hex());
            assert!(mock.file("argv").is_none(), "run without a bus");
        }

        #[test]
        fn a_sealed_file_with_no_service_says_why_and_makes_nothing() {
            let mock = Mock::new("sealed", NO_SERVICE);
            let refused = resolve(&mock.data, false, &mock.tool(), Some("1")).unwrap_err();
            assert!(refused.contains("could not be read from the Secret Service"), "{refused}");
            assert!(refused.contains("Cannot autolaunch D-Bus"), "{refused}");
            assert!(refused.contains("PILL_MASTER_KEY_HEX") && refused.contains(MASTER_FILE), "{refused}");
            assert!(!mock.master().exists());

            let headless = SecretTool { bus: crate::keys::os_store::session_bus(None, None), ..mock.tool() };
            let refused = resolve(&mock.data, false, &headless, Some("1")).unwrap_err();
            assert!(refused.contains("DBUS_SESSION_BUS_ADDRESS"), "{refused}");
            assert!(!mock.master().exists());
        }

        #[test]
        fn a_sealed_file_with_nothing_in_the_service_says_where_to_look() {
            let mock = Mock::new("nothing", KEEPS);
            let refused = resolve(&mock.data, false, &mock.tool(), Some("1")).unwrap_err();
            assert!(refused.contains("no master key was found"), "{refused}");
            assert!(refused.contains("Secret Service (secret-tool) as service `pill-hub-master-key`"), "{refused}");
            assert!(!mock.master().exists());
        }

        #[test]
        fn a_service_that_never_answers_is_given_up_on() {
            let mock = Mock::new("hangs", HANGS);
            let tool = SecretTool { timeout: Duration::from_millis(300), ..mock.tool() };
            let started = std::time::Instant::now();
            let refused = tool.read(&mock.data).unwrap_err();
            assert!(refused.contains("no answer"), "{refused}");
            assert!(started.elapsed() < Duration::from_secs(10));
            // Its time spent, it is not asked again.
            let again = tool.read(&mock.data).unwrap_err();
            assert!(again.contains("no answer"), "{again}");
            // None at all where the machine was too busy for it to note its
            // call before it was stopped.
            assert!(calls(&mock, "lookup") <= 1, "{:?}", mock.file("argv"));
        }

        #[test]
        fn a_new_key_waits_out_a_service_that_never_answers_once_then_goes_to_a_file() {
            let mock = Mock::new("hangsonce", HANGS);
            let budget = Duration::from_millis(800);
            let tool = SecretTool { timeout: budget, ..mock.tool() };
            let store = Counted { tool: &tool, reads: Default::default(), stores: Default::default() };
            let held = KeyLock::take(&mock.data).unwrap();
            let started = std::time::Instant::now();
            let made = resolve_in(&mock.data, true, None, Some(&store), Some("1"), &held).unwrap();
            let took = started.elapsed();
            assert_eq!(read_file(&mock.master()).unwrap().to_hex(), made.to_hex());
            // One wait, not one for the read and one more to keep it: the
            // store is not asked to keep a key once it could not be read.
            // Counted, not timed: how long past its budget the wait ends is
            // the machine's load, and so is whether the stand-in got to note
            // its call before it was stopped.
            assert!(took >= budget, "{took:?}");
            assert_eq!((store.reads.get(), store.stores.get()), (1, 0), "asked to read, and to keep");
            assert!(calls(&mock, "lookup") <= 1, "{:?}", mock.file("argv"));
            assert_eq!(calls(&mock, "store"), 0);
        }

        #[test]
        fn a_second_opener_waits_for_a_slow_first_and_gets_its_key() {
            let mock = &Mock::new("slow", SLOW_KEEPS);
            let (first, second) = std::thread::scope(|scope| {
                let first = scope.spawn(|| resolve(&mock.data, true, &mock.tool(), Some("1")).unwrap().to_hex());
                // In while the first is still keeping its key (a second, in
                // the stand-in), well past any wait a lock used to give up on.
                std::thread::sleep(Duration::from_millis(300));
                let started = std::time::Instant::now();
                let second = scope.spawn(move || {
                    let key = resolve(&mock.data, true, &mock.tool(), Some("1")).unwrap().to_hex();
                    (key, started.elapsed())
                });
                (first.join().unwrap(), second.join().unwrap())
            });
            let (second, waited) = second;
            assert_eq!(first, second);
            assert!(waited >= Duration::from_millis(400), "not held up by the first: {waited:?}");
            assert_eq!(calls(mock, "store"), 1, "{:?}", mock.file("argv"));
            assert_eq!(mock.file("held").unwrap(), first);
            assert!(!mock.master().exists());
        }

        #[test]
        fn what_the_service_holds_that_is_no_key_is_refused() {
            let mock = Mock::new("garbage", KEEPS);
            std::fs::write(mock.dir.join("held"), "not a key").unwrap();
            assert!(mock.tool().read(&mock.data).unwrap_err().contains("not a master key"));
        }
    }
}
