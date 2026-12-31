//! B126: how a run is signed in is the run's own, never the node's.
//!
//! An Antigravity thread on its own account and another through the
//! gateway, prepared at once from many threads (`Shared::before_run`, as
//! the engine starts their processes) while turns of either mode are taken
//! beside them: each run is given its own mode's variables and reads its
//! own mode's `settings.json`, and each is noted as it ran. System jobs of
//! either mode write nothing shared, and change no thread's mode. Codex and
//! Muse likewise read their own mode's settings (B126-FU, B126-FU2).
//!
//! Run with `cargo test -p pill-node --test run_auth`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::time::Duration;

use pill_node::engine::RunHook;
use pill_node::grants::RunAuth;
use pill_node::node::{Config, Ephemeral, Shared};
use pill_node::store::{Store, ThreadRow};
use pill_proto::wire::{AskBefore, GrantFile, GrantWrite, HarnessGrant, HarnessSettings, Settings, TurnAuth};
use pill_proto::{IdGen, ThreadId};
use serde_json::json;

const ADDRESS: &str = "http://127.0.0.1:7422";

fn shipped(name: &str) -> HarnessSettings {
    let text = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../harnesses/{name}.json"))).unwrap();
    let mut table: HarnessSettings = serde_json::from_str(&text).unwrap();
    table.models.insert("default".into(), "gemini-4-neon".into());
    table
}

fn config(data: &Path) -> Config {
    Config {
        data: data.to_path_buf(),
        hub: "hub".into(),
        key: "a-key".into(),
        node: None,
        engine_port: Some(9),
        engine_feed: "http://127.0.0.1:9".into(),
        heartbeat_ms: 15_000,
        key_file: None,
        stop_grace: Duration::from_secs(1),
        run_taken: Duration::from_secs(5),
        join: None,
    }
}

fn thread(id: ThreadId, chat: &str, folder: &Path, run_auth: RunAuth) -> ThreadRow {
    ThreadRow {
        thread: id,
        chat: chat.into(),
        title: "t".into(),
        harness: "antigravity".into(),
        model: Some("gemini-4-neon".into()),
        folder: folder.to_string_lossy().into_owned(),
        parent: None,
        token: Some("thread-token".into()),
        merge: String::new(),
        quiet_after_ms: None,
        created_at: 1,
        ask_before: AskBefore::default(),
        effort: None,
        run_auth: Some(run_auth),
    }
}

/// A leased grant of Antigravity's, as the hub sends it with a turn.
fn leased(token: &str, version: u64) -> HarnessGrant {
    let body = json!({ "token": token, "access_token": token, "token_type": "Bearer", "refresh_token": "" });
    HarnessGrant {
        harness: "antigravity".into(),
        account: "pill-router:ag-1".into(),
        version,
        expires_at: None,
        files: vec![
            GrantFile { path: "{home}/.gemini/antigravity-acp/acp_token.json".into(), write: GrantWrite::Whole { body: format!("{body:#}\n") } },
            GrantFile { path: "{home}/.gemini/antigravity-acp/settings.json".into(), write: GrantWrite::Key { key: "auth".into(), value: json!({ "type": "oauth-personal" }) } },
        ],
        revoked: false,
    }
}

struct Fixture {
    root: PathBuf,
    shared: Arc<Shared>,
    account: ThreadRow,
    api: ThreadRow,
    home: PathBuf,
    /// A working folder that is no thread's own.
    work: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("pill-node-run-auth-{name}-{}", uuid::Uuid::new_v4()));
        let (data, real, work) = (root.join("data"), root.join("real"), root.join("work"));
        for dir in [&data, &real, &work] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let order = Settings { id: "s".into(), address: Some(ADDRESS.into()), harnesses: vec![shipped("antigravity")], ..Settings::default() };
        let store = Store::open(&data.join("node.sqlite3")).unwrap();
        let shared = Arc::new(Shared::open(config(&data), store, order).unwrap());
        let mut ids = IdGen::new();
        // Each in a working folder of its own (one shared with another
        // thread gets a home of its own over its mode's: see
        // `a_thread_in_a_shared_folder_reads_its_modes_settings_through_its_own_home`).
        let own = |id: ThreadId| {
            let folder = pill_node::harness_tools::thread_own(&shared.config.paths(), id.as_str());
            std::fs::create_dir_all(&folder).unwrap();
            (id, folder)
        };
        let (id, folder) = own(ids.id(1));
        let account = thread(id, "chat-account", &folder, RunAuth::Account);
        let (id, folder) = own(ids.id(2));
        let api = thread(id, "chat-api", &folder, RunAuth::Api);
        shared.store.add_thread(&account).unwrap();
        shared.store.add_thread(&api).unwrap();
        let home = shared.config.paths().harness_home("antigravity").unwrap();
        Fixture { root, shared, account, api, home, work }
    }

    fn mode_home(&self, mode: RunAuth) -> PathBuf {
        self.home.join(".modes").join(mode.as_str()).join(".gemini")
    }

    fn take_turn(&self, auth: &TurnAuth) -> RunAuth {
        pill_node::grants::take_turn(&self.shared.config.paths(), &self.shared.settings(), "antigravity", Some(auth)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn auth_type(path: &Path) -> String {
    let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    value["auth"]["type"].as_str().unwrap().to_owned()
}

/// Test 2: two threads' runs on Antigravity, one on its own account and one
/// through the gateway, prepared at once from 8 threads (200 times each)
/// while turns of both modes are taken beside them: every run is given its
/// own thread's mode, and every note of how it ran says so.
#[test]
fn concurrent_runs_of_both_modes_each_get_their_own() {
    let fixture = Fixture::new("concurrent");
    let gateway = fixture.shared.settings().address.unwrap();
    let workers = 8;
    let rounds = 200;
    let start = Arc::new(Barrier::new(workers + 2));
    std::thread::scope(|scope| {
        for worker in 0..workers {
            let (fixture, start, gateway) = (&fixture, start.clone(), gateway.clone());
            scope.spawn(move || {
                start.wait();
                for round in 0..rounds {
                    let row = if (worker + round) % 2 == 0 { &fixture.account } else { &fixture.api };
                    let mode = row.run_auth.unwrap();
                    let extras = fixture.shared.before_run("antigravity", Some(&row.chat)).unwrap();
                    let env: &BTreeMap<String, String> = &extras.env;
                    assert_eq!(PathBuf::from(&env["GEMINI_HOME"]), fixture.mode_home(mode), "worker {worker} round {round}");
                    match mode {
                        RunAuth::Account => {
                            assert!(!env.keys().any(|name| name.starts_with("AGY_LLM_GATEWAY_") || name == "AGY_ACP_ENABLE_GATEWAY_AUTH"), "{env:?}");
                            assert_eq!(auth_type(&fixture.mode_home(mode).join("antigravity-acp/settings.json")), "oauth-personal");
                        }
                        RunAuth::Api => {
                            assert_eq!(env.get("AGY_LLM_GATEWAY_URL"), Some(&gateway), "{env:?}");
                            assert_eq!(env.get("AGY_ACP_ENABLE_GATEWAY_AUTH").map(String::as_str), Some("1"));
                            assert_eq!(auth_type(&fixture.mode_home(mode).join("antigravity-acp/settings.json")), "gateway");
                        }
                    }
                }
            });
        }
        // Turns of either mode taken meanwhile, another thread's each.
        for auth in [TurnAuth::Account { grant: Some(leased("ya29.one", 1)) }, TurnAuth::Api] {
            let (fixture, start) = (&fixture, start.clone());
            scope.spawn(move || {
                start.wait();
                for _ in 0..rounds {
                    fixture.take_turn(&auth);
                }
            });
        }
    });
    // How each run was signed in, as noted: each thread's own mode only.
    let noted = fixture.shared.store.run_modes("antigravity").unwrap();
    let of = |row: &ThreadRow| noted.iter().filter(|mode| mode.thread == row.thread.as_str()).map(|mode| mode.gateway).collect::<Vec<_>>();
    assert!(!of(&fixture.account).is_empty() && of(&fixture.account).iter().all(|gateway| !gateway), "{noted:?}");
    assert!(!of(&fixture.api).is_empty() && of(&fixture.api).iter().all(|gateway| *gateway), "{noted:?}");
    // The threads' modes are as they were.
    for row in [&fixture.account, &fixture.api] {
        assert_eq!(fixture.shared.store.thread(&row.thread).unwrap().unwrap().run_auth, row.run_auth);
    }
    assert!(!fixture.shared.config.data.join("grants/modes.json").exists());
}

/// Every file and link under `root`, by its path: a file's bytes, a link's
/// target (never followed).
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut seen = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(at) = stack.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&at) else { continue };
        if meta.file_type().is_symlink() {
            seen.insert(at.clone(), std::fs::read_link(&at).unwrap().into_os_string().into_encoded_bytes());
        } else if meta.is_dir() {
            seen.insert(at.clone(), Vec::new());
            stack.extend(std::fs::read_dir(&at).unwrap().map(|entry| entry.unwrap().path()));
        } else {
            seen.insert(at.clone(), std::fs::read(&at).unwrap());
        }
    }
    seen
}

/// Test 3: system jobs of either mode (a bare Antigravity job's home of its
/// own) change nothing of the shared home or of either mode's home (the
/// grant an Account job carries is written before, as it signs in), and no
/// thread's mode.
#[test]
fn system_jobs_of_either_mode_change_nothing_shared() {
    let fixture = Fixture::new("jobs");
    // Both modes' homes as threads' runs make them.
    for row in [&fixture.account, &fixture.api] {
        fixture.shared.before_run("antigravity", Some(&row.chat)).unwrap();
    }
    // The Account job's grant, written as it signs in (`ask::sign_in`).
    assert_eq!(fixture.take_turn(&TurnAuth::Account { grant: Some(leased("ya29.job", 3)) }), RunAuth::Account);
    let api_job_mode = fixture.take_turn(&TurnAuth::Api);
    let before = snapshot(&fixture.home);
    let jobs = fixture.shared.config.data.join("ephemeral");
    for (chat, mode, token) in [("job-api", api_job_mode, Some("job-token")), ("job-account", RunAuth::Account, None)] {
        let folder = jobs.join(chat);
        let job = Ephemeral { harness: "antigravity".into(), model: Some("gemini-4-neon".into()), token: token.map(str::to_owned), system: "x".into(), folder: folder.clone(), auth: mode, ..Ephemeral::default() };
        fixture.shared.set_ephemeral(chat, job);
        let extras = fixture.shared.before_run("antigravity", Some(chat)).unwrap();
        fixture.shared.forget_ephemeral(chat);
        let acp = folder.join("home/.gemini/antigravity-acp");
        assert_eq!(PathBuf::from(&extras.env["GEMINI_HOME"]), folder.join("home/.gemini"), "{chat}: a home of its own");
        let wanted = if mode == RunAuth::Account { "oauth-personal" } else { "gateway" };
        assert_eq!(auth_type(&acp.join("settings.json")), wanted, "{chat}");
        assert_eq!(acp.join("acp_token.json").is_file(), mode == RunAuth::Account, "{chat}: a sign-in on its own account alone");
        assert_eq!(extras.env.contains_key("AGY_LLM_GATEWAY_URL"), mode == RunAuth::Api, "{chat}");
    }
    assert_eq!(snapshot(&fixture.home), before, "nothing of the shared home or the modes' homes changed");
    for row in [&fixture.account, &fixture.api] {
        assert_eq!(fixture.shared.store.thread(&row.thread).unwrap().unwrap().run_auth, row.run_auth);
    }
    assert!(!fixture.shared.config.data.join("grants/modes.json").exists());
}

/// A thread whose working folder is not its own is given a home of its own
/// (`GEMINI_HOME` in its overlay) that reads everything of its mode's home:
/// its mode's `settings.json` whichever mode its turn is in, moving with it.
#[test]
fn a_thread_in_a_shared_folder_reads_its_modes_settings_through_its_own_home() {
    let fixture = Fixture::new("overlay");
    let id: ThreadId = IdGen::new().id(9);
    let row = thread(id, "chat-shared", &fixture.work, RunAuth::Account);
    fixture.shared.store.add_thread(&row).unwrap();
    for mode in [RunAuth::Account, RunAuth::Api, RunAuth::Account] {
        fixture.shared.store.set_run_auth(&row.thread, mode).unwrap();
        let extras = fixture.shared.before_run("antigravity", Some(&row.chat)).unwrap();
        let home = PathBuf::from(&extras.env["GEMINI_HOME"]);
        assert_ne!(home, fixture.mode_home(mode), "a home of the thread's own");
        let wanted = if mode == RunAuth::Account { "oauth-personal" } else { "gateway" };
        assert_eq!(auth_type(&home.join("antigravity-acp/settings.json")), wanted, "{mode:?}");
        assert_eq!(auth_type(&fixture.mode_home(mode).join("antigravity-acp/settings.json")), wanted, "{mode:?}");
    }
}

/// Sets `at`'s time `by` seconds before now: far enough apart that a file
/// system's coarse clock never makes two times the same.
fn aged(at: &Path, by: u64) {
    let then = std::time::SystemTime::now() - Duration::from_secs(by);
    std::fs::File::options().write(true).open(at).unwrap().set_modified(then).unwrap();
}

/// B126 P2-1: a thread in a shared folder reads its sign-in through its own
/// home only on its own account. A sign-in agy renewed there is kept as the
/// grants' shared one (never moved onto its mode's home's link to it), and
/// once the thread runs through the gateway, no sign-in is in its own home
/// or in the gateway's mode home, whatever agy left there. Its settings.json
/// is always a link to its run's mode home's, never agy's own (P2-B).
#[test]
fn a_thread_in_a_shared_folder_never_carries_a_sign_in_into_the_gateways_home() {
    let fixture = Fixture::new("overlay-sign-in");
    let id: ThreadId = IdGen::new().id(10);
    let row = thread(id, "chat-shared-sign-in", &fixture.work, RunAuth::Account);
    fixture.shared.store.add_thread(&row).unwrap();
    let shared_token = fixture.home.join(".gemini/antigravity-acp/acp_token.json");
    let is_link = |at: &Path| std::fs::symlink_metadata(at).is_ok_and(|meta| meta.file_type().is_symlink());
    let nothing_at = |at: &Path| std::fs::symlink_metadata(at).is_err();
    let run = |mode: RunAuth| {
        fixture.shared.store.set_run_auth(&row.thread, mode).unwrap();
        PathBuf::from(&fixture.shared.before_run("antigravity", Some(&row.chat)).unwrap().env["GEMINI_HOME"])
    };
    // agy renews its sign-in as it writes one: beside, renamed onto the link.
    let agy_writes = |home: &Path, body: &str| {
        let beside = home.join("antigravity-acp/.acp_token.json.tmp");
        std::fs::write(&beside, body).unwrap();
        std::fs::rename(&beside, home.join("antigravity-acp/acp_token.json")).unwrap();
    };

    // On its own account (the node's own sign-in, no grant held): linked.
    std::fs::create_dir_all(shared_token.parent().unwrap()).unwrap();
    std::fs::write(&shared_token, "own").unwrap();
    aged(&shared_token, 60);
    let home = run(RunAuth::Account);
    assert_ne!(home, fixture.mode_home(RunAuth::Account), "a home of the thread's own");
    let token = home.join("antigravity-acp/acp_token.json");
    assert!(is_link(&token));
    assert_eq!(std::fs::read_to_string(&token).unwrap(), "own");
    // Renewed by agy in the thread's home: kept as the shared one, the
    // account mode home's link to it left a link.
    agy_writes(&home, "renewed");
    assert_eq!(run(RunAuth::Account), home);
    assert!(is_link(&token), "linked again");
    assert_eq!(std::fs::read_to_string(&shared_token).unwrap(), "renewed");
    let account_token = fixture.mode_home(RunAuth::Account).join("antigravity-acp/acp_token.json");
    assert!(is_link(&account_token), "the account mode home's link is never written over");
    assert_eq!(std::fs::read_to_string(&account_token).unwrap(), "renewed");

    // agy writes one again, and the thread's next turn is through the
    // gateway: none in its own home, none in the gateway's mode home.
    agy_writes(&home, "left by agy");
    let api_token = fixture.mode_home(RunAuth::Api).join("antigravity-acp/acp_token.json");
    for round in 0..2 {
        assert_eq!(run(RunAuth::Api), home, "round {round}");
        assert!(nothing_at(&token), "round {round}: no sign-in in the thread's own home");
        assert!(nothing_at(&api_token), "round {round}: no sign-in in the gateway's mode home");
    }
    assert_eq!(std::fs::read_to_string(&shared_token).unwrap(), "renewed", "the grants' own untouched");
    assert!(is_link(&account_token));
    // Back on its own account: linked again.
    run(RunAuth::Account);
    assert!(is_link(&token));
    assert_eq!(std::fs::read_to_string(&token).unwrap(), "renewed");

    // B126 P2-B: agy writes its settings.json anew as it signs in, over the
    // link in the thread's own home. Newer than the other mode's home's
    // (written there only where it reads otherwise), it is never carried
    // into it: the overlay's entry is a link to the run's mode home's again.
    let settings = home.join("antigravity-acp/settings.json");
    let mode_settings = |mode: RunAuth| fixture.mode_home(mode).join("antigravity-acp/settings.json");
    assert_eq!(std::fs::read_link(&settings).unwrap(), mode_settings(RunAuth::Account), "a link to its mode's home's");
    let agy_signs_in = |body: &str| {
        let beside = home.join("antigravity-acp/.settings.json.tmp");
        std::fs::write(&beside, body).unwrap();
        std::fs::rename(&beside, &settings).unwrap();
    };
    // On its account, then through the gateway.
    aged(&mode_settings(RunAuth::Api), 600);
    agy_signs_in("{\"auth\":{\"type\":\"oauth-personal\"}}\n");
    assert!(!is_link(&settings), "agy's own file over the link");
    assert_eq!(run(RunAuth::Api), home);
    assert_eq!(auth_type(&mode_settings(RunAuth::Api)), "gateway", "the gateway's mode home keeps its own settings");
    assert!(is_link(&settings));
    assert_eq!(std::fs::read_link(&settings).unwrap(), mode_settings(RunAuth::Api), "a link to the gateway's mode home's");
    assert_eq!(auth_type(&settings), "gateway");
    assert_eq!(auth_type(&mode_settings(RunAuth::Account)), "oauth-personal");
    // Through the gateway, then on its account again.
    aged(&mode_settings(RunAuth::Account), 600);
    agy_signs_in("{\"auth\":{\"type\":\"gateway\"}}\n");
    assert_eq!(run(RunAuth::Account), home);
    assert_eq!(auth_type(&mode_settings(RunAuth::Account)), "oauth-personal", "the account's mode home keeps its own settings");
    assert_eq!(std::fs::read_link(&settings).unwrap(), mode_settings(RunAuth::Account), "a link to the account's mode home's");
    assert_eq!(auth_type(&mode_settings(RunAuth::Api)), "gateway");
}

/// B126-FU: Codex's per-mode `CODEX_HOME`. A node with Codex's shipped
/// settings, a thread on its own account and another through the gateway.
struct CodexFixture {
    root: PathBuf,
    shared: Arc<Shared>,
    account: ThreadRow,
    api: ThreadRow,
    home: PathBuf,
}

impl CodexFixture {
    fn new(name: &str) -> CodexFixture {
        CodexFixture::of("codex", name)
    }

    /// Codex's, or Codex Security's (`harness`): both keep per-mode homes.
    fn of(harness: &str, name: &str) -> CodexFixture {
        let root = std::env::temp_dir().join(format!("pill-node-run-auth-{harness}-{name}-{}", uuid::Uuid::new_v4()));
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let mut codex = shipped(harness);
        codex.models.insert("default".into(), "gpt-6-sol".into());
        let order = Settings { id: "s".into(), address: Some(ADDRESS.into()), harnesses: vec![codex], ..Settings::default() };
        let store = Store::open(&data.join("node.sqlite3")).unwrap();
        let shared = Arc::new(Shared::open(config(&data), store, order).unwrap());
        let mut ids = IdGen::new();
        let mut row = |n: i64, chat: &str, mode: RunAuth| {
            let id: ThreadId = ids.id(n);
            let folder = pill_node::harness_tools::thread_own(&shared.config.paths(), id.as_str());
            std::fs::create_dir_all(&folder).unwrap();
            ThreadRow { harness: harness.into(), model: Some("gpt-6-sol".into()), ..thread(id, chat, &folder, mode) }
        };
        let account = row(1, "chat-codex-account", RunAuth::Account);
        let api = row(2, "chat-codex-api", RunAuth::Api);
        shared.store.add_thread(&account).unwrap();
        shared.store.add_thread(&api).unwrap();
        let home = shared.config.paths().harness_home(harness).unwrap();
        CodexFixture { root, shared, account, api, home }
    }

    fn mode_home(&self, mode: RunAuth) -> PathBuf {
        self.home.join(".modes").join(mode.as_str())
    }

    fn provider(&self, mode: RunAuth) -> String {
        let config: toml_edit::DocumentMut = std::fs::read_to_string(self.mode_home(mode).join("config.toml")).unwrap().parse().unwrap();
        config["model_provider"].as_str().unwrap().to_owned()
    }
}

impl Drop for CodexFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// B126-FU: Codex runs on its own account and through the gateway,
/// prepared at once from 8 threads (200 times each) while turns of both
/// modes are taken beside them: every run is pointed at its own mode's
/// home (`CODEX_HOME`), which reads its own mode's provider, its
/// databases at the shared home (`CODEX_SQLITE_HOME`), no sign-in in the
/// gateway's home, and every note of how it ran says its own mode. The
/// shared home's `config.toml` is never written.
#[test]
fn concurrent_codex_runs_of_both_modes_each_read_their_own_config() {
    let fixture = CodexFixture::new("concurrent");
    std::fs::create_dir_all(&fixture.home).unwrap();
    std::fs::write(fixture.home.join("auth.json"), r#"{"tokens":{"access_token":"a","refresh_token":""}}"#).unwrap();
    let workers = 8;
    let rounds = 200;
    let start = Arc::new(Barrier::new(workers + 2));
    std::thread::scope(|scope| {
        for worker in 0..workers {
            let (fixture, start) = (&fixture, start.clone());
            scope.spawn(move || {
                start.wait();
                for round in 0..rounds {
                    let row = if (worker + round) % 2 == 0 { &fixture.account } else { &fixture.api };
                    let mode = row.run_auth.unwrap();
                    let extras = fixture.shared.before_run("codex", Some(&row.chat)).unwrap();
                    let env: &BTreeMap<String, String> = &extras.env;
                    assert_eq!(PathBuf::from(&env["CODEX_HOME"]), fixture.mode_home(mode), "worker {worker} round {round}");
                    assert_eq!(PathBuf::from(&env["CODEX_SQLITE_HOME"]), fixture.home, "worker {worker} round {round}");
                    match mode {
                        RunAuth::Account => {
                            assert!(!env.contains_key("PILL_MODEL_KEY"), "{env:?}");
                            assert_eq!(fixture.provider(mode), "openai", "worker {worker} round {round}");
                        }
                        RunAuth::Api => {
                            assert_eq!(env.get("PILL_MODEL_KEY").map(String::as_str), Some("thread-token"));
                            assert_eq!(fixture.provider(mode), "pill", "worker {worker} round {round}");
                        }
                    }
                    assert!(std::fs::symlink_metadata(fixture.mode_home(RunAuth::Api).join("auth.json")).is_err(), "worker {worker} round {round}: no sign-in through the gateway");
                }
            });
        }
        for auth in [TurnAuth::Account { grant: None }, TurnAuth::Api] {
            let (fixture, start) = (&fixture, start.clone());
            scope.spawn(move || {
                start.wait();
                for _ in 0..rounds {
                    pill_node::grants::take_turn(&fixture.shared.config.paths(), &fixture.shared.settings(), "codex", Some(&auth)).unwrap();
                }
            });
        }
    });
    let noted = fixture.shared.store.run_modes("codex").unwrap();
    let of = |row: &ThreadRow| noted.iter().filter(|mode| mode.thread == row.thread.as_str()).map(|mode| mode.gateway).collect::<Vec<_>>();
    assert!(!of(&fixture.account).is_empty() && of(&fixture.account).iter().all(|gateway| !gateway), "{noted:?}");
    assert!(!of(&fixture.api).is_empty() && of(&fixture.api).iter().all(|gateway| *gateway), "{noted:?}");
    for row in [&fixture.account, &fixture.api] {
        assert_eq!(fixture.shared.store.thread(&row.thread).unwrap().unwrap().run_auth, row.run_auth);
    }
    assert!(!fixture.home.join("config.toml").exists(), "the shared home's config.toml is never written");
    assert_eq!(std::fs::read_to_string(fixture.mode_home(RunAuth::Account).join("auth.json")).unwrap(), std::fs::read_to_string(fixture.home.join("auth.json")).unwrap());
}

/// B126-FU: a thread that moves from the gateway to its own account keeps
/// its session: a rollout Codex wrote through the gateway's mode home is
/// the very file the account's mode home reads, kept in the shared home's
/// `sessions` where the node indexes it. Codex itself finding it across
/// the modes is [`live_codex_finds_a_gateway_session_from_either_modes_home`]
/// (`PILL_LIVE_CODEX=1`, `--ignored`).
#[cfg(unix)]
#[test]
fn a_codex_session_written_in_one_mode_resumes_in_the_other() {
    use std::os::unix::fs::MetadataExt;
    let fixture = CodexFixture::new("resume");
    for row in [&fixture.api, &fixture.account] {
        fixture.shared.before_run("codex", Some(&row.chat)).unwrap();
    }
    let rel = "sessions/2026/12/18/rollout-2026-12-18T00-00-00-0193d1f4-0000-7000-8000-000000000001.jsonl";
    let written = fixture.mode_home(RunAuth::Api).join(rel);
    std::fs::create_dir_all(written.parent().unwrap()).unwrap();
    std::fs::write(&written, "{\"type\":\"session_meta\"}\n").unwrap();
    let read = fixture.mode_home(RunAuth::Account).join(rel);
    let canonical = fixture.home.join(rel);
    assert_eq!(std::fs::read_to_string(&read).unwrap(), "{\"type\":\"session_meta\"}\n");
    let ino = |at: &Path| std::fs::metadata(at).unwrap().ino();
    assert_eq!(ino(&written), ino(&read), "one file, whichever mode's home reads it");
    assert_eq!(ino(&read), ino(&canonical));
    assert_eq!(std::fs::canonicalize(&read).unwrap(), std::fs::canonicalize(&canonical).unwrap());
    assert!(canonical.is_file() && !std::fs::symlink_metadata(&canonical).unwrap().file_type().is_symlink(), "kept in the shared home's sessions, where the node indexes it");
    // The account's mode home lists it where Codex looks for it.
    let listed: Vec<String> = std::fs::read_dir(fixture.mode_home(RunAuth::Account).join("sessions/2026/12/18")).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].ends_with("-0193d1f4-0000-7000-8000-000000000001.jsonl"));
}

/// B126-FU: Codex read-only and warm consults in either mode read the
/// settings of their run's mode home (the shared home holding none), drop
/// its MCP servers, keep its provider, are given the shared sign-in only
/// off the gateway, and keep their home and databases in a home of the
/// job's own; nothing shared is written for them.
#[test]
fn codex_consults_of_either_mode_read_their_modes_settings_in_a_home_of_their_own() {
    let fixture = CodexFixture::new("consults");
    let mut order = fixture.shared.raw_settings();
    order.mcp_servers = vec![pill_proto::McpServer { name: "docs".into(), target: "https://docs.example/mcp".into(), on: true, projects: Vec::new() }];
    fixture.shared.set_settings(order);
    // Both modes' homes as threads' runs make them, the node's MCP servers
    // merged in.
    for row in [&fixture.account, &fixture.api] {
        fixture.shared.before_run("codex", Some(&row.chat)).unwrap();
    }
    std::fs::write(fixture.home.join("auth.json"), r#"{"tokens":{"access_token":"a","refresh_token":""}}"#).unwrap();
    for mode in [RunAuth::Account, RunAuth::Api] {
        assert!(std::fs::read_to_string(fixture.mode_home(mode).join("config.toml")).unwrap().contains("[mcp_servers"), "{mode:?}");
    }
    assert!(!fixture.home.join("config.toml").exists());
    let before = snapshot(&fixture.home);
    let jobs = fixture.shared.config.data.join("ephemeral");
    for (kind, keep_session) in [("read-only", false), ("warm", true)] {
        for mode in [RunAuth::Account, RunAuth::Api] {
            let chat = format!("job-codex-{kind}-{}", mode.as_str());
            let folder = jobs.join(&chat);
            let token = (mode == RunAuth::Api).then(|| "job-token".to_owned());
            let read_only_thread = (!keep_session).then(|| fixture.api.thread.clone());
            let job = Ephemeral { harness: "codex".into(), model: Some("gpt-6-sol".into()), token, system: "Answer the agent.".into(), folder: folder.clone(), auth: mode, read_only_thread, keep_session, ..Ephemeral::default() };
            fixture.shared.set_ephemeral(&chat, job);
            let extras = fixture.shared.before_run("codex", Some(&chat)).unwrap_or_else(|why| panic!("{chat}: {why}"));
            fixture.shared.forget_ephemeral(&chat);
            let home = folder.join(pill_node::ask::HOME_DIR);
            assert_eq!(PathBuf::from(&extras.env["CODEX_HOME"]), home, "{chat}");
            assert_eq!(PathBuf::from(&extras.env["CODEX_SQLITE_HOME"]), home, "{chat}: never the shared home's databases");
            let config: toml_edit::DocumentMut = std::fs::read_to_string(home.join("config.toml")).unwrap().parse().unwrap();
            let wanted = if mode == RunAuth::Account { "openai" } else { "pill" };
            assert_eq!(config["model_provider"].as_str(), Some(wanted), "{chat}: its run's mode's provider");
            assert!(config.get("mcp_servers").is_none(), "{chat}: no MCP server");
            assert_eq!(home.join("auth.json").is_file(), mode == RunAuth::Account, "{chat}: the shared sign-in off the gateway alone");
            let _ = std::fs::remove_dir_all(&folder);
        }
    }
    assert_eq!(snapshot(&fixture.home), before, "nothing of the shared home or the modes' homes changed");
}

/// B126-FU3: Codex Security's mode homes are Codex's, so a thread moved
/// between sign-in modes resumes (or is forked, `zeron_harness::codex`)
/// the same way in either harness: the gateway's home names `pill` and
/// configures it, the account's names `openai` and never configures `pill`
/// (a resumed gateway thread is refused there, never run on the gateway's
/// provider with the account's sign-in), the sign-in is the account's
/// alone, and both read one `sessions`, one `archived_sessions` and one
/// set of databases, the shared home's.
#[test]
fn codex_security_mode_homes_keep_codexs_cross_mode_parity() {
    for harness in ["codex", "codex-security"] {
        let fixture = CodexFixture::of(harness, "parity");
        std::fs::create_dir_all(&fixture.home).unwrap();
        std::fs::write(fixture.home.join("auth.json"), r#"{"tokens":{"access_token":"a","refresh_token":""}}"#).unwrap();
        for row in [&fixture.api, &fixture.account] {
            let mode = row.run_auth.unwrap();
            let env = fixture.shared.before_run(harness, Some(&row.chat)).unwrap().env;
            assert_eq!(PathBuf::from(&env["CODEX_HOME"]), fixture.mode_home(mode), "{harness} {mode:?}");
            assert_eq!(PathBuf::from(&env["CODEX_SQLITE_HOME"]), fixture.home, "{harness} {mode:?}: the shared home's databases");
            assert_eq!(env.get("PILL_MODEL_KEY").map(String::as_str), (mode == RunAuth::Api).then_some("thread-token"), "{harness} {mode:?}");
        }
        let config = |mode: RunAuth| -> toml_edit::DocumentMut { std::fs::read_to_string(fixture.mode_home(mode).join("config.toml")).unwrap().parse().unwrap() };
        let (api, account) = (config(RunAuth::Api), config(RunAuth::Account));
        assert_eq!(api["model_provider"].as_str(), Some("pill"), "{harness}");
        assert_eq!(account["model_provider"].as_str(), Some("openai"), "{harness}");
        assert!(api.get("model_providers").and_then(|providers| providers.get("pill")).is_some(), "{harness}: the gateway's provider configured in its home");
        assert!(account.get("model_providers").and_then(|providers| providers.get("pill")).is_none(), "{harness}: never the gateway's provider in the account's home");
        assert!(account.get("model_providers").is_none(), "{harness}: no custom provider of any kind in the account's home");
        assert!(std::fs::symlink_metadata(fixture.mode_home(RunAuth::Api).join("auth.json")).is_err(), "{harness}: no sign-in through the gateway");
        assert!(fixture.mode_home(RunAuth::Account).join("auth.json").is_file(), "{harness}: the account's sign-in");
        for name in ["sessions", "archived_sessions"] {
            let shared = std::fs::canonicalize(fixture.home.join(name)).unwrap();
            for mode in [RunAuth::Api, RunAuth::Account] {
                assert_eq!(std::fs::canonicalize(fixture.mode_home(mode).join(name)).unwrap(), shared, "{harness} {mode:?}: one {name}, the shared home's");
            }
        }
        // A thread archived through one mode is unarchived through the other.
        let rel = "archived_sessions/rollout-2026-12-21T00-00-00-0193d1f4-0000-7000-8000-000000000002.jsonl";
        std::fs::write(fixture.mode_home(RunAuth::Api).join(rel), "{\"type\":\"session_meta\"}\n").unwrap();
        assert_eq!(std::fs::read_to_string(fixture.mode_home(RunAuth::Account).join(rel)).unwrap(), "{\"type\":\"session_meta\"}\n", "{harness}");
    }
}

/// A `codex app-server` of the test's, run with a run's variables: one
/// JSON-RPC line at a time.
struct AppServer {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    lines: std::sync::mpsc::Receiver<serde_json::Value>,
}

impl AppServer {
    fn start(codex: &Path, env: &BTreeMap<String, String>, cwd: &Path) -> AppServer {
        use std::io::BufRead;
        let mut child = std::process::Command::new(codex)
            .arg("app-server")
            .envs(env)
            .current_dir(cwd)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("codex app-server starts");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (send, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&line)
                    && send.send(value).is_err()
                {
                    return;
                }
            }
        });
        let mut server = AppServer { child, stdin, lines };
        server.call(0, "initialize", json!({ "clientInfo": { "name": "pill-node-test", "version": "0" } }));
        server.send(json!({ "method": "initialized" }));
        server
    }

    fn send(&mut self, message: serde_json::Value) {
        use std::io::Write;
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
    }

    /// The answer to request `id`, within a minute.
    fn call(&mut self, id: u64, method: &str, params: serde_json::Value) -> serde_json::Value {
        self.send(json!({ "id": id, "method": method, "params": params }));
        let until = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            let value = self.lines.recv_timeout(left).unwrap_or_else(|err| panic!("{method}: no answer ({err})"));
            if value.get("id").and_then(serde_json::Value::as_u64) == Some(id) && value.get("method").is_none() {
                return value;
            }
        }
    }
}

impl Drop for AppServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Where `name` is on `PATH`, if anywhere.
fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(name)).find(|at| at.is_file())
}

/// Every file under `dir` whose name holds `part`.
fn files_named(dir: &Path, part: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else { continue };
        for entry in entries.map_while(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if entry.file_name().to_string_lossy().contains(part) {
                found.push(path);
            }
        }
    }
    found
}

/// B126-FU, live: where `codex` is on `PATH`, a thread Codex itself started
/// through the gateway's mode home (its first turn begun, which writes its
/// rollout; the gateway's address leads nowhere, so no request reaches a
/// model) is found from the shared home by a later process of either mode:
/// a new gateway process resumes it, its rollout the shared home's
/// `sessions`' own; the account's mode home finds it too (never "no
/// rollout found"). Codex's databases are in the shared home alone
/// (`CODEX_SQLITE_HOME`), never in a mode home. Verified on
/// `codex-cli 0.178.0`, which refuses the account's resume of a gateway
/// thread only because the account's `config.toml` names no `pill`
/// provider (`modelProviderNotConfigured`, the shipped settings' own, not
/// the mode homes'): a later Codex that resumes it is taken as well. The
/// harness forking such a thread onto the mode's provider, end to end, is
/// [`live_codex_harness_forks_a_thread_across_sign_in_modes`].
/// Starts the real `codex app-server`, so only when asked:
/// `PILL_LIVE_CODEX=1 cargo test -p pill-node --test run_auth -- --ignored live_codex`.
#[test]
#[ignore = "starts the real codex app-server (on the PATH): PILL_LIVE_CODEX=1"]
fn live_codex_finds_a_gateway_session_from_either_modes_home() {
    if std::env::var_os("PILL_LIVE_CODEX").is_none() {
        eprintln!("PILL_LIVE_CODEX is not set: the live resume is skipped");
        return;
    }
    let Some(codex) = on_path("codex") else {
        eprintln!("codex is not on PATH: the live resume is skipped");
        return;
    };
    let fixture = CodexFixture::new("live-resume");
    let mut order = fixture.shared.raw_settings();
    order.address = Some("http://127.0.0.1:9".into());
    fixture.shared.set_settings(order);
    let api_env = fixture.shared.before_run("codex", Some(&fixture.api.chat)).unwrap().env;
    // A sign-in for the account's runs (an API key: nothing to renew).
    std::fs::write(fixture.home.join("auth.json"), r#"{"OPENAI_API_KEY":"sk-pill-node-test"}"#).unwrap();
    let account_env = fixture.shared.before_run("codex", Some(&fixture.account.chat)).unwrap().env;
    assert_eq!(PathBuf::from(&api_env["CODEX_HOME"]), fixture.mode_home(RunAuth::Api));
    assert_eq!(PathBuf::from(&account_env["CODEX_HOME"]), fixture.mode_home(RunAuth::Account));
    let work = fixture.root.join("work");
    std::fs::create_dir_all(&work).unwrap();

    let id = {
        let mut api = AppServer::start(&codex, &api_env, &work);
        let started = api.call(1, "thread/start", json!({ "cwd": work }));
        let id = started["result"]["thread"]["id"].as_str().unwrap_or_else(|| panic!("thread/start: {started}")).to_owned();
        let turn = api.call(2, "turn/start", json!({ "threadId": id, "input": [{ "type": "text", "text": "hello" }] }));
        assert!(turn.get("result").is_some(), "turn/start: {turn}");
        // Its rollout is written as the turn starts, through the gateway
        // mode home's link, into the shared home. Codex makes the file
        // before it writes its first line: the process is killed only once
        // a whole line is in it, else a resume reads an empty rollout.
        let until = std::time::Instant::now() + Duration::from_secs(60);
        let written = || files_named(&fixture.home.join("sessions"), &id).iter().any(|at| std::fs::read(at).is_ok_and(|body| body.contains(&b'\n')));
        while !written() {
            assert!(std::time::Instant::now() < until, "no rollout of {id} with a whole line in the shared home's sessions");
            std::thread::sleep(Duration::from_millis(200));
        }
        id
    };
    let rollouts = files_named(&fixture.home.join("sessions"), &id);
    assert_eq!(rollouts.len(), 1, "{rollouts:?}");

    // A later gateway process: resumed, from the shared home's rollout.
    let mut again = AppServer::start(&codex, &api_env, &work);
    let resumed = again.call(3, "thread/resume", json!({ "threadId": id }));
    assert_eq!(resumed["result"]["thread"]["id"].as_str(), Some(id.as_str()), "thread/resume on the gateway's mode home: {resumed}");
    let path = PathBuf::from(resumed["result"]["thread"]["path"].as_str().unwrap_or_default());
    assert_eq!(std::fs::canonicalize(&path).unwrap(), std::fs::canonicalize(&rollouts[0]).unwrap(), "the shared home's rollout");
    drop(again);
    // The account's mode home finds it in the shared state and sessions.
    let mut account = AppServer::start(&codex, &account_env, &work);
    let resumed = account.call(4, "thread/resume", json!({ "threadId": id }));
    match resumed.get("result") {
        Some(result) => assert_eq!(result["thread"]["id"].as_str(), Some(id.as_str()), "{resumed}"),
        None => {
            assert_eq!(resumed["error"]["data"]["type"].as_str(), Some("modelProviderNotConfigured"), "found, refused only for its provider: {resumed}");
            assert_eq!(resumed["error"]["data"]["modelProvider"].as_str(), Some("pill"), "{resumed}");
        }
    }
    drop(account);
    assert!(!files_named(&fixture.home, "state_5.sqlite").is_empty(), "Codex's state in the shared home");
    for mode in [RunAuth::Api, RunAuth::Account] {
        let databases: Vec<PathBuf> = std::fs::read_dir(fixture.mode_home(mode)).unwrap().map_while(Result::ok).map(|entry| entry.path()).filter(|path| path.to_string_lossy().contains(".sqlite")).collect();
        assert!(databases.is_empty(), "{mode:?}: no database in a mode home: {databases:?}");
    }
}

/// What a loopback model endpoint ([`Stub`]) was asked.
#[derive(Clone, Debug)]
struct Hit {
    method: String,
    path: String,
    bearer: Option<String>,
    body: Vec<u8>,
}

impl Hit {
    fn is_turn(&self) -> bool {
        self.method == "POST" && self.path.split('?').next().is_some_and(|path| path.ends_with("/responses"))
    }

    fn says(&self, text: &str) -> bool {
        self.body.windows(text.len()).any(|window| window == text.as_bytes())
    }
}

/// A model endpoint on loopback: every request noted; `POST …/responses`
/// answered with one short assistant message (server-sent events), anything
/// else (a WebSocket upgrade, a model list) `404`. One request per
/// connection.
struct Stub {
    url: String,
    hits: Hits,
}

/// A [`Stub`]'s requests, shared with the threads that serve them.
type Hits = Arc<std::sync::Mutex<Vec<Hit>>>;

impl Stub {
    fn start(name: &'static str) -> Stub {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(std::sync::Mutex::new(Vec::new()));
        let noted = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let noted = noted.clone();
                std::thread::spawn(move || {
                    if let Some(hit) = Stub::serve(name, stream) {
                        noted.lock().unwrap().push(hit);
                    }
                });
            }
        });
        STUBS.lock().unwrap().push((name, hits.clone()));
        Stub { url, hits }
    }

    fn serve(name: &str, stream: std::net::TcpStream) -> Option<Hit> {
        use std::io::{BufRead, Read, Write};
        stream.set_read_timeout(Some(Duration::from_secs(30))).ok()?;
        let mut reader = std::io::BufReader::new(stream.try_clone().ok()?);
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let mut parts = line.split_whitespace();
        let (method, path) = (parts.next()?.to_owned(), parts.next()?.to_owned());
        let (mut length, mut bearer) = (0usize, None);
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).ok()? == 0 || header.trim().is_empty() {
                break;
            }
            let (key, value) = header.split_once(':')?;
            match key.trim().to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse().ok()?,
                "authorization" => bearer = value.trim().strip_prefix("Bearer ").map(str::to_owned),
                _ => {}
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        let hit = Hit { method, path, bearer, body };
        let mut stream = stream;
        if hit.is_turn() {
            let id = format!("resp_{name}_{}", uuid::Uuid::new_v4().simple());
            let events = [
                json!({ "type": "response.created", "response": { "id": id } }),
                json!({ "type": "response.output_item.done", "item": { "type": "message", "role": "assistant", "id": format!("msg_{id}"), "content": [{ "type": "output_text", "text": format!("answered by {name}") }] } }),
                json!({ "type": "response.completed", "response": { "id": id, "usage": { "input_tokens": 1, "input_tokens_details": null, "output_tokens": 1, "output_tokens_details": null, "total_tokens": 2 } } }),
            ];
            let mut out = String::from("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n");
            for event in events {
                out.push_str(&format!("event: {}\ndata: {event}\n\n", event["type"].as_str().unwrap()));
            }
            let _ = stream.write_all(out.as_bytes());
        } else {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        let _ = stream.flush();
        let _ = stream.shutdown(std::net::Shutdown::Both);
        Some(hit)
    }

    /// The turns it was asked for, in order.
    fn turns(&self) -> Vec<Hit> {
        self.hits.lock().unwrap().iter().filter(|hit| hit.is_turn()).cloned().collect()
    }
}

/// A ChatGPT sign-in of the test's own (unsigned tokens that never expire,
/// just refreshed): Codex's account mode signs in with ChatGPT alone
/// (`forced_login_method = "chatgpt"`), and sends its access token.
fn chatgpt_sign_in(access_claim: &str) -> (String, String) {
    use base64::Engine;
    let part = |value: serde_json::Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string());
    let claims = json!({ "email": "run-auth@example.com", "exp": 4_102_444_800u64, "https://api.openai.com/auth": { "chatgpt_plan_type": "pro", "chatgpt_account_id": "acc-run-auth", "chatgpt_user_id": "user-run-auth" } });
    let token = |claims: serde_json::Value| format!("{}.{}.sig", part(json!({ "alg": "none", "typ": "JWT" })), part(claims));
    let mut access = claims.clone();
    access["sub"] = json!(access_claim);
    let access = token(access);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    // RFC 3339, UTC: the Unix day as a civil date (days-from-civil, inverted).
    let (days, secs) = ((now / 86_400) as i64, now % 86_400);
    let shifted = days + 719_468;
    let (era, day_of_era) = (shifted.div_euclid(146_097), shifted.rem_euclid(146_097));
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let refreshed = format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs / 60 % 60, secs % 60);
    let auth = json!({ "OPENAI_API_KEY": null, "tokens": { "id_token": token(claims), "access_token": access, "refresh_token": "refresh-run-auth", "account_id": "acc-run-auth" }, "last_refresh": refreshed });
    (auth.to_string(), access)
}

/// One run of the real Codex harness (`zeron_harness::CodexHarness`) with
/// a run's variables, to its end.
async fn live_run(codex: &Path, env: &BTreeMap<String, String>, cwd: &Path, prompt: &str, resume: Option<&str>) -> Vec<zeron_proto::AgentEvent> {
    use futures::StreamExt;
    use zeron_harness::Harness;
    let request = zeron_proto::RunRequest {
        mcp: None,
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: None,
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: cwd.to_string_lossy().into_owned(),
        sandbox: zeron_proto::SandboxLevel::ReadOnly,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: resume.map(str::to_owned),
        env: env.clone(),
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    };
    // No steering: the session ends with its one turn.
    let (steer, steering) = tokio::sync::mpsc::channel(1);
    drop(steer);
    let controls = zeron_harness::RunControls {
        realtime: None,
        execution_lease: None,
        // No question is answered: a dropped sender is a decline.
        request_input: Box::new(|_: Vec<zeron_proto::UserInputQuestion>| tokio::sync::oneshot::channel::<Vec<zeron_proto::UserInputAnswer>>().1),
        steering,
        interrupt: zeron_harness::CancellationToken::new(),
        turn: Default::default(),
    };
    let harness = zeron_harness::CodexHarness::new().with_executable(codex.to_path_buf());
    let mut stream = harness.run(request, controls).await.unwrap_or_else(|why| panic!("{prompt}: the run starts: {why}"));
    let mut events = Vec::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(180);
    loop {
        match tokio::time::timeout_at(until, stream.next()).await {
            Ok(Some(event)) => events.push(event.unwrap_or_else(|why| panic!("{prompt}: {why}"))),
            Ok(None) => return events,
            Err(_) => panic!("{prompt}: the run did not end within 3 minutes; it said: {events:?}; the endpoints were asked: {}", stubs_said()),
        }
    }
}

/// Every stub's requests so far, for a failure's message.
fn stubs_said() -> String {
    STUBS.lock().unwrap().iter().map(|(name, hits)| {
        let hits = hits.lock().unwrap();
        let said: Vec<String> = hits.iter().map(|hit| format!("{} {} bearer={} body={}B", hit.method, hit.path, hit.bearer.as_deref().map_or("none", |b| if b == "thread-token" { b } else { "other" }), hit.body.len())).collect();
        format!("{name}: [{}]", said.join(", "))
    }).collect::<Vec<_>>().join("; ")
}

/// The stubs started, by name, for [`stubs_said`].
static STUBS: std::sync::Mutex<Vec<(&'static str, Hits)>> = std::sync::Mutex::new(Vec::new());

/// A run's thread, as it ended: completed, with no notice (a lost
/// conversation is said as an error before the session starts).
fn completed_in(prompt: &str, events: &[zeron_proto::AgentEvent]) -> String {
    use zeron_proto::{AgentEvent, DoneStatus};
    let notices: Vec<&AgentEvent> = events.iter().filter(|event| matches!(event, AgentEvent::Error { .. })).collect();
    assert!(notices.is_empty(), "{prompt}: no notice (the conversation is kept): {notices:?}");
    let started: Vec<&str> = events.iter().filter_map(|event| match event {
        AgentEvent::SessionStarted { session_id, .. } => Some(session_id.as_str()),
        _ => None,
    }).collect();
    assert_eq!(started.len(), 1, "{prompt}: {events:?}");
    match events.last() {
        Some(AgentEvent::Done { status: DoneStatus::Completed, session_id: Some(session), .. }) => {
            assert_eq!(session, started[0], "{prompt}: the session it says it ran in");
            session.clone()
        }
        other => panic!("{prompt}: expected a completed run, got {other:?} after {events:?}"),
    }
}

/// B126-FU3, live: where `codex` is on `PATH`, the real Codex harness takes
/// a thread across sign-in modes over the real node's mode homes
/// (`Shared::before_run`), each mode's model endpoint a loopback stub
/// (`gw`, the gateway's address; `acct`, the account's ChatGPT backend):
///
/// 1. Started through the gateway (`t0`): its turn reaches `gw` with the
///    thread's key.
/// 2. Gateway → account: Codex refuses the resume
///    (`modelProviderNotConfigured`, `codex-cli 0.179.0`); the harness forks
///    it onto `openai` (`t1 != t0`), no notice, and its turn reaches `acct`
///    with the account's token, never `gw`.
/// 3. Account → gateway: Codex resumes it on `openai` still; the harness
///    lets go of it and forks it onto `pill` (`t2 != t1`), no notice, and
///    its turn reaches `gw` with the thread's key, never `acct`, carrying
///    the turns of both earlier threads (history kept across both forks).
/// 4. Gateway again: resumed as it is (`t2`, no fork), to `gw`.
///
/// The account's ChatGPT backend is moved to `acct` by the run's thread
/// settings alone (`openai_base_url`, `chatgpt_base_url`), as a composed
/// driver's are given ([`zeron_harness::CODEX_THREAD_CONFIG_ENV`]): the
/// account's `config.toml` is the shipped one.
/// Starts the real `codex app-server`, so only when asked:
/// `PILL_LIVE_CODEX=1 cargo test -p pill-node --test run_auth -- --ignored live_codex`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "starts the real codex app-server (on the PATH): PILL_LIVE_CODEX=1"]
async fn live_codex_harness_forks_a_thread_across_sign_in_modes() {
    if std::env::var_os("PILL_LIVE_CODEX").is_none() {
        eprintln!("PILL_LIVE_CODEX is not set: the live cross-mode runs are skipped");
        return;
    }
    let Some(codex) = on_path("codex") else {
        eprintln!("codex is not on PATH: the live cross-mode runs are skipped");
        return;
    };
    let (gw, acct) = (Stub::start("gw"), Stub::start("acct"));
    let fixture = CodexFixture::new("live-cross-mode");
    let mut order = fixture.shared.raw_settings();
    order.address = Some(gw.url.clone());
    fixture.shared.set_settings(order);
    let api_env = fixture.shared.before_run("codex", Some(&fixture.api.chat)).unwrap().env;
    let (auth, access) = chatgpt_sign_in("account-access-run-auth");
    std::fs::write(fixture.home.join("auth.json"), auth).unwrap();
    let mut account_env = fixture.shared.before_run("codex", Some(&fixture.account.chat)).unwrap().env;
    account_env.insert(
        zeron_harness::CODEX_THREAD_CONFIG_ENV.to_owned(),
        json!({ "openai_base_url": format!("{}/v1", acct.url), "chatgpt_base_url": format!("{}/backend-api/", acct.url) }).to_string(),
    );
    assert_eq!(api_env.get("PILL_MODEL_KEY").map(String::as_str), Some("thread-token"));
    assert!(!account_env.contains_key("PILL_MODEL_KEY"));
    let work = fixture.root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let (one, two, three, four) = ("say PILL-TURN-ONE", "say PILL-TURN-TWO", "say PILL-TURN-THREE", "say PILL-TURN-FOUR");

    // 1. Through the gateway.
    let t0 = completed_in(one, &live_run(&codex, &api_env, &work, one, None).await);
    assert_eq!(gw.turns().len(), 1, "{:?}", gw.turns());
    assert_eq!(gw.turns()[0].bearer.as_deref(), Some("thread-token"));
    assert!(gw.turns()[0].says("PILL-TURN-ONE"));
    assert!(acct.turns().is_empty());

    // 2. Gateway → account: forked onto `openai`.
    let t1 = completed_in(two, &live_run(&codex, &account_env, &work, two, Some(&t0)).await);
    assert_ne!(t1, t0, "forked: a thread of its own");
    assert_eq!(gw.turns().len(), 1, "nothing of the account's reaches the gateway: {:?}", gw.turns());
    let account_turns = acct.turns();
    assert!(!account_turns.is_empty(), "the account's turn reaches the account's endpoint");
    assert!(account_turns.iter().all(|hit| hit.bearer.as_deref() == Some(access.as_str())), "with the account's token alone: {account_turns:?}");

    // 3. Account → gateway: forked onto `pill`, both earlier turns kept.
    let t2 = completed_in(three, &live_run(&codex, &api_env, &work, three, Some(&t1)).await);
    assert_ne!(t2, t1, "forked: a thread of its own");
    assert_ne!(t2, t0);
    assert_eq!(acct.turns().len(), account_turns.len(), "nothing of the gateway's reaches the account's endpoint");
    let turns = gw.turns();
    assert_eq!(turns.len(), 2, "{turns:?}");
    assert_eq!(turns[1].bearer.as_deref(), Some("thread-token"));
    for said in ["PILL-TURN-ONE", "PILL-TURN-TWO", "PILL-TURN-THREE"] {
        assert!(turns[1].says(said), "the forked thread's history holds {said}");
    }

    // 4. Gateway again: the forked thread resumed as it is.
    let again = completed_in(four, &live_run(&codex, &api_env, &work, four, Some(&t2)).await);
    assert_eq!(again, t2, "same mode: resumed, never forked again");
    let turns = gw.turns();
    assert_eq!(turns.len(), 3, "{turns:?}");
    assert_eq!(turns[2].bearer.as_deref(), Some("thread-token"));
    for said in ["PILL-TURN-ONE", "PILL-TURN-TWO", "PILL-TURN-THREE", "PILL-TURN-FOUR"] {
        assert!(turns[2].says(said), "{said}");
    }
    assert_eq!(acct.turns().len(), account_turns.len());
}

/// B126-FU2: Muse's runs on its own account and through the gateway,
/// prepared at once from 8 threads (200 times each) while turns of both modes
/// are taken beside them: every run is pointed at its own mode's configuration
/// (`XDG_CONFIG_HOME`), whose `muse/settings.json` names the gateway only
/// through the gateway; its data, state and cache are the shared home's; no
/// sign-in nor its lock is in the gateway's home; every note of how it ran
/// says its own mode; and the shared home's settings are never written.
#[test]
fn concurrent_muse_runs_of_both_modes_each_read_their_own_settings() {
    let root = std::env::temp_dir().join(format!("pill-node-run-auth-muse-{}", uuid::Uuid::new_v4()));
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let order = Settings { id: "s".into(), address: Some(ADDRESS.into()), harnesses: vec![shipped("muse")], ..Settings::default() };
    let shared = Shared::open(config(&data), Store::open(&data.join("node.sqlite3")).unwrap(), order).unwrap();
    let home = shared.config.paths().harness_home("muse").unwrap();
    let mut ids = IdGen::new();
    let mut row = |n: i64, chat: &str, mode: RunAuth| {
        let id: ThreadId = ids.id(n);
        let folder = pill_node::harness_tools::thread_own(&shared.config.paths(), id.as_str());
        std::fs::create_dir_all(&folder).unwrap();
        let row = ThreadRow { harness: "muse".into(), ..thread(id, chat, &folder, mode) };
        shared.store.add_thread(&row).unwrap();
        row
    };
    let rows = [row(1, "chat-muse-account", RunAuth::Account), row(2, "chat-muse-api", RunAuth::Api)];
    let config_home = |mode: RunAuth| home.join(".modes").join(mode.as_str()).join("xdg/config");
    let sign_in = r#"{"token":"muse's own"}"#;
    std::fs::create_dir_all(home.join("xdg/config/muse")).unwrap();
    std::fs::write(home.join("xdg/config/muse/auth.json"), sign_in).unwrap();
    let (workers, rounds) = (8, 200);
    let start = Barrier::new(workers + 2);
    std::thread::scope(|scope| {
        for worker in 0..workers {
            let (shared, rows, start, home, config_home) = (&shared, &rows, &start, &home, &config_home);
            scope.spawn(move || {
                start.wait();
                for round in 0..rounds {
                    let row = &rows[(worker + round) % 2];
                    let mode = row.run_auth.unwrap();
                    let env = shared.before_run("muse", Some(&row.chat)).unwrap().env;
                    let at = format!("worker {worker} round {round} {mode:?}");
                    assert_eq!(PathBuf::from(&env["XDG_CONFIG_HOME"]), config_home(mode), "{at}");
                    for (name, dir) in [("XDG_DATA_HOME", "xdg/data"), ("XDG_STATE_HOME", "xdg/state"), ("XDG_CACHE_HOME", "xdg/cache")] {
                        assert_eq!(PathBuf::from(&env[name]), home.join(dir), "{at}: {name}");
                    }
                    let settings: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(config_home(mode).join("muse/settings.json")).unwrap()).unwrap();
                    assert_eq!(settings["schema_version"], json!(1), "{at}");
                    let gateway = mode == RunAuth::Api;
                    assert_eq!(settings.to_string().contains(ADDRESS), gateway, "{at}: {settings}");
                    assert_eq!(env.get("META_API_KEY").map(String::as_str), gateway.then_some("thread-token"), "{at}");
                    for name in ["auth.json", ".auth.json.lock"] {
                        assert!(std::fs::symlink_metadata(config_home(RunAuth::Api).join("muse").join(name)).is_err(), "{at}: {name} through the gateway");
                    }
                }
            });
        }
        for auth in [TurnAuth::Account { grant: None }, TurnAuth::Api] {
            let (shared, start) = (&shared, &start);
            scope.spawn(move || {
                start.wait();
                for _ in 0..rounds {
                    pill_node::grants::take_turn(&shared.config.paths(), &shared.settings(), "muse", Some(&auth)).unwrap();
                }
            });
        }
    });
    let noted = shared.store.run_modes("muse").unwrap();
    for row in &rows {
        let of: Vec<bool> = noted.iter().filter(|mode| mode.thread == row.thread.as_str()).map(|mode| mode.gateway).collect();
        assert!(!of.is_empty() && of.iter().all(|gateway| *gateway == (row.run_auth == Some(RunAuth::Api))), "{noted:?}");
        assert_eq!(shared.store.thread(&row.thread).unwrap().unwrap().run_auth, row.run_auth);
    }
    assert!(!home.join("xdg/config/muse/settings.json").exists(), "the shared home's settings are never written");
    let account = config_home(RunAuth::Account).join("muse/auth.json");
    assert!(std::fs::symlink_metadata(&account).unwrap().file_type().is_symlink(), "the account's sign-in a link");
    assert_eq!(std::fs::read_to_string(&account).unwrap(), sign_in);
    drop(shared);
    let _ = std::fs::remove_dir_all(&root);
}
