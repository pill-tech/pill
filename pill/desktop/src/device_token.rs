//! This computer's own device token, which signs the app's window in to its
//! hub: kept in the system's key store, never in a file while there is one.
//!
//! - macOS: the login keychain, through Security.framework, by this program
//!   itself: the item trusts the program that made it and no other, so
//!   `/usr/bin/security` and whatever else runs as the same user is asked
//!   about first, by macOS, to the person at the screen.
//! - Linux: the Freedesktop Secret Service (GNOME Keyring, KWallet,
//!   KeePassXC), through `secret-tool`.
//! - Windows: the Credential Manager (`CredReadW` / `CredWriteW`).
//!
//! The last two are one store for all of a user's programs: they keep the
//! token from who reads files or backups, not from the user's own programs.
//!
//! One item per data folder, as the hub keeps its master key
//! (`crates/hub/src/keys/os_store.rs`), so two copies of Pill on two folders
//! keep two tokens. The token is never on a command line: `secret-tool` is
//! given it on standard input.
//!
//! An earlier Pill kept it in `<app-data>/device-token`. Found there, it is
//! moved: kept in the store, read back, and only then is the file deleted.
//! A token is written to that file (its owner's alone) only where there is
//! no store at all ([`Fault::Absent`]: no session bus, no `secret-tool`,
//! `PILL_KEYCHAIN=0`), and the log says so. A store that is there and does
//! not take it, locked or refused or giving back another ([`Fault::Refused`]),
//! is no reason to write one: a file that is there already stays, and
//! nothing new is written.

use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

/// Which of this computer's two tokens: each its own item in the store, and
/// its own file where there is none. Nothing done to one touches the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "macos", target_os = "linux", windows, test)), allow(dead_code))]
pub struct Slot {
    /// The item's service (macOS, Linux) or the start of its target (Windows).
    service: &'static str,
    /// The label an item is kept under where the store shows one.
    label: &'static str,
    /// The file the token goes to when no store can keep it (an earlier Pill
    /// kept the hub's here in it).
    file: &'static str,
    /// What the log calls it.
    said: &'static str,
}

/// For the hub on this computer.
pub const LOCAL: Slot = Slot { service: "pill-desktop-device-token", label: "Pill Desktop Device Token", file: "device-token", said: "this computer's device token" };
/// For the device this computer is connected to (`workspace`).
pub const CONNECTED: Slot = Slot { service: "pill-desktop-connected-token", label: "Pill Desktop Connected Token", file: "connected-token", said: "this computer's sign-in to the other device" };

/// What is kept in a store before this computer is paired, to see that it
/// can be ([`ready`]): no device's token, and read as none.
const UNPAIRED: &str = "unpaired";

/// A device's token, wiped from memory once it is let go.
pub type Token = Zeroizing<String>;

/// Why a store gave nothing, or kept nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// There is no store on this computer, or none that can be reached.
    Absent(String),
    /// There is one, and it did not do it: locked, denied, no answer, or it
    /// gave back something else.
    Refused(String),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Fault::Absent(why) | Fault::Refused(why)) = self;
        f.write_str(why)
    }
}

/// A system store that keeps the device token of a data folder.
pub trait TokenStore {
    /// What it is called, in the log.
    fn name(&self) -> &'static str;
    /// The token it holds for `data`; None when it holds none.
    fn read(&self, data: &Path) -> Result<Option<Token>, Fault>;
    /// Keeps `token` for `data`, over any it held.
    fn store(&self, data: &Path, token: &str) -> Result<(), Fault>;
    /// Lets go of the token it holds for `data`; fine when it holds none.
    fn delete(&self, data: &Path) -> Result<(), Fault>;
}

/// The store of this OS; None where there is none, or it is turned off for
/// this folder ([`chosen`]).
pub fn native(data: &Path, slot: Slot) -> Option<Box<dyn TokenStore>> {
    if !chosen(std::env::var("PILL_KEYCHAIN").ok().as_deref(), is_temporary(data)) {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        Some(Box::new(macos::LoginKeychain(slot)))
    }
    #[cfg(target_os = "linux")]
    {
        Some(Box::new(SecretTool::from_env(slot)))
    }
    #[cfg(windows)]
    {
        Some(Box::new(windows::CredentialManager(slot)))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = slot;
        None
    }
}

/// Whether the store is asked, given `PILL_KEYCHAIN`, as the hub reads it:
/// off with `0`, `off`, `false` or `no`; on with `1`, `on`, `true` or `yes`;
/// else on unless the folder is a test's, in the temporary directory.
fn chosen(setting: Option<&str>, temporary: bool) -> bool {
    match setting.map(str::trim) {
        Some("0" | "off" | "false" | "no") => false,
        Some("1" | "on" | "true" | "yes") => true,
        _ => !temporary,
    }
}

fn is_temporary(data: &Path) -> bool {
    let data = std::fs::canonicalize(data).unwrap_or_else(|_| data.to_path_buf());
    let temp = std::env::temp_dir();
    let mut roots = vec![std::fs::canonicalize(&temp).unwrap_or_else(|_| temp.clone()), temp];
    if cfg!(unix) {
        roots.extend(["/tmp", "/private/tmp", "/var/folders", "/private/var/folders"].map(PathBuf::from));
    }
    roots.iter().any(|root| data.starts_with(root))
}

/// The data folder as the item is named after it: its canonical path, on
/// Windows without the `\\?\` that making it canonical puts before a drive.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux", windows, test)), allow(dead_code))]
fn folder(data: &Path) -> String {
    let shown = std::fs::canonicalize(data).unwrap_or_else(|_| data.to_path_buf()).display().to_string();
    if !cfg!(windows) {
        return shown;
    }
    match shown.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => shown.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(shown),
    }
}

/// The item's account, on macOS and Linux: the data folder.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux", all(unix, test))), allow(dead_code))]
fn account(data: &Path) -> Result<String, Fault> {
    let account = format!("pill-desktop:{}", folder(data));
    if account.contains(char::is_control) {
        return Err(Fault::Refused("the data folder's path cannot name an item".into()));
    }
    Ok(account)
}

/// Whether `text` can be a device's token: letters and digits alone (the
/// hub's are 64 of hex), so it needs no quoting where it is written.
fn is_token(text: &str) -> bool {
    !text.is_empty() && text.len() <= 512 && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// What a launch found.
#[derive(Debug, PartialEq, Eq)]
pub struct Kept {
    /// The token, or None when this computer is not paired yet, as far as
    /// can be told.
    pub token: Option<Token>,
    /// Why the store there is could not be read: a token may be in it all
    /// the same.
    pub unread: Option<String>,
}

/// The token kept for `data`. One in a file (an earlier Pill's, or one kept
/// where there was no store) is the newest there is, and is moved into the
/// store. `say` writes a line to the log: never a token.
pub fn find(data: &Path, slot: Slot, store: Option<&dyn TokenStore>, say: &dyn Fn(&str)) -> Kept {
    let (file, said) = (data.join(slot.file), slot.said);
    let text = std::fs::read_to_string(&file).ok().map(Zeroizing::new);
    let in_file = text.map(|text| Zeroizing::new(text.trim().to_owned())).filter(|text| !text.is_empty());
    match (in_file, store) {
        (Some(token), Some(store)) => {
            match keep_in(store, data, &token) {
                Ok(()) => drop_file(data, slot, say),
                Err(why) => {
                    // The only copy there is: it stays, its owner's alone.
                    owner_only(&file, say);
                    say(&format!("{said} stays in {}, a file of its owner's alone, until the {} can keep it: {why}", file.display(), store.name()));
                }
            }
            Kept { token: Some(token), unread: None }
        }
        (Some(token), None) => Kept { token: Some(token), unread: None },
        (None, Some(store)) => match store.read(data) {
            Ok(token) => Kept { token: token.filter(|token| token.as_str() != UNPAIRED), unread: None },
            Err(why) => {
                say(&format!("{said} could not be read from the {}: {why}", store.name()));
                let unread = matches!(why, Fault::Refused(_)).then(|| format!("the {} could not be read: {why}", store.name()));
                Kept { token: None, unread }
            }
        },
        (None, None) => Kept { token: None, unread: None },
    }
}

/// Whether a token made now could be kept for `data`, tried before one is:
/// the hub pairs this computer from here only once, so one that could not
/// be kept would leave the next launch with no way in. Fine where there is
/// no store: it goes to the file.
pub fn ready(data: &Path, store: Option<&dyn TokenStore>) -> Result<(), String> {
    let Some(store) = store else { return Ok(()) };
    match keep_in(store, data, UNPAIRED) {
        Ok(()) | Err(Fault::Absent(_)) => Ok(()),
        Err(Fault::Refused(why)) => Err(format!("the {} does not keep it: {why}", store.name())),
    }
}

/// Keeps a new token for `data`: in the store, or, where there is none, in
/// the file only its owner may read, saying so. One the store there is
/// refused is kept nowhere.
pub fn keep(data: &Path, slot: Slot, store: Option<&dyn TokenStore>, token: &str, say: &dyn Fn(&str)) -> Result<(), String> {
    let file = data.join(slot.file);
    let none = match store.map(|store| (store.name(), keep_in(store, data, token))) {
        Some((_, Ok(()))) => {
            // Any older one in a file is this one's no longer.
            drop_file(data, slot, say);
            return Ok(());
        }
        Some((name, Err(Fault::Refused(why)))) => return Err(format!("the {name} does not keep it: {why}")),
        Some((name, Err(Fault::Absent(why)))) => format!("there is no {name} here: {why}"),
        None => "no system key store is used here".into(),
    };
    say(&format!("{} is kept in {}, a file of its owner's alone: {none}", slot.said, file.display()));
    crate::hub::write_secret(&file, token)
}

/// Lets go of the token kept for `data`, in the store and in the file. Err:
/// the store there is did not let go of it.
pub fn forget(data: &Path, slot: Slot, store: Option<&dyn TokenStore>, say: &dyn Fn(&str)) -> Result<(), String> {
    drop_file(data, slot, say);
    match store.map(|store| (store.name(), store.delete(data))) {
        Some((name, Err(Fault::Refused(why)))) => Err(format!("the {name} still holds {}: {why}", slot.said)),
        _ => Ok(()),
    }
}

/// Kept in `store` and read back the same, or why not.
fn keep_in(store: &dyn TokenStore, data: &Path, token: &str) -> Result<(), Fault> {
    if !is_token(token) {
        return Err(Fault::Refused("it is not a device token".into()));
    }
    store.store(data, token)?;
    match store.read(data)? {
        Some(back) if back.as_str() == token => Ok(()),
        Some(_) => Err(Fault::Refused("it gave another token back".into())),
        None => Err(Fault::Refused("it did not give the token back".into())),
    }
}

/// `file` readable by its owner alone, whatever wrote it.
#[cfg(unix)]
fn owner_only(file: &Path, say: &dyn Fn(&str)) {
    use std::os::unix::fs::PermissionsExt;
    if let Err(err) = std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600)) {
        say(&format!("{} could not be made its owner's alone: {err}", file.display()));
    }
}

/// On Windows it is so from its first moment (`hub::write_secret`).
#[cfg(not(unix))]
fn owner_only(_file: &Path, _say: &dyn Fn(&str)) {}

/// The file gone, and what a write cut off may have left beside it.
fn drop_file(data: &Path, slot: Slot, say: &dyn Fn(&str)) {
    for path in [data.join(slot.file), data.join(slot.file).with_extension("tmp")] {
        match std::fs::remove_file(&path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => say(&format!("{} could not be deleted: {err}", path.display())),
            _ => {}
        }
    }
}

/// What `secret-tool` is found and run with: the variables of `this` process
/// as one of the desktop's own programs has them, with nothing of the AppImage
/// this one runs from, less what names or holds the hub's master key.
#[cfg(any(target_os = "linux", all(unix, test)))]
fn tool_env(this: &crate::update::ThisProcess) -> crate::files_native::Env {
    let mut env = crate::files_native::host_env_of(this);
    env.retain(|name, _| name != "PILL_MASTER_KEY_HEX" && name != "PILL_KEY_FILE");
    env
}

/// `ask` done in its turn (`turn`), on a thread of its own, so a store that
/// never answers holds neither the launch nor a caller past `within`. One
/// that ran over keeps its turn until it is done: the next waits for it, and
/// gives up in its own time. One whose caller gave up before its turn came
/// is never done, so nothing is kept or deleted late, behind its back.
#[cfg(any(target_os = "macos", test))]
fn one_at_a_time<T: Send + 'static>(turn: &'static std::sync::Mutex<()>, within: std::time::Duration, ask: impl FnOnce() -> Result<T, Fault> + Send + 'static) -> Result<T, Fault> {
    use std::sync::{mpsc, Arc, Mutex, PoisonError};
    let (send, receive) = mpsc::channel();
    // What is to be done, until its turn takes it or its caller gives up.
    let waiting = Arc::new(Mutex::new(Some(ask)));
    let mine = waiting.clone();
    std::thread::spawn(move || {
        // One that panicked had put back what it changed.
        let _turn = turn.lock().unwrap_or_else(PoisonError::into_inner);
        let ask = mine.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(ask) = ask {
            let _ = send.send(ask());
        }
    });
    receive.recv_timeout(within).unwrap_or_else(|why| {
        waiting.lock().unwrap_or_else(PoisonError::into_inner).take();
        Err(Fault::Refused(match why {
            mpsc::RecvTimeoutError::Timeout => format!("it gave no answer in {} s", within.as_secs()),
            // Its thread ended without a word: it panicked.
            mpsc::RecvTimeoutError::Disconnected => "asking it stopped partway, with no answer".to_owned(),
        }))
    })
}

#[cfg(target_os = "macos")]
mod macos {
    use std::path::Path;
    use std::time::Duration;

    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::{CFData, CFDataRef};
    use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
    use core_foundation::string::{CFString, CFStringRef};
    use zeroize::Zeroizing;

    use super::{account, one_at_a_time, Fault, Slot, Token, TokenStore, LOCAL};

    /// The item's service. For the hub here not [`LOCAL`]'s own, the name a
    /// build that was never released kept it under through
    /// `/usr/bin/security`: an item trusts the program that made it, so one
    /// of that name lets any program read it. It is deleted wherever it is
    /// found, never read or written over.
    fn ours(slot: Slot) -> &'static str {
        if slot == LOCAL {
            "pill-desktop-device-token.app"
        } else {
            slot.service
        }
    }
    /// How long the keychain may take to answer. It asks nobody anything
    /// ([`unasked`]), so it answers at once unless something is wrong.
    const ANSWERS_IN: Duration = Duration::from_secs(20);

    const SUCCESS: i32 = 0;
    const NOT_AVAILABLE: i32 = -25291;
    const AUTH_FAILED: i32 = -25293;
    const NO_SUCH_KEYCHAIN: i32 = -25294;
    const ITEM_NOT_FOUND: i32 = -25300;
    const NO_DEFAULT_KEYCHAIN: i32 = -25307;
    const INTERACTION_NOT_ALLOWED: i32 = -25308;

    #[link(name = "Security", kind = "framework")]
    extern "C" {
        static kSecClass: CFStringRef;
        static kSecClassGenericPassword: CFStringRef;
        static kSecAttrService: CFStringRef;
        static kSecAttrAccount: CFStringRef;
        static kSecAttrLabel: CFStringRef;
        static kSecValueData: CFStringRef;
        static kSecReturnData: CFStringRef;
        static kSecMatchLimit: CFStringRef;
        static kSecMatchLimitOne: CFStringRef;
        static kSecUseAuthenticationUI: CFStringRef;
        static kSecUseAuthenticationUIFail: CFStringRef;
        fn SecItemAdd(attributes: CFDictionaryRef, result: *mut CFTypeRef) -> i32;
        fn SecItemCopyMatching(query: CFDictionaryRef, result: *mut CFTypeRef) -> i32;
        fn SecItemDelete(query: CFDictionaryRef) -> i32;
        fn SecKeychainGetUserInteractionAllowed(state: *mut u8) -> i32;
        fn SecKeychainSetUserInteractionAllowed(state: u8) -> i32;
    }

    /// One item, looked up by its exact service and account.
    pub struct LoginKeychain(pub Slot);

    /// One of Security.framework's own constants.
    fn named(constant: CFStringRef) -> CFString {
        // SAFETY: a constant string of the framework's, never released; a
        // reference of our own is taken.
        unsafe { CFString::wrap_under_get_rule(constant) }
    }

    /// The item of `service` for `account`, with `more` said of it.
    pub(super) fn item(service: &str, account: &str, more: &[(CFStringRef, CFType)]) -> CFDictionary<CFString, CFType> {
        // SAFETY: reads the framework's constants.
        let (class, password, of, by) = unsafe { (kSecClass, kSecClassGenericPassword, kSecAttrService, kSecAttrAccount) };
        let mut pairs = vec![
            (named(class), named(password).as_CFType()),
            (named(of), CFString::new(service).as_CFType()),
            (named(by), CFString::new(account).as_CFType()),
        ];
        pairs.extend(more.iter().map(|(key, value)| (named(*key), value.clone())));
        CFDictionary::from_CFType_pairs(&pairs)
    }

    /// Why the keychain did not do it, in words where they help.
    fn failed(call: &str, status: i32) -> Fault {
        let why = match status {
            INTERACTION_NOT_ALLOWED | AUTH_FAILED => "it is locked, or does not let this copy of Pill at the item".to_owned(),
            NO_DEFAULT_KEYCHAIN | NO_SUCH_KEYCHAIN | NOT_AVAILABLE => "this user has none".to_owned(),
            status => format!("{call} failed ({status})"),
        };
        match status {
            NO_DEFAULT_KEYCHAIN | NO_SUCH_KEYCHAIN | NOT_AVAILABLE => Fault::Absent(why),
            _ => Fault::Refused(why),
        }
    }

    /// Whether Security.framework may show a dialog, off while this lives and
    /// as it was once dropped, a call that panicked included. The switch is
    /// this whole process's, so it is only made under [`one_at_a_time`]'s
    /// turn: two alive at once would put back each other's.
    struct NoDialog(u8);

    impl NoDialog {
        fn new() -> NoDialog {
            let mut was = 1;
            // SAFETY: a switch of this process's, read into a byte of ours
            // and put back as this is dropped.
            unsafe {
                SecKeychainGetUserInteractionAllowed(&mut was);
                SecKeychainSetUserInteractionAllowed(0);
            }
            NoDialog(was)
        }
    }

    impl Drop for NoDialog {
        fn drop(&mut self) {
            // SAFETY: as above.
            unsafe { SecKeychainSetUserInteractionAllowed(self.0) };
        }
    }

    /// `ask` done with no dialog: what the keychain would ask the person
    /// about (to unlock it, to let this program at an item) fails at once
    /// instead, since a launch has no window yet to explain one.
    pub(super) fn unasked<T: Send + 'static>(ask: impl FnOnce() -> Result<T, Fault> + Send + 'static) -> Result<T, Fault> {
        static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
        one_at_a_time(&TURN, ANSWERS_IN, move || {
            let _no_dialog = NoDialog::new();
            ask()
        })
    }

    /// Said in every call too, beside the process's switch ([`NoDialog`]):
    /// fail rather than ask. Adding and deleting take it as a lookup does
    /// (tried on macOS 27.0.1).
    fn never_asks() -> (CFStringRef, CFType) {
        // SAFETY: reads the framework's constants.
        unsafe { (kSecUseAuthenticationUI, named(kSecUseAuthenticationUIFail).as_CFType()) }
    }

    fn delete(service: &str, account: &str) -> Result<(), Fault> {
        // SAFETY: the dictionary outlives the call.
        match unsafe { SecItemDelete(item(service, account, &[never_asks()]).as_concrete_TypeRef()) } {
            SUCCESS | ITEM_NOT_FOUND => Ok(()),
            status => Err(failed("SecItemDelete", status)),
        }
    }

    impl TokenStore for LoginKeychain {
        fn name(&self) -> &'static str {
            "login keychain"
        }

        fn read(&self, data: &Path) -> Result<Option<Token>, Fault> {
            let (account, slot) = (account(data)?, self.0);
            unasked(move || {
                if slot == LOCAL {
                    let _ = delete(slot.service, &account);
                }
                // SAFETY: reads the framework's constants.
                let (gives, limit, one) = unsafe { (kSecReturnData, kSecMatchLimit, kSecMatchLimitOne) };
                let query = item(ours(slot), &account, &[(gives, CFBoolean::true_value().as_CFType()), (limit, named(one).as_CFType()), never_asks()]);
                let mut found: CFTypeRef = std::ptr::null();
                // SAFETY: the query outlives the call; on success `found` is
                // ours to release.
                match unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut found) } {
                    SUCCESS if !found.is_null() => {
                        // SAFETY: `kSecReturnData` alone gives the item's
                        // data, a CFData, released as this one is dropped.
                        let bytes = unsafe { CFData::wrap_under_create_rule(found as CFDataRef) };
                        super::token_of(&Zeroizing::new(bytes.bytes().to_vec()))
                    }
                    SUCCESS | ITEM_NOT_FOUND => Ok(None),
                    status => Err(failed("SecItemCopyMatching", status)),
                }
            })
        }

        /// Any that is there is deleted and a new one made, never written
        /// over: an item keeps the trust it was made with, so one another
        /// program made would go on letting that program read it. Made with
        /// no access named, it trusts the program that makes it, alone.
        fn store(&self, data: &Path, token: &str) -> Result<(), Fault> {
            let (account, slot, token) = (account(data)?, self.0, Zeroizing::new(token.to_owned()));
            unasked(move || {
                delete(ours(slot), &account)?;
                // SAFETY: reads the framework's constants.
                let (label, value) = unsafe { (kSecAttrLabel, kSecValueData) };
                let new = item(ours(slot), &account, &[(label, CFString::new(slot.label).as_CFType()), (value, CFData::from_buffer(token.as_bytes()).as_CFType()), never_asks()]);
                // SAFETY: the dictionary outlives the call; nothing is asked
                // back.
                match unsafe { SecItemAdd(new.as_concrete_TypeRef(), std::ptr::null_mut()) } {
                    SUCCESS => Ok(()),
                    status => Err(failed("SecItemAdd", status)),
                }
            })
        }

        fn delete(&self, data: &Path) -> Result<(), Fault> {
            let (account, slot) = (account(data)?, self.0);
            unasked(move || delete(ours(slot), &account))
        }
    }

    /// For the test below: whom the item kept for `data` lets read it, as
    /// the keychain lists them, by each program's own bytes there (its path
    /// among them); None when it lets any.
    #[cfg(test)]
    pub(super) fn trusted(data: &Path) -> Result<Option<Vec<Vec<u8>>>, Fault> {
        use core_foundation::array::{CFArray, CFArrayRef};
        #[link(name = "Security", kind = "framework")]
        extern "C" {
            static kSecReturnRef: CFStringRef;
            static kSecACLAuthorizationDecrypt: CFStringRef;
            fn SecKeychainItemCopyAccess(item: CFTypeRef, access: *mut CFTypeRef) -> i32;
            fn SecAccessCopyMatchingACLList(access: CFTypeRef, authorization: CFTypeRef) -> CFArrayRef;
            fn SecACLCopyContents(acl: CFTypeRef, programs: *mut CFArrayRef, description: *mut CFStringRef, prompt: *mut u16) -> i32;
            fn SecTrustedApplicationCopyData(program: CFTypeRef, data: *mut CFDataRef) -> i32;
        }
        let account = account(data)?;
        unasked(move || {
            let (mut found, mut access): (CFTypeRef, CFTypeRef) = (std::ptr::null(), std::ptr::null());
            let mut programs = Vec::new();
            // SAFETY: every argument is a live object of the type its call
            // takes, and what each gives back is released once, as dropped.
            unsafe {
                let query = item(ours(LOCAL), &account, &[(kSecReturnRef, CFBoolean::true_value().as_CFType())]);
                let status = SecItemCopyMatching(query.as_concrete_TypeRef(), &mut found);
                if status != SUCCESS || found.is_null() {
                    return Err(failed("SecItemCopyMatching", status));
                }
                let kept = CFType::wrap_under_create_rule(found);
                let status = SecKeychainItemCopyAccess(kept.as_CFTypeRef(), &mut access);
                if status != SUCCESS || access.is_null() {
                    return Err(failed("SecKeychainItemCopyAccess", status));
                }
                let access = CFType::wrap_under_create_rule(access);
                let lists = SecAccessCopyMatchingACLList(access.as_CFTypeRef(), kSecACLAuthorizationDecrypt as CFTypeRef);
                assert!(!lists.is_null(), "an item says who may read it");
                for list in CFArray::<CFType>::wrap_under_create_rule(lists).iter() {
                    let (mut trusts, mut description, mut prompt): (CFArrayRef, CFStringRef, u16) = (std::ptr::null(), std::ptr::null(), 0);
                    let status = SecACLCopyContents(list.as_CFTypeRef(), &mut trusts, &mut description, &mut prompt);
                    if status != SUCCESS {
                        return Err(failed("SecACLCopyContents", status));
                    }
                    if !description.is_null() {
                        drop(CFString::wrap_under_create_rule(description));
                    }
                    if trusts.is_null() {
                        return Ok(None);
                    }
                    for program in CFArray::<CFType>::wrap_under_create_rule(trusts).iter() {
                        let mut bytes: CFDataRef = std::ptr::null();
                        let status = SecTrustedApplicationCopyData(program.as_CFTypeRef(), &mut bytes);
                        if status != SUCCESS || bytes.is_null() {
                            return Err(failed("SecTrustedApplicationCopyData", status));
                        }
                        programs.push(CFData::wrap_under_create_rule(bytes).bytes().to_vec());
                    }
                }
            }
            Ok(Some(programs))
        })
    }

    /// For the test below: what it kept, gone.
    #[cfg(test)]
    pub(super) fn forget(data: &Path) {
        if let Ok(account) = account(data) {
            let _ = unasked(move || delete(ours(LOCAL), &account));
        }
    }
}

/// The token in what a store gave back.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux", windows, test)), allow(dead_code))]
fn token_of(bytes: &[u8]) -> Result<Option<Token>, Fault> {
    match std::str::from_utf8(bytes).map(str::trim) {
        Ok(text) if is_token(text) => Ok(Some(Zeroizing::new(text.to_owned()))),
        _ => Err(Fault::Refused("its item is not a device token".into())),
    }
}

/// How a run of `secret-tool` ended: its exit code, its output and its errors.
#[cfg(any(target_os = "linux", all(unix, test)))]
type Ran = (Option<i32>, Zeroizing<Vec<u8>>, String);

/// The Freedesktop Secret Service, through `secret-tool` (libsecret's own
/// command line tool): `lookup` to read, `store` with the token on its
/// standard input to keep, over any it held. A keyring can be locked with
/// nobody there to unlock it, so all its calls share `timeout`.
#[cfg(any(target_os = "linux", all(unix, test)))]
pub struct SecretTool {
    slot: Slot,
    /// The program, or why the service cannot be reached.
    program: Result<PathBuf, String>,
    /// All it is run with ([`tool_env`]).
    env: crate::files_native::Env,
    timeout: std::time::Duration,
    /// When that time is up, from its first call.
    deadline: std::cell::Cell<Option<std::time::Instant>>,
}

#[cfg(any(target_os = "linux", all(unix, test)))]
impl SecretTool {
    fn new(slot: Slot, program: Result<PathBuf, String>, env: crate::files_native::Env, timeout: std::time::Duration) -> SecretTool {
        SecretTool { slot, program, env, timeout, deadline: std::cell::Cell::new(None) }
    }

    /// The desktop's own `secret-tool`, as this process's variables have it.
    #[cfg(target_os = "linux")]
    fn from_env(slot: Slot) -> SecretTool {
        SecretTool::from_process(slot, &crate::update::ThisProcess::now())
    }

    /// `secret-tool` in a folder named by an absolute `PATH` entry of `this`,
    /// never one of the mount it runs from, where there is a
    /// session bus to reach the service on: the address the session gave, or
    /// the user bus at `$XDG_RUNTIME_DIR/bus`.
    #[cfg(target_os = "linux")]
    fn from_process(slot: Slot, this: &crate::update::ThisProcess) -> SecretTool {
        let env = tool_env(this);
        let set = |name: &str| env.get(std::ffi::OsStr::new(name)).filter(|value| !value.is_empty());
        let bus = set("DBUS_SESSION_BUS_ADDRESS").is_some() || set("XDG_RUNTIME_DIR").is_some_and(|dir| Path::new(dir).join("bus").exists());
        let program = match bus {
            false => Err("no session bus to reach it on (DBUS_SESSION_BUS_ADDRESS is not set)".to_owned()),
            true => crate::files_native::find_in(&env, "secret-tool").ok_or_else(|| "secret-tool is not installed (package libsecret-tools, or libsecret)".to_owned()),
        };
        // Time to unlock a keyring when asked.
        SecretTool::new(slot, program, env, std::time::Duration::from_secs(30))
    }

    /// Runs it with `args`, `input` on its standard input, and stops it when
    /// the time is up: its exit code, its output and its errors.
    fn run(&self, args: &[&str], input: Option<&str>) -> Result<Ran, Fault> {
        use std::io::{Read, Write};
        use std::process::Stdio;
        use std::time::{Duration, Instant};
        let refused = |err: std::io::Error| Fault::Refused(format!("secret-tool: {err}"));
        let path = self.program.clone().map_err(Fault::Absent)?;
        let deadline = self.deadline.get().unwrap_or_else(|| Instant::now() + self.timeout);
        self.deadline.set(Some(deadline));
        let late = || Fault::Refused(format!("secret-tool gave no answer in {} s (is the keyring locked?)", self.timeout.as_secs()));
        if Instant::now() >= deadline {
            return Err(late());
        }
        let mut child = crate::files_native::host_command(&path, &self.env)
            .args(args)
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(refused)?;
        // Small enough for a pipe to hold whole, so nothing waits on it. One
        // that ended without reading it says why by its exit.
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            let _ = stdin.write_all(input.as_bytes());
        }
        // Read on threads of their own: a program it started may keep them
        // open after it ended.
        fn drain(from: Option<impl Read + Send + 'static>) -> std::sync::mpsc::Receiver<Vec<u8>> {
            let (send, receive) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                if let Some(from) = from {
                    let _ = from.take(4000).read_to_end(&mut buf);
                }
                let _ = send.send(buf);
            });
            receive
        }
        let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
        let status = loop {
            match child.try_wait().map_err(refused)? {
                Some(status) => break status,
                None if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(late());
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        let read = |from: std::sync::mpsc::Receiver<Vec<u8>>| from.recv_timeout(Duration::from_secs(2)).map_err(|_| Fault::Refused("secret-tool ended, but a program it started kept its output open".into()));
        let (out, err) = (Zeroizing::new(read(out)?), read(err)?);
        Ok((status.code(), out, String::from_utf8_lossy(&err).trim().chars().take(300).collect()))
    }

    /// Why it failed: with no bus to ask on, or nothing on it that keeps
    /// secrets, there is no store here; anything else is one that refused.
    fn failed(code: Option<i32>, err: &str) -> Fault {
        let why = match code {
            _ if !err.is_empty() => format!("secret-tool: {}", err.trim_start_matches("secret-tool: ")),
            Some(code) => format!("secret-tool exited {code}"),
            None => "secret-tool was stopped".into(),
        };
        let none_here = ["Cannot autolaunch D-Bus", "org.freedesktop.secrets was not provided", "org.freedesktop.DBus.Error.ServiceUnknown", "Could not connect: No such file or directory"];
        match none_here.iter().any(|said| err.contains(said)) {
            true => Fault::Absent(why),
            false => Fault::Refused(why),
        }
    }
}

#[cfg(any(target_os = "linux", all(unix, test)))]
impl TokenStore for SecretTool {
    fn name(&self) -> &'static str {
        "Secret Service"
    }

    fn read(&self, data: &Path) -> Result<Option<Token>, Fault> {
        let (code, out, err) = self.run(&["lookup", "service", self.slot.service, "account", &account(data)?], None)?;
        match code {
            Some(0) => token_of(&out),
            // Nothing found: it exits 1 and says nothing. Said with a
            // message, it is an error (no service, a locked keyring).
            Some(1) if err.is_empty() && out.is_empty() => Ok(None),
            code => Err(Self::failed(code, &err)),
        }
    }

    fn store(&self, data: &Path, token: &str) -> Result<(), Fault> {
        let (code, _, err) = self.run(&["store", &format!("--label={}", self.slot.label), "service", self.slot.service, "account", &account(data)?], Some(token))?;
        match code {
            Some(0) => Ok(()),
            code => Err(Self::failed(code, &err)),
        }
    }

    fn delete(&self, data: &Path) -> Result<(), Fault> {
        let (code, _, err) = self.run(&["clear", "service", self.slot.service, "account", &account(data)?], None)?;
        match code {
            Some(0) => Ok(()),
            // None was kept, as `read` hears it.
            Some(1) if err.is_empty() => Ok(()),
            code => Err(Self::failed(code, &err)),
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND, ERROR_NO_SUCH_LOGON_SESSION};
    use windows_sys::Win32::Security::Credentials::{CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC};

    use zeroize::Zeroizing;

    use super::{folder, Fault, Slot, Token, TokenStore};

    /// Why `call` failed. A session that keeps no credentials (a service's,
    /// one signed in to with a key) has no store.
    fn failed(call: &str, error: u32) -> Fault {
        let why = format!("{call} failed (Windows error {error})");
        match error {
            ERROR_NO_SUCH_LOGON_SESSION => Fault::Absent(why),
            _ => Fault::Refused(why),
        }
    }

    /// A generic credential, target `<the slot's service>:<data folder>`,
    /// kept on this machine for this user.
    pub struct CredentialManager(pub Slot);

    fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn target(slot: Slot, data: &Path) -> Vec<u16> {
        wide(&format!("{}:{}", slot.service, folder(data)))
    }

    impl TokenStore for CredentialManager {
        fn name(&self) -> &'static str {
            "Windows Credential Manager"
        }

        fn read(&self, data: &Path) -> Result<Option<Token>, Fault> {
            let target = target(self.0, data);
            let mut credential: *mut CREDENTIALW = null_mut();
            // SAFETY: `target` is NUL-ended; on success `credential` is
            // Windows' own, valid until CredFree.
            if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } == 0 {
                // SAFETY: reads this thread's last error code.
                let error = unsafe { GetLastError() };
                return if error == ERROR_NOT_FOUND { Ok(None) } else { Err(failed("CredReadW", error)) };
            }
            // SAFETY: `credential` is valid until CredFree below; its blob
            // is CredentialBlobSize bytes, copied out before it is freed,
            // once.
            let bytes = unsafe {
                let (blob, size) = ((*credential).CredentialBlob, (*credential).CredentialBlobSize as usize);
                let bytes = if blob.is_null() { Vec::new() } else { std::slice::from_raw_parts(blob, size).to_vec() };
                CredFree(credential as *const c_void);
                Zeroizing::new(bytes)
            };
            super::token_of(&bytes)
        }

        fn store(&self, data: &Path, token: &str) -> Result<(), Fault> {
            let (mut target, mut comment, mut user) = (target(self.0, data), wide(self.0.label), wide("pill-desktop"));
            let mut blob = Zeroizing::new(token.as_bytes().to_vec());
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
                // SAFETY: reads this thread's last error code.
                return Err(failed("CredWriteW", unsafe { GetLastError() }));
            }
            Ok(())
        }

        fn delete(&self, data: &Path) -> Result<(), Fault> {
            let target = target(self.0, data);
            // SAFETY: `target` is NUL-ended and outlives the call.
            if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
                // SAFETY: reads this thread's last error code.
                let error = unsafe { GetLastError() };
                return if error == ERROR_NOT_FOUND { Ok(()) } else { Err(failed("CredDeleteW", error)) };
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;

    use super::*;
    #[cfg(unix)]
    use crate::update::ThisProcess;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const OTHER: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    /// A store in memory, which can be made to refuse or to garble.
    #[derive(Default)]
    struct Memory {
        held: RefCell<HashMap<PathBuf, String>>,
        locked: Cell<bool>,
        garbles: Cell<bool>,
        absent: Cell<bool>,
    }

    impl Memory {
        fn there(&self) -> Result<(), Fault> {
            match (self.absent.get(), self.locked.get()) {
                (true, _) => Err(Fault::Absent("nothing keeps secrets here".into())),
                (_, true) => Err(Fault::Refused("it is locked".into())),
                _ => Ok(()),
            }
        }
    }

    impl TokenStore for Memory {
        fn name(&self) -> &'static str {
            "test store"
        }
        fn read(&self, data: &Path) -> Result<Option<Token>, Fault> {
            self.there()?;
            Ok(self.held.borrow().get(data).cloned().map(Zeroizing::new))
        }
        fn store(&self, data: &Path, token: &str) -> Result<(), Fault> {
            self.there()?;
            let kept = if self.garbles.get() { OTHER } else { token };
            self.held.borrow_mut().insert(data.to_path_buf(), kept.to_owned());
            Ok(())
        }
        fn delete(&self, data: &Path) -> Result<(), Fault> {
            self.there()?;
            self.held.borrow_mut().remove(data);
            Ok(())
        }
    }

    /// What `find` gave, as text.
    fn found(kept: &Kept) -> Option<&str> {
        kept.token.as_ref().map(|token| token.as_str())
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-device-token-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(std::fs::canonicalize(&dir).unwrap())
        }
        fn file(&self) -> PathBuf {
            self.0.join(LOCAL.file)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// What was said, held to never naming a token.
    #[derive(Default)]
    struct Said(RefCell<Vec<String>>);

    impl Said {
        fn say(&self, line: &str) {
            assert!(!line.contains(TOKEN) && !line.contains(OTHER), "a token in the log: {line}");
            self.0.borrow_mut().push(line.to_owned());
        }
        fn lines(&self) -> usize {
            self.0.borrow().len()
        }
    }

    #[test]
    fn a_new_token_goes_to_the_store_alone() {
        let (dir, store, said) = (Scratch::new("new"), Memory::default(), Said::default());
        assert_eq!(find(&dir.0, LOCAL, Some(&store), &|l| said.say(l)), Kept { token: None, unread: None });
        keep(&dir.0, LOCAL, Some(&store), TOKEN, &|l| said.say(l)).unwrap();
        assert!(!dir.file().exists(), "no file is left with it");
        assert_eq!(found(&find(&dir.0, LOCAL, Some(&store), &|l| said.say(l))), Some(TOKEN));
        // Another folder's is its own.
        let other = Scratch::new("new-other");
        assert_eq!(find(&other.0, LOCAL, Some(&store), &|l| said.say(l)).token, None);
        assert_eq!(said.lines(), 0);
    }

    #[test]
    fn an_earlier_pills_file_is_moved_into_the_store_and_deleted() {
        let (dir, store, said) = (Scratch::new("move"), Memory::default(), Said::default());
        std::fs::write(dir.file(), format!("{TOKEN}\n")).unwrap();
        std::fs::write(dir.0.join("device-token.tmp"), TOKEN).unwrap();
        assert_eq!(found(&find(&dir.0, LOCAL, Some(&store), &|l| said.say(l))), Some(TOKEN));
        assert_eq!(store.held.borrow().get(&dir.0).map(String::as_str), Some(TOKEN));
        assert!(!dir.file().exists() && !dir.0.join("device-token.tmp").exists());
        // The next launch reads it from the store.
        assert_eq!(found(&find(&dir.0, LOCAL, Some(&store), &|l| said.say(l))), Some(TOKEN));
    }

    #[test]
    fn a_file_is_newer_than_what_the_store_holds() {
        let (dir, store, said) = (Scratch::new("newer"), Memory::default(), Said::default());
        store.store(&dir.0, OTHER).unwrap();
        std::fs::write(dir.file(), TOKEN).unwrap();
        assert_eq!(found(&find(&dir.0, LOCAL, Some(&store), &|l| said.say(l))), Some(TOKEN));
        assert_eq!(store.held.borrow().get(&dir.0).map(String::as_str), Some(TOKEN));
    }

    #[test]
    fn a_file_is_deleted_only_once_the_store_gave_the_token_back() {
        let (dir, store, said) = (Scratch::new("back"), Memory::default(), Said::default());
        std::fs::write(dir.file(), TOKEN).unwrap();
        // Refused, then kept wrong: the file stays, and is used.
        store.locked.set(true);
        assert_eq!(found(&find(&dir.0, LOCAL, Some(&store), &|l| said.say(l))), Some(TOKEN));
        assert!(dir.file().exists());
        store.locked.set(false);
        store.garbles.set(true);
        assert_eq!(found(&find(&dir.0, LOCAL, Some(&store), &|l| said.say(l))), Some(TOKEN));
        assert!(dir.file().exists());
        assert_eq!(said.lines(), 2, "each said once: {:?}", said.0.borrow());
        // Once it can: moved.
        store.garbles.set(false);
        assert_eq!(found(&find(&dir.0, LOCAL, Some(&store), &|l| said.say(l))), Some(TOKEN));
        assert!(!dir.file().exists());
    }

    #[test]
    fn only_with_no_store_does_a_new_token_go_to_a_file() {
        let said = Said::default();
        let absent = Memory::default();
        absent.absent.set(true);
        for (name, store) in [("none", None), ("absent", Some(&absent as &dyn TokenStore))] {
            let dir = Scratch::new(name);
            let before = said.lines();
            ready(&dir.0, store).unwrap();
            keep(&dir.0, LOCAL, store, TOKEN, &|l| said.say(l)).unwrap();
            assert_eq!(said.lines(), before + 1, "{name}");
            assert_eq!(std::fs::read_to_string(dir.file()).unwrap(), TOKEN);
            #[cfg(unix)]
            assert_eq!(mode(&dir.file()), 0o600);
            assert_eq!(found(&find(&dir.0, LOCAL, store, &|l| said.say(l))), Some(TOKEN));
        }
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// Locked, or giving back another: known before this computer is paired,
    /// and nothing is written to a file all the same.
    #[test]
    fn a_store_that_refuses_a_token_leaves_none_in_a_file() {
        for (name, garbles) in [("locked", false), ("garbles", true)] {
            let (dir, store, said) = (Scratch::new(name), Memory::default(), Said::default());
            store.locked.set(!garbles);
            store.garbles.set(garbles);
            assert!(ready(&dir.0, Some(&store)).is_err(), "{name}");
            assert!(keep(&dir.0, LOCAL, Some(&store), TOKEN, &|l| said.say(l)).is_err(), "{name}");
            assert!(!dir.file().exists() && !dir.0.join("device-token.tmp").exists(), "{name}");
        }
    }

    #[test]
    fn what_tries_a_store_is_never_read_as_a_token() {
        let (dir, store, said) = (Scratch::new("tried"), Memory::default(), Said::default());
        ready(&dir.0, Some(&store)).unwrap();
        assert_eq!(find(&dir.0, LOCAL, Some(&store), &|l| said.say(l)), Kept { token: None, unread: None });
        keep(&dir.0, LOCAL, Some(&store), TOKEN, &|l| said.say(l)).unwrap();
        assert_eq!(found(&find(&dir.0, LOCAL, Some(&store), &|l| said.say(l))), Some(TOKEN));
    }

    /// The only copy there is, from an earlier Pill, whatever mode it had.
    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_moved_is_made_its_owners_alone() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, store, said) = (Scratch::new("tighten"), Memory::default(), Said::default());
        std::fs::write(dir.file(), TOKEN).unwrap();
        std::fs::set_permissions(dir.file(), std::fs::Permissions::from_mode(0o644)).unwrap();
        store.locked.set(true);
        assert_eq!(found(&find(&dir.0, LOCAL, Some(&store), &|l| said.say(l))), Some(TOKEN));
        assert_eq!((std::fs::read_to_string(dir.file()).unwrap().as_str(), mode(&dir.file())), (TOKEN, 0o600));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_with_a_control_character_in_its_name_names_no_item() {
        assert!(account(Path::new("/data/pill\u{7}")).is_err() && account(Path::new("/data/a\nb")).is_err());
        assert_eq!(account(Path::new("/no such folder/a \"b\"")).unwrap(), "pill-desktop:/no such folder/a \"b\"");
    }

    #[test]
    fn a_store_that_cannot_be_read_is_not_an_empty_one() {
        let (dir, store, said) = (Scratch::new("unread"), Memory::default(), Said::default());
        store.locked.set(true);
        let kept = find(&dir.0, LOCAL, Some(&store), &|l| said.say(l));
        assert_eq!(found(&kept), None);
        assert!(kept.unread.unwrap().contains("it is locked"));
        // One that is not there is: this computer is paired as with none.
        store.absent.set(true);
        assert_eq!(find(&dir.0, LOCAL, Some(&store), &|l| said.say(l)), Kept { token: None, unread: None });
    }

    #[test]
    fn only_letters_and_digits_are_a_token() {
        assert!(is_token(TOKEN));
        for not in ["", "a\"b", "a b", "a\nb", "a\\b", &"a".repeat(513)] {
            assert!(!is_token(not), "{not:?}");
            assert!(keep_in(&Memory::default(), Path::new("/data"), not).is_err());
        }
        assert_eq!(token_of(format!("{TOKEN}\n").as_bytes()).unwrap().as_ref().map(|token| token.as_str()), Some(TOKEN));
        assert!(token_of(&[0xff, 0xfe]).is_err() && token_of(b"").is_err());
    }

    #[test]
    fn the_store_is_asked_as_the_hub_asks_it() {
        assert!(chosen(None, false) && !chosen(None, true), "never for a test's folder");
        for off in ["0", "off", "false", "no", " 0 "] {
            assert!(!chosen(Some(off), false), "{off}");
        }
        for on in ["1", "on", "true", "yes"] {
            assert!(chosen(Some(on), true), "{on}");
        }
        assert!(is_temporary(&Scratch::new("temporary").0));
    }

    /// A stand-in `secret-tool`: one file per account, and a log of what it
    /// was run with.
    #[cfg(unix)]
    fn stand_in(dir: &Path, body: &str) -> SecretTool {
        let path = dir.join("secret-tool");
        crate::test_programs::write_program(&path, &format!("#!/bin/sh\nd='{}'\nprintf '%s\\n' \"$*\" >>\"$d/args\"\n{body}\n", dir.display()));
        SecretTool::new(LOCAL, Ok(path), tool_env(&ThisProcess::now()), std::time::Duration::from_secs(5))
    }

    #[cfg(unix)]
    #[test]
    fn secret_tool_is_given_the_token_on_its_input_never_as_an_argument() {
        let (dir, said) = (Scratch::new("tool"), Said::default());
        let tool = stand_in(&dir.0, "case \"$1\" in store) cat >\"$d/kept\" ;; lookup) [ -f \"$d/kept\" ] || exit 1; cat \"$d/kept\" ;; esac");
        assert_eq!(tool.read(&dir.0).unwrap(), None, "exit 1 with nothing said: none kept");
        keep(&dir.0, LOCAL, Some(&tool), TOKEN, &|l| said.say(l)).unwrap();
        assert_eq!(tool.read(&dir.0).unwrap().as_ref().map(|token| token.as_str()), Some(TOKEN));
        let args = std::fs::read_to_string(dir.0.join("args")).unwrap();
        assert!(!args.contains(TOKEN), "{args}");
        let account = format!("service {} account pill-desktop:{}", LOCAL.service, dir.0.display());
        assert!(args.lines().count() >= 3 && args.lines().all(|line| line.ends_with(&account)), "{args}");
        assert!(!dir.file().exists());
    }

    /// Pill in its AppImage: the desktop's own `secret-tool` is run, with none
    /// of the mount's libraries, and never one of the mount or of the folder
    /// Pill stands in.
    #[cfg(target_os = "linux")]
    #[test]
    fn secret_tool_is_the_desktops_own_and_has_nothing_of_the_appimage() {
        use crate::test_programs::write_program;
        let dir = Scratch::new("tool-mount");
        // A folder of this process's own current one, so a relative entry names it.
        let near = format!("target/pill-secret-tool-planted-{}", std::process::id());
        let near_at = std::env::current_dir().unwrap().join(&near);
        let (mount, host, wrong, had) = (dir.0.join("mount"), dir.0.join("host"), dir.0.join("wrong"), dir.0.join("had"));
        for folder in [&mount.join("usr/bin"), &host, &near_at] {
            std::fs::create_dir_all(folder).unwrap();
        }
        for planted in [&mount.join("usr/bin"), &near_at] {
            write_program(&planted.join("secret-tool"), &format!("#!/bin/sh\n: >'{}'\n", wrong.display()));
        }
        write_program(&host.join("secret-tool"), &format!("#!/bin/sh\n{{ pwd -P; env; }} >'{}'\nprintf %s '{TOKEN}'\n", had.display()));
        let (m, h) = (mount.display(), host.display());
        let vars = [
            ("APPDIR", m.to_string()),
            ("APPIMAGE", "/home/a/Pill.AppImage".into()),
            ("PATH", format!("{m}/usr/bin/:{near}::{h}:/usr/bin:/bin")),
            ("LD_LIBRARY_PATH", format!("{m}/usr/lib/:{m}/usr/lib/x86_64-linux-gnu/:")),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/7/bus".into()),
            ("PILL_MASTER_KEY_HEX", "00".into()),
            ("PILL_KEY_FILE", "/k".into()),
        ];
        let tool = SecretTool::from_process(LOCAL, &ThisProcess::of(vars.map(|(name, value)| (name.into(), value.into())), Some(&mount.join("usr/bin/pill-desktop"))));
        assert_eq!(tool.program, Ok(host.join("secret-tool")));
        assert_eq!(tool.read(&dir.0).unwrap().as_ref().map(|token| token.as_str()), Some(TOKEN));
        let had = std::fs::read_to_string(had).unwrap();
        assert_eq!(had.lines().next(), Some("/"), "{had}");
        assert!(!had.contains(&m.to_string()), "{had}");
        for gone in ["APPDIR=", "APPIMAGE=", "LD_LIBRARY_PATH=", "PILL_MASTER_KEY_HEX=", "PILL_KEY_FILE="] {
            assert!(!had.lines().any(|line| line.starts_with(gone)), "{gone} {had}");
        }
        for kept in [format!("PATH={h}:/usr/bin:/bin"), "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/7/bus".into()] {
            assert!(had.lines().any(|line| line == kept), "{kept} {had}");
        }
        assert!(!wrong.exists(), "a planted one was run");
        // With no bus to reach the service on, none is looked for.
        let unreached = SecretTool::from_process(LOCAL, &ThisProcess::of([("PATH".into(), h.to_string().into())], None));
        assert!(matches!(unreached.read(&dir.0), Err(Fault::Absent(why)) if why.contains("no session bus")));
        std::fs::remove_dir_all(&near_at).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn secret_tool_that_fails_or_hangs_is_an_error_said_in_its_words() {
        let dir = Scratch::new("tool-fails");
        let refuses = stand_in(&dir.0, "echo 'secret-tool: Cannot autolaunch D-Bus' >&2; exit 1");
        assert_eq!(refuses.read(&dir.0).unwrap_err(), Fault::Absent("secret-tool: Cannot autolaunch D-Bus".into()));
        assert!(refuses.store(&dir.0, TOKEN).is_err());
        let nobody = stand_in(&dir.0, "echo 'secret-tool: The name org.freedesktop.secrets was not provided by any .service files' >&2; exit 1");
        assert!(matches!(nobody.read(&dir.0).unwrap_err(), Fault::Absent(_)));
        for said in ["Cannot create an item in a locked collection", "The prompt was dismissed", "something new"] {
            let refuses = stand_in(&dir.0, &format!("echo 'secret-tool: {said}' >&2; exit 1"));
            assert_eq!(refuses.store(&dir.0, TOKEN).unwrap_err(), Fault::Refused(format!("secret-tool: {said}")));
        }
        let mut hangs = stand_in(&dir.0, "exec sleep 30");
        hangs.timeout = std::time::Duration::from_millis(300);
        let begun = std::time::Instant::now();
        assert!(matches!(hangs.read(&dir.0).unwrap_err(), Fault::Refused(why) if why.contains("locked")));
        assert!(hangs.store(&dir.0, TOKEN).is_err(), "its calls share the time");
        assert!(begun.elapsed() < std::time::Duration::from_secs(10));
        let absent = SecretTool::new(LOCAL, Err("secret-tool is not installed".into()), tool_env(&ThisProcess::of([], None)), std::time::Duration::from_secs(5));
        assert!(matches!(absent.read(&dir.0), Err(Fault::Absent(_))) && matches!(absent.store(&dir.0, TOKEN), Err(Fault::Absent(_))));
    }

    #[cfg(unix)]
    #[test]
    fn secret_tool_lets_go_of_one_token_and_not_the_other() {
        let dir = Scratch::new("tool-clear");
        let body = "f=\"$d/$(printf %s \"$*\" | sed 's/.*service \\([^ ]*\\) .*/\\1/')\"\ncase \"$1\" in store) cat >\"$f\" ;; lookup) [ -f \"$f\" ] || exit 1; cat \"$f\" ;; clear) [ -f \"$f\" ] || exit 1; rm \"$f\" ;; esac";
        let local = stand_in(&dir.0, body);
        let mut connected = stand_in(&dir.0, body);
        connected.slot = CONNECTED;
        local.store(&dir.0, TOKEN).unwrap();
        connected.store(&dir.0, OTHER).unwrap();
        connected.delete(&dir.0).unwrap();
        assert_eq!(connected.read(&dir.0).unwrap(), None);
        assert_eq!(local.read(&dir.0).unwrap().as_ref().map(|token| token.as_str()), Some(TOKEN));
        connected.delete(&dir.0).unwrap();
        let locked = stand_in(&dir.0, "echo 'secret-tool: Cannot delete an item in a locked collection' >&2; exit 1");
        assert!(matches!(locked.delete(&dir.0).unwrap_err(), Fault::Refused(_)));
    }

    /// Where there is no store each token has a file of its own, its owner's alone.
    #[test]
    fn the_two_tokens_files_are_apart() {
        let (dir, said) = (Scratch::new("two-files"), Said::default());
        keep(&dir.0, LOCAL, None, TOKEN, &|l| said.say(l)).unwrap();
        keep(&dir.0, CONNECTED, None, OTHER, &|l| said.say(l)).unwrap();
        #[cfg(unix)]
        assert_eq!(mode(&dir.0.join("connected-token")), 0o600);
        assert_eq!(found(&find(&dir.0, CONNECTED, None, &|l| said.say(l))), Some(OTHER));
        forget(&dir.0, CONNECTED, None, &|l| said.say(l)).unwrap();
        assert!(!dir.0.join("connected-token").exists());
        assert_eq!(found(&find(&dir.0, LOCAL, None, &|l| said.say(l))), Some(TOKEN));
        // A store that will not let go says so; one that is not there has nothing to.
        let store = Memory::default();
        keep(&dir.0, CONNECTED, Some(&store), OTHER, &|l| said.say(l)).unwrap();
        store.locked.set(true);
        assert!(forget(&dir.0, CONNECTED, Some(&store), &|l| said.say(l)).is_err());
        store.absent.set(true);
        assert!(forget(&dir.0, CONNECTED, Some(&store), &|l| said.say(l)).is_ok());
    }

    /// What a test kept in the login keychain, or the Credential Manager, for
    /// a folder, deleted however the test ends.
    #[cfg(any(target_os = "macos", windows))]
    struct Forgets<'a>(&'a Path);

    #[cfg(any(target_os = "macos", windows))]
    impl Drop for Forgets<'_> {
        fn drop(&mut self) {
            #[cfg(target_os = "macos")]
            macos::forget(self.0);
            #[cfg(windows)]
            let _ = windows::CredentialManager(LOCAL).delete(self.0);
        }
    }

    /// The keychain's no-dialog switch is the whole process's: calls never
    /// overlap, one that runs over its time keeps the next out until it is
    /// done, and one given up on before its turn is never done late.
    #[test]
    fn a_keychain_call_is_done_alone_and_never_after_its_caller_gave_up() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{mpsc, Mutex};
        use std::time::Duration;
        static TURN: Mutex<()> = Mutex::new(());
        static NOW: AtomicUsize = AtomicUsize::new(0);
        let alone = || {
            assert_eq!(NOW.fetch_add(1, Ordering::SeqCst), 0, "two at once");
            std::thread::sleep(Duration::from_millis(5));
            NOW.fetch_sub(1, Ordering::SeqCst);
            Ok(())
        };
        let long = Duration::from_secs(60);
        let calls: Vec<_> = (0..8).map(|_| std::thread::spawn(move || one_at_a_time(&TURN, long, alone))).collect();
        for call in calls {
            assert_eq!(call.join().unwrap(), Ok(()));
        }

        // One that hangs is given up on, and still has its turn.
        let (go, gate) = mpsc::channel::<()>();
        let (began, begun) = mpsc::channel();
        let hung = std::thread::spawn(move || {
            one_at_a_time(&TURN, Duration::from_millis(200), move || {
                began.send(()).unwrap();
                let _ = gate.recv();
                Ok(())
            })
        });
        begun.recv().unwrap();
        assert_eq!(hung.join().unwrap(), Err(Fault::Refused("it gave no answer in 0 s".into())));
        // The next cannot have it, and is given up on before it is done.
        let (late, was_late) = mpsc::channel();
        let next = one_at_a_time(&TURN, Duration::from_millis(50), move || {
            late.send(()).unwrap();
            Ok(())
        });
        assert!(matches!(next, Err(Fault::Refused(_))));
        go.send(()).unwrap();
        // Its turn over, the next call has it; the one given up on never ran.
        assert_eq!(one_at_a_time(&TURN, long, alone), Ok(()));
        assert!(was_late.recv_timeout(Duration::from_secs(10)).is_err_and(|end| end == mpsc::RecvTimeoutError::Disconnected), "done late");

        // One that panics lets the next in, and is said at once to have
        // stopped, never to have taken too long.
        assert_eq!(one_at_a_time::<()>(&TURN, long, || panic!("on purpose")), Err(Fault::Refused("asking it stopped partway, with no answer".into())));
        assert_eq!(one_at_a_time(&TURN, long, alone), Ok(()));
    }

    /// This OS's own store, with a folder's token kept, changed and moved:
    /// run by hand or in a session of its own, since it writes to the key
    /// store of whoever runs it (`dbus-run-session` with an unlocked
    /// `gnome-keyring-daemon`, on Linux). Its token is made up and its item
    /// is named after a folder of its own; on macOS and Windows it is deleted
    /// after.
    #[test]
    #[ignore = "writes to the key store of whoever runs it"]
    fn the_systems_own_store_keeps_changes_and_moves_a_token() {
        let (dir, said) = (Scratch::new("native"), Said::default());
        #[cfg(any(target_os = "macos", windows))]
        let _forgets = Forgets(&dir.0);
        std::env::set_var("PILL_KEYCHAIN", "1");
        let store = native(&dir.0, LOCAL).expect("this OS has a store");
        assert_eq!(store.read(&dir.0).unwrap(), None);
        keep(&dir.0, LOCAL, Some(&*store), OTHER, &|l| said.say(l)).unwrap();
        // Refused, it falls back to the file and says why.
        assert_eq!(said.lines(), 0, "{:?}", said.0.borrow());
        assert_eq!(store.read(&dir.0).unwrap().as_ref().map(|token| token.as_str()), Some(OTHER));
        std::fs::write(dir.file(), TOKEN).unwrap();
        assert_eq!(found(&find(&dir.0, LOCAL, Some(&*store), &|l| said.say(l))), Some(TOKEN));
        assert_eq!(said.lines(), 0, "{:?}", said.0.borrow());
        assert!(!dir.file().exists());
        assert_eq!(store.read(&dir.0).unwrap().as_ref().map(|token| token.as_str()), Some(TOKEN));
    }

    /// The item lets this program alone read it, never `/usr/bin/security`,
    /// which any program can run: by what the keychain itself says of the
    /// item, so no dialog is shown and that tool is not run. A made-up token
    /// in an item of its own, deleted after:
    /// `cargo test --bin pill-desktop the_keychain_item -- --ignored`.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "writes to the login keychain of whoever runs it"]
    fn the_keychain_item_is_read_by_this_program_alone() {
        let dir = Scratch::new("trusted");
        let _forgets = Forgets(&dir.0);
        let store = macos::LoginKeychain(LOCAL);
        store.store(&dir.0, OTHER).unwrap();
        // Kept again: still made anew, by this program.
        store.store(&dir.0, TOKEN).unwrap();
        assert_eq!(store.read(&dir.0).unwrap().as_ref().map(|token| token.as_str()), Some(TOKEN));
        let programs = macos::trusted(&dir.0).unwrap().expect("not any program");
        let names = |bytes: &[u8], what: &str| bytes.windows(what.len()).any(|part| part == what.as_bytes());
        let own = std::env::current_exe().unwrap().display().to_string();
        assert!(programs.len() == 1 && names(&programs[0], &own), "{} programs", programs.len());
        assert!(!names(&programs[0], "/usr/bin/security"));
    }
}
