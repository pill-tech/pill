//! Where Pill keeps all it has: the app's own data folder, or the one
//! `PILL_DESKTOP_DATA_DIR` names, for a second Pill beside the person's own
//! (a test, a demo) that keeps its data, what its pages store and its keys
//! apart from that one's, and leaves `$HOME` alone.
//!
//! With the variable set, the folder is used for everything the shell derives
//! from it (the one-copy lock, the hub, the device token, updates), and its
//! windows get a web view store of their own ([`WebStore`]): cookies and
//! `localStorage` lie by the app's identifier, not in the data folder, so the
//! folder alone would leave them shared with the Pill in daily use. Below
//! macOS 14 there are no such stores to name: each window has one of its own
//! that is not kept, so windows share no sign-in and none outlasts its window.
//!
//! The app itself is not set apart. A Pill with the variable set still updates
//! itself (so that updating can be tried on a folder of its own), and an
//! update replaces the app it runs from, whichever folder it was started on:
//! the old one waits beside it (`.Pill.app.pill-old`) until a new one is up
//! ([`crate::update`]). Two Pills run from one app share all that. To keep
//! updates apart too, run the second from its own copy of the app, never from
//! the `/Applications/Pill.app` in daily use.
//!
//! One that cannot be used is refused, and Pill does not start: it never goes
//! on with the person's own folder when it was told to leave that alone.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use tauri::{Manager, Runtime, WebviewWindowBuilder};

/// Names the data folder, by an absolute path. Unset or empty: the app's own.
pub const OVERRIDE: &str = "PILL_DESKTOP_DATA_DIR";

/// The folder `override_env` names, `default` when it names none.
pub fn resolve_data_dir(default: PathBuf, override_env: Option<OsString>) -> Result<PathBuf, String> {
    Ok(named(override_env)?.unwrap_or(default))
}

/// The folder the variable names, if it does. A relative one is refused: what
/// it is relative to depends on how Pill was opened.
fn named(override_env: Option<OsString>) -> Result<Option<PathBuf>, String> {
    let Some(given) = override_env.filter(|given| !given.is_empty()).map(PathBuf::from) else { return Ok(None) };
    if !given.is_absolute() {
        return Err(format!("{OVERRIDE} must be an absolute path, not {}", given.display()));
    }
    Ok(Some(given))
}

/// This Pill's data folder.
pub fn of<R: Runtime>(app: &impl Manager<R>) -> Result<PathBuf, String> {
    let given = std::env::var_os(OVERRIDE);
    match app.path().app_data_dir() {
        Ok(default) => resolve_data_dir(default, given),
        // No folder of the app's own to be had is no matter when another is named.
        Err(err) => named(given)?.ok_or_else(|| err.to_string()),
    }
}

/// Where the windows keep what their pages store (cookies, `localStorage`,
/// IndexedDB, caches).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebStore {
    /// The app's own, as the system has it.
    Own,
    /// macOS 14 and later: a store of this name, kept between launches and
    /// shared by Pill's windows.
    Named([u8; 16]),
    /// An earlier macOS has only the app's own or none: each window's goes
    /// with it. (Asked there for a named one, the web view would quietly take
    /// the app's own.)
    Unkept,
    /// Linux and Windows: in this folder.
    In(PathBuf),
}

impl WebStore {
    /// This launch's store, before anything starts; the folder the variable
    /// names is made here. An error when it cannot be used.
    pub fn for_launch() -> Result<WebStore, String> {
        WebStore::given(std::env::var_os(OVERRIDE), cfg!(target_os = "macos"), crate::tray::macos_version().as_deref())
    }

    /// `mac` and `macos`: whether this is a Mac, and its version if it is known.
    fn given(override_env: Option<OsString>, mac: bool, macos: Option<&str>) -> Result<WebStore, String> {
        let Some(data) = named(override_env)? else { return Ok(WebStore::Own) };
        let unusable = |err: std::io::Error| format!("{OVERRIDE}: {}: {err}", data.display());
        std::fs::create_dir_all(&data).map_err(unusable)?;
        if !mac {
            return Ok(WebStore::In(data.join("webview")));
        }
        let major = macos.and_then(|version| version.split('.').next()?.trim().parse::<u32>().ok());
        if major.is_none_or(|major| major < 14) {
            return Ok(WebStore::Unkept);
        }
        // By the folder itself, whichever path leads to it.
        let folder = data.canonicalize().map_err(unusable)?;
        name_for(&folder).map(WebStore::Named).map_err(unusable)
    }
}

/// The store's name for `folder`, the same at each launch: a UUID (version 8)
/// of the path's SHA-256. WebKit refuses one that is all zeros, which this
/// never is.
fn name_for(folder: &Path) -> std::io::Result<[u8; 16]> {
    let text = [b"pill-desktop web store\0", folder.as_os_str().as_encoded_bytes()].concat();
    let digest = pill_release::trust::sha256_of(text.as_slice())?;
    let first = digest.get(..32).and_then(|hex| u128::from_str_radix(hex, 16).ok()).ok_or(std::io::ErrorKind::InvalidData)?;
    let mut name = first.to_be_bytes();
    name[6] = (name[6] & 0x0f) | 0x80;
    name[8] = (name[8] & 0x3f) | 0x80;
    Ok(name)
}

/// Gives a window this launch's store. Every window goes through here; one
/// with no store said ([`WebStore::for_launch`], managed by `main`) is a
/// fault, never a window on the app's own.
pub fn attach<'a, R: Runtime, M: Manager<R>>(builder: WebviewWindowBuilder<'a, R, M>, app: &impl Manager<R>) -> WebviewWindowBuilder<'a, R, M> {
    app.state::<WebStore>().give(builder)
}

/// What a window being built is told of its store. Tauri's builder shows
/// nothing of what it was told, so the tests put one that does in its place.
trait Takes: Sized {
    fn profile(self, name: [u8; 16]) -> Self;
    fn unkept(self, unkept: bool) -> Self;
    fn folder(self, folder: PathBuf) -> Self;
}

impl<R: Runtime, M: Manager<R>> Takes for WebviewWindowBuilder<'_, R, M> {
    fn profile(self, name: [u8; 16]) -> Self {
        self.profile_identifier(name)
    }

    fn unkept(self, unkept: bool) -> Self {
        self.incognito(unkept)
    }

    fn folder(self, folder: PathBuf) -> Self {
        self.data_directory(folder)
    }
}

impl WebStore {
    /// `window`, told of this store and of nothing else.
    fn give<W: Takes>(&self, window: W) -> W {
        match self {
            WebStore::Own => window,
            WebStore::Named(name) => window.profile(*name),
            WebStore::Unkept => window.unkept(true),
            WebStore::In(folder) => window.folder(folder.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-data-dir-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn own() -> PathBuf {
        std::env::temp_dir().join("the-apps-own")
    }

    #[test]
    fn unset_or_empty_is_the_apps_own_folder() {
        for given in [None, Some(OsString::new())] {
            assert_eq!(resolve_data_dir(own(), given.clone()), Ok(own()));
            for (mac, macos) in [(true, Some("15.2")), (true, Some("13.6")), (true, None), (false, None)] {
                assert_eq!(WebStore::given(given.clone(), mac, macos), Ok(WebStore::Own), "{given:?} {macos:?}");
            }
        }
    }

    #[test]
    fn a_relative_folder_is_refused_and_never_the_apps_own() {
        for given in ["pill-test", "./pill-test", "../pill-test", "~/pill-test", " "] {
            let refused = resolve_data_dir(own(), Some(given.into())).unwrap_err();
            assert!(refused.contains(OVERRIDE) && refused.contains("absolute") && refused.contains(given), "{refused}");
            assert_eq!(WebStore::given(Some(given.into()), true, Some("15.2")), Err(refused.clone()));
            assert_eq!(WebStore::given(Some(given.into()), false, None), Err(refused));
            assert!(!Path::new(given).exists(), "{given}: nothing is made");
        }
    }

    #[test]
    fn an_absolute_folder_is_taken_as_it_is_written() {
        let scratch = Scratch::new("absolute");
        let given = scratch.0.join("a folder/not there yet");
        assert_eq!(resolve_data_dir(own(), Some(given.clone().into())), Ok(given.clone()));
        assert!(!given.exists(), "asking where it is makes nothing");
        assert_eq!(WebStore::given(Some(given.clone().into()), false, None), Ok(WebStore::In(given.join("webview"))));
        assert!(given.is_dir());
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_refused() {
        let scratch = Scratch::new("file");
        let file = scratch.0.join("file");
        std::fs::write(&file, "").unwrap();
        for mac in [true, false] {
            let refused = WebStore::given(Some(file.join("data").into()), mac, Some("15.2")).unwrap_err();
            assert!(refused.starts_with(OVERRIDE), "{refused}");
        }
    }

    /// An older macOS, or one not known, has no named stores: none of them is ever asked there for one.
    #[test]
    fn a_mac_gets_a_named_store_where_there_are_some_else_one_that_is_not_kept() {
        let scratch = Scratch::new("mac");
        let on = |macos: Option<&str>| WebStore::given(Some(scratch.0.clone().into()), true, macos).unwrap();
        for macos in [None, Some(""), Some("new"), Some("10.16"), Some("11.0"), Some("13.7.8")] {
            assert_eq!(on(macos), WebStore::Unkept, "{macos:?}");
        }
        for macos in ["14.0", "14", "15.2.1", "27.3"] {
            assert!(matches!(on(Some(macos)), WebStore::Named(_)), "{macos}");
        }
    }

    #[test]
    fn a_store_is_named_by_its_folder_whichever_path_leads_there() {
        let scratch = Scratch::new("named");
        let (one, two) = (scratch.0.join("one"), scratch.0.join("two"));
        let named = |path: PathBuf| match WebStore::given(Some(path.into()), true, Some("15.2")) {
            Ok(WebStore::Named(name)) => name,
            other => panic!("{other:?}"),
        };
        let name = named(one.clone());
        assert_eq!(named(one.clone()), name, "the same at each launch");
        assert_ne!(named(two.clone()), name, "another folder's is another");
        assert_eq!(named(two.join("../one")), name);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&one, scratch.0.join("link")).unwrap();
            assert_eq!(named(scratch.0.join("link")), name);
        }
        // A UUID, and never the one of zeros.
        assert_eq!((name[6] >> 4, name[8] >> 6), (8, 2));
        // What it is for a folder stays so from one Pill to the next, or a launch after an update would find an empty store.
        assert_eq!(name_for(Path::new("/private/tmp/pill-test")).unwrap(), FIXED);
    }

    const FIXED: [u8; 16] = [0x2e, 0x5b, 0x91, 0x64, 0x07, 0xcd, 0x8e, 0xe1, 0xad, 0x7b, 0xc6, 0x2b, 0x55, 0x54, 0xc9, 0xa1];

    /// A window that shows what it was told.
    #[derive(Debug, Default, PartialEq)]
    struct Told {
        profile: Option<[u8; 16]>,
        unkept: Option<bool>,
        folder: Option<PathBuf>,
    }

    impl Takes for Told {
        fn profile(self, name: [u8; 16]) -> Self {
            Told { profile: Some(name), ..self }
        }

        fn unkept(self, unkept: bool) -> Self {
            Told { unkept: Some(unkept), ..self }
        }

        fn folder(self, folder: PathBuf) -> Self {
            Told { folder: Some(folder), ..self }
        }
    }

    #[test]
    fn a_window_is_told_of_its_store_and_of_nothing_else() {
        let folder = own().join("webview");
        for (store, told) in [
            (WebStore::Own, Told::default()),
            (WebStore::Named(FIXED), Told { profile: Some(FIXED), ..Told::default() }),
            (WebStore::Unkept, Told { unkept: Some(true), ..Told::default() }),
            (WebStore::In(folder.clone()), Told { folder: Some(folder), ..Told::default() }),
        ] {
            assert_eq!(store.give(Told::default()), told, "{store:?}");
        }
    }

    /// Tauri's own builder, on its stand-in for the system's windows.
    fn window_on(app: &tauri::App<tauri::test::MockRuntime>) -> tauri::Result<tauri::WebviewWindow<tauri::test::MockRuntime>> {
        attach(WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::default()), app).build()
    }

    #[test]
    fn a_window_is_made_with_each_store() {
        for store in [WebStore::Own, WebStore::Named(FIXED), WebStore::Unkept, WebStore::In(own().join("webview"))] {
            let app = tauri::test::mock_app();
            app.manage(store.clone());
            assert!(window_on(&app).is_ok(), "{store:?}");
        }
    }

    #[test]
    #[should_panic(expected = "state() called before manage()")]
    fn a_window_with_no_store_said_is_a_fault() {
        let _ = window_on(&tauri::test::mock_app());
    }

    /// The needles are put together here: other modules' tests count some of them in whole files.
    #[test]
    fn every_window_has_this_launchs_store_and_one_place_says_the_folder() {
        let count = |src: &str, what: &str| src.matches(what).count();
        for (name, src, windows) in [("main.rs", include_str!("main.rs"), 2), ("windows.rs", include_str!("windows.rs"), 1), ("tray.rs", include_str!("tray.rs"), 1)] {
            assert_eq!(count(src, concat!("WebviewWindow", "Builder::new(")), windows, "{name}");
            assert_eq!(count(src, concat!("data_dir::", "attach(")), windows, "{name}: a window on the app's own store");
            for own in [concat!("app_", "data_dir("), concat!(".incog", "nito("), concat!(".data_", "directory("), concat!(".profile_", "identifier(")] {
                assert_eq!(count(src, own), 0, "{name}: {own}");
            }
        }
        // Refused before the app is made, its store said to it as it is, and the folder asked for in both places.
        let main = include_str!("main.rs");
        let at = |what: &str| main.find(what).expect(what);
        assert!(at(concat!("WebStore::", "for_launch()")) < at(concat!("tauri::", "Builder::default()")));
        assert_eq!(count(main, concat!(".manage(", "web_store)")), 1);
        assert_eq!(count(main, concat!("data_dir::", "of(")), 2);
    }
}
