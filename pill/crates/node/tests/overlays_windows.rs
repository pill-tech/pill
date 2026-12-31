//! The homes of a thread's own on Windows (Codex's while its MCP servers
//! clash with a run's, Antigravity's while its working folder is shared),
//! made as an ordinary person makes them: no administrator, no Developer
//! Mode, so no symbolic link. Built on Linux (`cargo xwin test --no-run`),
//! run on a real machine, from the signed-in desktop or a scheduled task:
//! never over SSH alone (`tests/settings_windows.rs` says why).
#![cfg(windows)]

use std::collections::{BTreeMap, BTreeSet};
use std::os::windows::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use pill_node::grants::{self, RunAuth};
use pill_node::harness_tools::{clear_overlays, codex_config_overlay, codex_overlay_dir, hub_skills_env, muse_settings_overlay, thread_own, Paths, HUB_OVERLAYS};
use pill_node::settings::{prepare_home, prepare_mode_home};
use pill_node::signin::CleanConfig;
use pill_platform::sealed_root::FileIdentity;
use pill_platform::storage::{OsStorage, PrivateStorage};
use pill_proto::wire::{GrantFile, GrantWrite, HarnessGrant, HarnessSettings, Settings};

const CODEX: &str = include_str!("../../../harnesses/codex.json");
const SECURITY: &str = include_str!("../../../harnesses/codex-security.json");
const MUSE: &str = include_str!("../../../harnesses/muse.json");
const ANTIGRAVITY: &str = include_str!("../../../harnesses/antigravity.json");
const TOKEN: &str = ".gemini/antigravity-acp/acp_token.json";

struct World {
    dir: PathBuf,
    paths: Paths,
    settings: Settings,
    table: HarnessSettings,
    /// The sign-in's path in the harness's home.
    sign_in: &'static str,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn world(table: &str, sign_in: &'static str) -> World {
    let dir = std::env::temp_dir().join(format!("pill-overlays-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    // Said, not required: with the right to make them, these show less.
    if std::os::windows::fs::symlink_file(dir.join("x"), dir.join("symlink")).is_ok() {
        eprintln!("NOTE: this account may make symbolic links; these tests show more where it may not");
        std::fs::remove_file(dir.join("symlink")).unwrap();
    }
    let table: HarnessSettings = serde_json::from_str(table).unwrap();
    let settings = Settings { address: Some("http://hub:1".into()), harnesses: vec![table.clone()], ..Settings::default() };
    let paths = Paths::with_home(&dir.join("node"), dir.join("person"));
    prepare_home(&table, &paths).unwrap();
    World { dir, paths, settings, table, sign_in }
}

impl World {
    fn name(&self) -> &str {
        &self.table.harness
    }

    fn home(&self) -> PathBuf {
        self.paths.harness_home(self.name()).unwrap()
    }

    fn shared(&self) -> PathBuf {
        self.home().join(self.sign_in)
    }

    fn prepare(&self, mode: RunAuth) -> PathBuf {
        prepare_mode_home(&self.settings, &self.table, mode, &self.paths).unwrap_or_else(|why| panic!("{mode:?}: {why}"))
    }

    /// The hub's sign-in of `version`; none: taken back.
    fn grant(&self, body: Option<&str>, version: u64) {
        let files = body.map(|body| GrantFile { path: format!("{{home}}/{}", self.sign_in), write: GrantWrite::Whole { body: body.into() } }).into_iter().collect();
        let grant = HarnessGrant { harness: self.name().into(), account: "acc-1".into(), version, expires_at: None, files, revoked: body.is_none() };
        grants::apply(&self.paths, &self.settings, &grant).unwrap();
    }

    /// A Codex run of `thread` with a server named `dia`, which its mode's
    /// settings have too when `clash`. Gives the home it reads.
    fn codex_run(&self, mode: RunAuth, thread: &str, clash: bool) -> PathBuf {
        let home = self.prepare(mode);
        let config = home.join("config.toml");
        let kept = std::fs::read_to_string(&config).unwrap();
        std::fs::write(&config, format!("{kept}\n[mcp_servers.dia]\nurl = \"http://127.0.0.1:1/mcp\"\n")).unwrap();
        let session = BTreeSet::from([if clash { "dia" } else { "other" }.to_owned()]);
        let given = codex_config_overlay(&self.paths, self.name(), mode, thread, &home, &session).unwrap_or_else(|why| panic!("{} {mode:?}: {why}", self.name()));
        assert_eq!(given, if clash { codex_overlay_dir(&self.paths, self.name(), mode, thread).unwrap() } else { home.clone() });
        assert!(std::fs::read_to_string(&config).unwrap().contains("mcp_servers.dia"), "the mode's settings are untouched");
        if clash {
            assert!(!std::fs::read_to_string(given.join("config.toml")).unwrap().contains("dia"));
        }
        given
    }

    /// An Antigravity run of `thread`, whose working folder is shared. Gives
    /// its `GEMINI_HOME`.
    fn antigravity_run(&self, mode: RunAuth, thread: &str) -> PathBuf {
        let gemini = self.prepare(mode).join(".gemini");
        std::fs::create_dir_all(thread_own(&self.paths, thread)).unwrap();
        let env = BTreeMap::from([("GEMINI_HOME".to_owned(), gemini.to_string_lossy().into_owned())]);
        let active = Path::new(HUB_OVERLAYS).join("gemini-home").join("config").join("skills");
        let given = hub_skills_env("antigravity", &self.paths, thread, &active, &env, &[], mode).unwrap_or_else(|why| panic!("{mode:?}: {why}"));
        assert_eq!(given.len(), 1);
        let home = PathBuf::from(&given[0].1);
        assert_eq!(home, thread_own(&self.paths, thread).join(HUB_OVERLAYS).join("gemini-home"));
        home
    }
}

/// An agent that sees `thread` reads and lists nothing of `at` (a sign-in
/// linked in its own folder), nor the shared one; the member does.
fn assert_walled(world: &World, thread: &str, at: &Path) {
    use pill_files::{list_unrestricted_walled, read_unrestricted_walled, Walls};
    use pill_proto::wire::{ListFolder, ReadFile};
    let walls = Walls::of(&world.paths.data, &[thread.to_owned()]);
    let shown = |path: &Path| path.to_string_lossy().into_owned();
    let read = |path: &Path, walls| read_unrestricted_walled(&ReadFile { id: "r".into(), path: shown(path), unrestricted: true, ..ReadFile::default() }, walls);
    for path in [at.to_path_buf(), world.shared(), PathBuf::from(shown(at).to_uppercase())] {
        let piece = read(&path, Some(&walls));
        assert!(piece.error.is_some() && piece.text.is_none(), "an agent read {}", path.display());
    }
    assert!(read(at, None).text.is_some(), "the member's own read");
    let own = thread_own(&world.paths, thread);
    std::fs::write(own.join("notes.txt"), "the thread's").unwrap();
    assert_eq!(read(&own.join("notes.txt"), Some(&walls)).text.as_deref(), Some("the thread's"));
    let list = |path: &Path| list_unrestricted_walled(&ListFolder { id: "l".into(), path: shown(path), unrestricted: true, ..ListFolder::default() }, Some(&walls));
    let listed = list(&own);
    assert!(listed.error.is_none() && listed.entries.iter().all(|entry| entry.name != HUB_OVERLAYS));
    assert!(list(at.parent().unwrap()).error.is_some());
}

fn is_junction(at: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok_and(|meta| meta.file_type().is_symlink_dir())
}

fn there(at: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok()
}

fn one_file(a: &Path, b: &Path) -> bool {
    FileIdentity::of_path_unless_link(a).unwrap().unwrap() == FileIdentity::of_path_unless_link(b).unwrap().unwrap()
}

fn read(at: &Path) -> String {
    std::fs::read_to_string(at).unwrap_or_else(|err| panic!("{}: {err}", at.display()))
}

fn aged(at: &Path, by: u64) {
    std::fs::File::options().write(true).open(at).unwrap().set_modified(SystemTime::now() - Duration::from_secs(by)).unwrap();
}

/// As a harness renews its sign-in: written beside, moved onto the name.
fn put_over(at: &Path, body: &str, by: u64) {
    let beside = at.with_file_name(".renewed.tmp");
    std::fs::write(&beside, body).unwrap();
    aged(&beside, by);
    std::fs::rename(&beside, at).unwrap();
}

fn token(access: &str) -> String {
    // A refresh token of its own, and not the expiry a lease of the hub's is
    // written with: a sign-in its harness may renew.
    format!("{{\"access_token\":\"{access}\",\"refresh_token\":\"1//r\",\"expiry\":\"2098-02-03T04:05:06Z\"}}\n")
}

/// A clash gives the thread a home that reads as its mode's, and once it is
/// over the thread is back in its mode's with what Codex made kept.
#[test]
fn a_codex_thread_with_a_clash_has_a_home_apart_with_no_privilege() {
    for (table, name) in [(CODEX, "codex"), (SECURITY, "codex-security")] {
        let world = world(table, "auth.json");
        std::fs::write(world.shared(), token("own")).unwrap();
        std::fs::write(world.home().join("history.jsonl"), "one\n").unwrap();
        for mode in [RunAuth::Account, RunAuth::Api] {
            let label = format!("{name} {}", mode.as_str());
            let apart = world.codex_run(mode, "thr_a", true);
            assert!(is_junction(&apart.join("sessions")), "{label}");
            let rollout = format!("{}.jsonl", mode.as_str());
            std::fs::write(apart.join("sessions").join(&rollout), "kept").unwrap();
            assert_eq!(read(&world.home().join("sessions").join(&rollout)), "kept", "{label}");
            std::fs::write(apart.join("history.jsonl"), &label).unwrap();
            assert_eq!(read(&world.home().join("history.jsonl")), label);
            assert_eq!(there(&apart.join("auth.json")), mode == RunAuth::Account, "{label}");
            if mode == RunAuth::Account {
                assert!(one_file(&apart.join("auth.json"), &world.shared()) && one_file(&apart.join("auth.lock"), &world.home().join("auth.lock")));
                OsStorage.check_private(&apart.join("auth.json")).unwrap();
            } else {
                // One put there goes, and the shared one stays.
                std::fs::hard_link(world.shared(), apart.join("auth.json")).unwrap();
                world.codex_run(mode, "thr_a", true);
                assert!(!there(&apart.join("auth.json")) && world.shared().is_file(), "{label}");
            }
            // What Codex makes there is moved to its mode's home and linked;
            // the same again changes nothing.
            let cache = format!("{}_cache.json", mode.as_str());
            std::fs::write(apart.join(&cache), "cache").unwrap();
            for _ in 0..2 {
                assert_eq!(world.codex_run(mode, "thr_a", true), apart);
                let home = apart.join(&cache);
                assert!(one_file(&home, &world.home().join(".modes").join(mode.as_str()).join(&cache)), "{label}");
                assert!(is_junction(&apart.join("sessions")) && one_file(&apart.join("history.jsonl"), &world.home().join("history.jsonl")), "{label}");
            }
            // The clash over: gone, and nothing it linked with it.
            std::fs::write(apart.join("version.json"), "v").unwrap();
            let home = world.codex_run(mode, "thr_a", false);
            assert!(!there(&apart), "{label}");
            assert_eq!(read(&home.join("version.json")), "v", "{label}");
            assert_eq!(read(&world.home().join("sessions").join(&rollout)), "kept", "{label}");
            assert_eq!((read(&world.home().join("history.jsonl")), read(&world.shared())), (label, token("own")));
        }
    }
}

/// What a symbolic link does by itself: a sign-in renewed is the one every
/// thread reads at once, and one taken back is in none of their homes.
#[test]
fn a_codex_sign_in_is_renewed_and_taken_back_in_a_home_apart_too() {
    let world = world(CODEX, "auth.json");
    let (a, b) = (world.codex_run(RunAuth::Account, "thr_a", true).join("auth.json"), world.codex_run(RunAuth::Account, "thr_b", true).join("auth.json"));
    let api = world.codex_run(RunAuth::Api, "thr_a", true).join("auth.json");
    let account = world.home().join(".modes").join("account").join("auth.json");
    assert!(!there(&a) && !there(&world.shared()), "none is made up");
    for version in 1..=2 {
        // While the homes are in use, no run in between.
        world.grant(Some(&token(&format!("hub {version}"))), version);
        for at in [&a, &b, &account] {
            assert!(one_file(at, &world.shared()), "{}", at.display());
        }
        assert_eq!(read(&a), token(&format!("hub {version}")));
        assert!(!there(&api), "never a gateway run's");
    }
    // Written anew by Codex in one home: let go, as only the hub renews its
    // own, and linked again.
    aged(&world.shared(), 60);
    put_over(&a, &token("renewed"), 0);
    world.codex_run(RunAuth::Account, "thr_a", true);
    assert_eq!((read(&world.shared()), read(&b)), (token("hub 2"), token("hub 2")));
    assert!(one_file(&a, &world.shared()));
    // Taken back: under no name, and it stays gone.
    world.grant(None, 3);
    for round in ["at once", "after a run"] {
        for at in [&world.shared(), &a, &b, &account, &api] {
            assert!(!there(at), "{round}: {}", at.display());
        }
        world.codex_run(RunAuth::Account, "thr_a", true);
        world.codex_run(RunAuth::Account, "thr_b", true);
    }
    // Signed out where no grant is: an old name does not bring it back,
    // whether the home stays or goes.
    std::fs::write(world.shared(), token("own")).unwrap();
    world.codex_run(RunAuth::Account, "thr_a", true);
    world.codex_run(RunAuth::Account, "thr_b", true);
    std::fs::remove_file(world.shared()).unwrap();
    world.codex_run(RunAuth::Account, "thr_a", true);
    world.codex_run(RunAuth::Account, "thr_b", false);
    assert!(!there(&world.shared()) && !there(&a) && !there(&b) && !there(&account));
    // The first one, written by Codex in the home apart, is kept.
    std::fs::write(&a, token("first")).unwrap();
    world.codex_run(RunAuth::Account, "thr_a", true);
    assert_eq!(read(&world.shared()), token("first"));
    assert!(one_file(&a, &world.shared()) && one_file(&account, &world.shared()));
}

#[test]
fn an_antigravity_thread_in_a_shared_folder_has_its_own_home_with_no_privilege() {
    let world = world(ANTIGRAVITY, TOKEN);
    let gemini = world.home().join(".gemini");
    let at = |home: &Path| home.join("antigravity-acp").join("acp_token.json");
    world.prepare(RunAuth::Account);
    std::fs::write(world.shared(), token("own")).unwrap();
    std::fs::write(gemini.join("config").join("mcp_config.json"), "{}").unwrap();
    let home = world.antigravity_run(RunAuth::Account, "thr_a");
    for folder in ["antigravity-acp/conversations", "antigravity-cli"] {
        assert!(is_junction(&home.join(folder)), "{folder}");
        std::fs::write(home.join(folder).join("made"), "kept").unwrap();
        assert_eq!(read(&gemini.join(folder).join("made")), "kept");
    }
    for own in ["antigravity-acp/brain", "config/skills"] {
        assert!(home.join(own).is_dir() && !is_junction(&home.join(own)), "{own}: the thread's own");
    }
    assert!(one_file(&home.join("config").join("mcp_config.json"), &gemini.join("config").join("mcp_config.json")));
    let settings = home.join("antigravity-acp").join("settings.json");
    let modes = world.home().join(".modes").join("account").join(".gemini").join("antigravity-acp").join("settings.json");
    assert!(one_file(&settings, &modes) && one_file(&at(&home), &world.shared()));
    assert_walled(&world, "thr_a", &at(&home));
    // One agy writes over the link is let go, never moved onto the mode's.
    put_over(&settings, "{\"mine\":1}", 0);
    world.antigravity_run(RunAuth::Account, "thr_a");
    assert!(one_file(&settings, &modes) && !read(&modes).contains("mine"));

    // Another thread through the gateway: no sign-in, whatever is granted.
    let gateway = at(&world.antigravity_run(RunAuth::Api, "thr_gateway"));
    let other = at(&world.antigravity_run(RunAuth::Account, "thr_b"));
    world.grant(Some(&token("hub 1")), 1);
    assert!(one_file(&at(&home), &world.shared()) && one_file(&other, &world.shared()));
    assert_eq!(read(&other), token("hub 1"));
    assert!(!there(&gateway));
    // Renewed by agy in one: kept, and the other has it at once.
    aged(&world.shared(), 60);
    put_over(&other, &token("renewed"), 0);
    world.antigravity_run(RunAuth::Account, "thr_b");
    assert_eq!((read(&world.shared()), read(&at(&home))), (token("renewed"), token("renewed")));
    // On to the gateway: its sign-in goes, and the next one is not put back.
    world.antigravity_run(RunAuth::Api, "thr_b");
    world.grant(Some(&token("hub 2")), 2);
    assert!(!there(&other) && one_file(&at(&home), &world.shared()));
    // Taken back: the person's own from before it is there again, at once
    // and after a run, and never where there was none.
    world.grant(None, 3);
    for round in ["at once", "after a run"] {
        assert_eq!((read(&world.shared()), read(&at(&home))), (token("own"), token("own")), "{round}");
        assert!(one_file(&at(&home), &world.shared()), "{round}");
        assert!(!there(&other) && !there(&gateway), "{round}");
        world.antigravity_run(RunAuth::Account, "thr_a");
    }
    // Signed out in the shared home: an old name does not bring it back.
    std::fs::remove_file(world.shared()).unwrap();
    world.antigravity_run(RunAuth::Account, "thr_a");
    assert!(!there(&world.shared()), "signed out: the shared one came back");
    assert!(!there(&at(&home)), "signed out: the thread's is still there");
    // The hub's where the person has none, then taken back: under no name,
    // and it stays gone.
    world.grant(Some(&token("hub 4")), 4);
    world.antigravity_run(RunAuth::Account, "thr_a");
    assert!(one_file(&at(&home), &world.shared()));
    world.grant(None, 5);
    for round in ["at once", "after a run"] {
        for gone in [&world.shared(), &at(&home), &other, &gateway] {
            assert!(!there(gone), "{round}: {}", gone.display());
        }
        world.antigravity_run(RunAuth::Account, "thr_a");
    }

    // Its working folder its own again: the home goes, nothing it linked.
    clear_overlays(&world.paths, "thr_a", None, Some(&gemini), Some(&[]));
    assert!(!there(&thread_own(&world.paths, "thr_a").join(HUB_OVERLAYS)));
    for folder in ["antigravity-acp/conversations", "antigravity-cli"] {
        assert_eq!(read(&gemini.join(folder).join("made")), "kept");
    }
    assert_eq!(read(&gemini.join("config").join("mcp_config.json")), "{}");
}

/// Muse reads its key again on every request: one replaced, taken back or
/// signed out is so at once in its account's mode home and in both kinds of
/// folder a thread may have over it, once it is linked there.
#[test]
fn a_muse_key_is_renewed_and_taken_back_in_threads_own_folders_too() {
    let world = world(MUSE, "xdg/config/muse/auth.json");
    // Each run as the node starts one: its account's mode home first, which
    // the thread's folder is over.
    let prepare = || {
        let xdg = world.prepare(RunAuth::Account).join("xdg").join("config");
        std::fs::write(xdg.join("muse").join("settings.json"), "{\"schema_version\":1,\"mcpServers\":{\"dia\":{\"command\":\"x\"}}}").unwrap();
        xdg
    };
    let account = prepare().join("muse").join("auth.json");
    assert!(account.starts_with(world.home().join(".modes").join("account")));
    let lock = world.shared().with_file_name(".auth.json.lock");
    // One in a shared working folder, one with a server that clashes.
    let shares = || {
        let xdg = prepare();
        std::fs::create_dir_all(thread_own(&world.paths, "thr_a")).unwrap();
        let env = BTreeMap::from([("XDG_CONFIG_HOME".to_owned(), xdg.to_string_lossy().into_owned())]);
        let active = Path::new(HUB_OVERLAYS).join("xdg-config").join("muse").join("skills");
        let given = hub_skills_env("muse", &world.paths, "thr_a", &active, &env, &[], RunAuth::Account).unwrap();
        let muse = PathBuf::from(&given[0].1).join("muse");
        assert!(one_file(&muse.join(".auth.json.lock"), &lock), "one lock for every run of the account");
        muse.join("auth.json")
    };
    let clashes = || {
        let xdg = prepare();
        let given = muse_settings_overlay(&world.paths, "thr_b", "muse", &xdg, &xdg, &BTreeSet::from(["dia".to_owned()]), RunAuth::Account).unwrap();
        assert_ne!(given, xdg);
        assert!(!read(&given.join("muse").join("settings.json")).contains("dia"));
        assert!(is_junction(&given.join("muse").join("skills")));
        assert!(one_file(&given.join("muse").join(".auth.json.lock"), &lock), "one lock for every run of the account");
        given.join("muse").join("auth.json")
    };
    let (a, b) = (shares(), clashes());
    assert!(!there(&a) && !there(&b) && !there(&account), "none is made up");
    for version in 1..=2 {
        let key = format!("{{\"key\":{version}}}");
        world.grant(Some(&key), version);
        assert!(one_file(&account, &world.shared()), "its account's mode home at once");
        if version == 1 {
            // A folder with no link yet may be a gateway run's, never given
            // a sign-in: linked by its account's next run. One linked has
            // each key after that at once.
            assert!(!there(&a) && !there(&b));
            shares();
            clashes();
        }
        assert!(one_file(&a, &world.shared()) && one_file(&b, &world.shared()));
        assert_eq!(read(&a), key);
    }
    assert_walled(&world, "thr_a", &a);
    // Written anew by Muse in one: let go while the hub's is held. A lock of
    // its own there: let go too, and linked again.
    aged(&world.shared(), 60);
    put_over(&b, "renewed", 0);
    put_over(&b.with_file_name(".auth.json.lock"), "its own", 0);
    clashes();
    assert_eq!(read(&lock), "");
    assert_eq!((read(&world.shared()), read(&a), read(&b)), ("{\"key\":2}".to_owned(), "{\"key\":2}".to_owned(), "{\"key\":2}".to_owned()));
    // Taken back: under no name, and it stays gone.
    world.grant(None, 3);
    for _ in 0..2 {
        assert!(!there(&world.shared()) && !there(&a) && !there(&b) && !there(&account));
        shares();
        clashes();
    }
    // Written by Muse in one with no grant: kept, and the other has it from
    // its next run; signed out, it is in neither.
    std::fs::write(&b, "minted").unwrap();
    clashes();
    shares();
    assert_eq!((read(&world.shared()), read(&a), read(&account)), ("minted".to_owned(), "minted".to_owned(), "minted".to_owned()));
    std::fs::remove_file(world.shared()).unwrap();
    shares();
    clashes();
    assert!(!there(&world.shared()) && !there(&a) && !there(&b) && !there(&account));
    // Signed in, then out, in a clean root beside the home's own: likewise.
    let xdg = world.home().join("xdg").join("config");
    let clean = || CleanConfig::for_muse(&mut BTreeMap::from([("XDG_CONFIG_HOME".to_owned(), xdg.to_string_lossy().into_owned())])).unwrap().unwrap();
    let root = clean();
    std::fs::write(root.path().join("muse").join("auth.json"), "signed in").unwrap();
    root.finish().unwrap();
    shares();
    clashes();
    assert_eq!((read(&a), read(&b)), ("signed in".to_owned(), "signed in".to_owned()));
    let root = clean();
    std::fs::remove_file(root.path().join("muse").join("auth.json")).unwrap();
    root.finish().unwrap();
    assert!(!there(&world.shared()) && !there(&a) && !there(&b) && !there(&account));
}
