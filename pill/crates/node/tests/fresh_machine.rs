//! A machine that has just joined, with none of its harnesses yet: the
//! hub's order installs them while the member's first message is already on
//! its way. A turn waits for the install under way, or installs its harness
//! itself; it never fails on a missing program, and never updates one that
//! is there.

#![cfg(unix)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use common::{Hub, NodeProcess, Scratch, free_port, write_executable};
use pill_proto::ThreadId;
use pill_proto::transcript::EntryBody;
use pill_proto::wire::{Applied, HarnessOrder, HarnessSettings, HubFrame, InstallState, LookAround, Settings};
use serde_json::json;

const SOON: Duration = Duration::from_secs(60);

/// The node's `PATH`: a macOS app's or a service's, the system's alone.
const BARE: &str = "/usr/bin:/bin";

/// Codex is the one in the test's home, there or not, whatever the machine
/// the test runs on has of its own.
fn env(codex: &Path) -> [(&str, &str); 3] {
    [("PATH", BARE), ("ZERON_NO_LOGIN_SHELL", "1"), ("CODEX_EXECUTABLE", codex.to_str().unwrap())]
}

/// A shell line that puts a stand-in Codex saying `version` in the home,
/// and notes in `~/installs` that it ran.
fn puts_codex(version: &str) -> String {
    format!(
        r#"mkdir -p "$HOME/.local/bin" && printf '#!/bin/sh\necho codex-cli {version}\n' > "$HOME/.local/bin/.new" && chmod +x "$HOME/.local/bin/.new" && mv "$HOME/.local/bin/.new" "$HOME/.local/bin/codex""#
    )
}

fn noted(then: &str) -> String {
    format!(r#"echo once >> "$HOME/installs"; {then}"#)
}

/// Codex's settings, installed by `install`, `unsupported` versions ruled out.
fn settings(install: &str, unsupported: Option<serde_json::Value>) -> Settings {
    let table: HarnessSettings = serde_json::from_value(json!({
        "harness": "codex",
        "env": { "PILL_MODEL_KEY": "{token}" },
        "setup": { "command": "codex", "places": ["~/.local/bin"], "version": ["--version"], "install": { "run": install, "timeout_s": 60 }, "unsupported": unsupported },
    }))
    .unwrap();
    Settings { id: "settings-codex".into(), address: Some("https://hub.example.test".into()), harnesses: vec![table], ..Settings::default() }
}

struct Machine {
    hub: Hub,
    node: NodeProcess,
    home: PathBuf,
    _scratch: Scratch,
}

impl Machine {
    async fn with(name: &str, settings: Settings) -> Machine {
        let scratch = Scratch::new(name);
        let home = scratch.dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let hub = Hub::start().await;
        let node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &env(&home.join(".local/bin/codex")));
        hub.hellos(1, SOON).await;
        let id = settings.id.clone();
        let taken = hub.order(&id, &HubFrame::Settings(settings)).await;
        assert!(taken.ok, "{:?}", taken.error);
        Machine { hub, node, home, _scratch: scratch }
    }

    fn codex(&self) -> PathBuf {
        self.home.join(".local/bin/codex")
    }

    /// How many times the installer ran.
    fn installs(&self) -> usize {
        std::fs::read_to_string(self.home.join("installs")).unwrap_or_default().lines().count()
    }

    /// The first turn of a new Codex thread, and what it came to.
    async fn first_turn(&self) -> (ThreadId, Applied) {
        let thread = self.hub.create("The first message", "codex").await;
        let (id, frame) = self.hub.turn_frame(&thread, "hello", None);
        (thread, self.hub.order(&id, &frame).await)
    }

    /// What `thread`'s list says of installs, each note as it now stands.
    async fn told(&self, thread: &ThreadId, last: &str) -> Vec<(u64, bool, String)> {
        self.hub
            .wait(&format!("the note {last:?}"), SOON, |seen| {
                let notes: Vec<_> = seen
                    .list(thread)
                    .iter()
                    .filter_map(|piece| match &piece.entry {
                        Some(EntryBody::Note { text, .. }) if text.contains("on this machine") => Some((piece.block, piece.open, text.clone())),
                        _ => None,
                    })
                    .collect();
                notes.iter().any(|(_, _, text)| text == last).then_some(notes)
            })
            .await
    }

    fn end(mut self) {
        self.hub.seen(|seen| assert!(seen.faults.is_empty(), "{:?}", seen.faults));
        self.node.stop();
    }
}

/// The hub's order for a harness the node has not got, as it is sent on
/// every hello: the same id each time.
fn order(harness: &str) -> (String, HubFrame) {
    let id = format!("harness:{harness}:latest");
    (id.clone(), HubFrame::Harness(HarnessOrder { id, harness: harness.into(), version: None, source: None }))
}

/// Right after onboarding: the first message comes while the hub's order
/// still installs Codex. It waits for that install, is told so in its
/// thread, and begins: nothing is installed twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_turn_waits_for_the_install_under_way() {
    let machine = Machine::with("fresh-race", settings(&noted(&format!("sleep 3 && {}", puts_codex("0.200.0"))), None)).await;
    let (id, frame) = order("codex");
    assert!(machine.hub.send(&frame));
    machine.hub.wait("the install under way", SOON, |seen| seen.installing.iter().any(|frame| frame.id == id).then_some(())).await;
    assert!(!machine.codex().exists());
    let (thread, turn) = machine.first_turn().await;
    assert!(turn.ok, "the turn begins once Codex is there: {:?}\n{}", turn.error, machine.node.log_tail());
    let ordered = machine.hub.wait("the order's answer", SOON, |seen| seen.applied.get(&id).cloned()).await;
    assert!(ordered.ok, "{:?}", ordered.error);
    assert_eq!(machine.installs(), 1, "the turn waited for the order's install");
    let notes = machine.told(&thread, "Installed ChatGPT on this machine.").await;
    let begun = notes.iter().find(|(_, _, text)| text == "Installing ChatGPT on this machine…").expect("told while it waits");
    let ended = notes.iter().find(|(_, _, text)| text == "Installed ChatGPT on this machine.").unwrap();
    assert!(begun.1 && !ended.1 && begun.0 == ended.0, "said over in one place: {notes:?}");
    machine.end();
}

/// The hub's order for Codex comes while a turn installs it by `install`:
/// the machine, once both are answered, and the turn's answer.
async fn order_behind_a_turns_install(name: &str, install: &str) -> (Machine, Applied) {
    let machine = Machine::with(name, settings(&noted(&format!("sleep 3; {install}")), None)).await;
    let thread = machine.hub.create("The first message", "codex").await;
    let (turn, frame) = machine.hub.turn_frame(&thread, "hello", None);
    assert!(machine.hub.send(&frame));
    machine.hub.wait("the turn's install under way", SOON, |seen| seen.installing.iter().any(|frame| frame.id == "machine-turn:codex").then_some(())).await;
    let (id, frame) = order("codex");
    let ordered = machine.hub.order(&id, &frame).await;
    assert!(ordered.ok, "{name}: {:?}\n{}", ordered.error, machine.node.log_tail());
    let turn = machine.hub.wait("the turn's answer", SOON, |seen| seen.applied.get(&turn).cloned()).await;
    // Whatever became of the turn's, the hub's last word on Codex here is
    // that it is installed, and what setup finds.
    machine.hub.seen(|seen| {
        let last = seen.installing.last().unwrap();
        assert_eq!((last.id.as_str(), last.state, last.version.as_deref(), &last.error), (id.as_str(), InstallState::Installed, Some("codex-cli 0.200.0"), &None), "{name}");
        assert!(seen.carries.last().is_some_and(|carries| carries.harnesses.iter().any(|harness| harness.name == "codex" && harness.installed)), "{name}: {:?}", seen.carries.last());
        assert!(seen.found.contains_key(&id), "{name}");
    });
    (machine, turn)
}

/// Versions of one harness ordered one behind another are installed in that
/// order: the one ordered last is the one left there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn versions_ordered_one_behind_another_are_installed_in_that_order() {
    let mut settings = settings("exit 9", None);
    let plan = settings.harnesses[0].setup.as_mut().unwrap().install.as_mut().unwrap();
    // The first holds the rest up, so all of them wait in line at once.
    plan.run_version = Some(format!(r#"echo {{version}} >> "$HOME/installs"; if [ {{version}} = 0.200.0 ]; then sleep 2; fi; {}"#, puts_codex("{version}")));
    let machine = Machine::with("fresh-versions", settings).await;
    let versions: Vec<String> = (0..12).map(|n| format!("0.200.{n}")).collect();
    let id = |version: &str| format!("harness:codex:{version}");
    for version in &versions {
        let order = HarnessOrder { id: id(version), harness: "codex".into(), version: Some(version.clone()), source: None };
        assert!(machine.hub.send(&HubFrame::Harness(order)));
    }
    for version in &versions {
        let ordered = machine.hub.wait(&format!("{version}'s answer"), SOON, |seen| seen.applied.get(&id(version)).cloned()).await;
        assert!(ordered.ok, "{version}: {:?}\n{}", ordered.error, machine.node.log_tail());
    }
    let ran = std::fs::read_to_string(machine.home.join("installs")).unwrap();
    assert_eq!(ran.lines().collect::<Vec<_>>(), versions);
    assert!(std::fs::read_to_string(machine.codex()).unwrap().contains("0.200.11"));
    machine.end();
}

/// A harness on its newest version, pinned to another and set back while the
/// first install still runs: the newest is installed last, though a version
/// is there by then. The hub gives the third order an id of its own
/// (`a_version_changed_back_is_ordered_under_an_id_of_its_own`); the same one
/// sent again meanwhile is answered by the one in line.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_version_pinned_and_taken_back_during_an_install_is_not_left_there() {
    let newest = format!(r#"echo latest >> "$HOME/installs"; if [ "$(wc -l < "$HOME/installs")" -lt 2 ]; then sleep 2; fi; {}"#, puts_codex("0.300.0"));
    let mut settings = settings(&newest, None);
    let plan = settings.harnesses[0].setup.as_mut().unwrap().install.as_mut().unwrap();
    plan.run_version = Some(format!(r#"echo {{version}} >> "$HOME/installs"; {}"#, puts_codex("{version}")));
    let machine = Machine::with("fresh-flip", settings).await;
    let orders = [("harness:codex:latest", None), ("harness:codex:0.200.0:at:1", Some("0.200.0")), ("harness:codex:latest:at:2", None), ("harness:codex:latest:at:2", None)];
    for (id, version) in orders {
        let order = HarnessOrder { id: id.into(), harness: "codex".into(), version: version.map(str::to_owned), source: None };
        assert!(machine.hub.send(&HubFrame::Harness(order)));
    }
    for (id, _) in orders {
        let ordered = machine.hub.wait(&format!("{id}'s answer"), SOON, |seen| seen.applied.get(id).cloned()).await;
        assert!(ordered.ok, "{id}: {:?}\n{}", ordered.error, machine.node.log_tail());
    }
    let ran = std::fs::read_to_string(machine.home.join("installs")).unwrap();
    assert_eq!(ran.lines().collect::<Vec<_>>(), ["latest", "0.200.0", "latest"]);
    assert!(std::fs::read_to_string(machine.codex()).unwrap().contains("0.300.0"));
    machine.end();
}

/// `after`, but the first time the installer runs `then`, which ends it.
fn at_first(then: &str, after: &str) -> String {
    format!(r#"if [ "$(wc -l < "$HOME/installs")" -lt 2 ]; then {then}; fi; {after}"#)
}

/// The other way round: the hub's order comes while a turn installs Codex.
/// It waits for that install and then has nothing to do: a member's own
/// command is not run twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_behind_a_turns_install_runs_nothing_again() {
    let (machine, turn) = order_behind_a_turns_install("fresh-behind", &puts_codex("0.200.0")).await;
    assert!(turn.ok, "{:?}", turn.error);
    assert_eq!(machine.installs(), 1);
    machine.end();
}

/// One that waited for an install that failed tries it itself, whether that
/// one left nothing or a command that does not run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_behind_an_install_that_left_no_harness_that_runs_installs_it() {
    let broken = r#"mkdir -p "$HOME/.local/bin" && printf '#!/bin/sh\nexit 1\n' > "$HOME/.local/bin/codex" && chmod +x "$HOME/.local/bin/codex"; exit 1"#;
    for (name, first) in [("fresh-behind-none", "exit 1"), ("fresh-behind-broken", broken)] {
        let (machine, turn) = order_behind_a_turns_install(name, &at_first(first, &puts_codex("0.200.0"))).await;
        assert!(!turn.ok, "{name}");
        assert_eq!(machine.installs(), 2, "{name}");
        assert!(std::fs::read_to_string(machine.codex()).unwrap().contains("0.200.0"), "{name}");
        machine.end();
    }
}

/// One that waited for an install that failed, but only after it put a Codex
/// there that runs, installs nothing and tells the hub it is there: the last
/// the hub heard was that it failed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_behind_a_failed_install_that_left_a_harness_says_it_is_there() {
    let (machine, turn) = order_behind_a_turns_install("fresh-behind-left", &format!("{}; exit 1", puts_codex("0.200.0"))).await;
    assert!(!turn.ok);
    assert_eq!(machine.installs(), 1);
    let states: Vec<InstallState> = machine.hub.seen(|seen| seen.installing.iter().filter(|frame| frame.state != InstallState::Running).map(|frame| frame.state).collect());
    assert_eq!(states, [InstallState::Failed, InstallState::Installed]);
    machine.end();
}

/// A command Pill installed before its wrappers named their Node.js on a line
/// of its own, that Node.js taken away since: the turn installs it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_repairs_an_older_wrapper_whose_node_is_gone() {
    let machine = Machine::with("fresh-old-wrapper", settings(&noted(&puts_codex("0.200.0")), None)).await;
    let (target, node) = (machine.home.join("codex.js"), machine.home.join("node"));
    std::fs::write(&target, "").unwrap();
    write_executable(&node, "#!/bin/sh\necho codex-cli 0.200.0\n");
    std::fs::create_dir_all(machine.codex().parent().unwrap()).unwrap();
    let wrapper = format!("#!/bin/sh\n# pill-harness: codex 0.200.0 sha512-x\n# pill-harness-target: {0}\nexec '{1}' '{0}' \"$@\"\n", target.display(), node.display());
    write_executable(&machine.codex(), wrapper);
    let (_, turn) = machine.first_turn().await;
    assert!(turn.ok, "{:?}\n{}", turn.error, machine.node.log_tail());
    assert_eq!(machine.installs(), 0, "it runs: left as it is");
    std::fs::remove_file(&node).unwrap();
    let (_, turn) = machine.first_turn().await;
    assert!(turn.ok, "{:?}\n{}", turn.error, machine.node.log_tail());
    assert_eq!(machine.installs(), 1);
    machine.end();
}

/// No order came, or none is under way: the turn installs its harness
/// itself. The next one finds it there and says nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_installs_a_missing_harness_itself() {
    let machine = Machine::with("fresh-missing", settings(&noted(&puts_codex("0.200.0")), None)).await;
    let (thread, turn) = machine.first_turn().await;
    assert!(turn.ok, "{:?}\n{}", turn.error, machine.node.log_tail());
    machine.told(&thread, "Installed ChatGPT on this machine.").await;
    let states: Vec<InstallState> = machine.hub.seen(|seen| seen.installing.iter().map(|frame| frame.state).collect());
    assert_eq!((states.first(), states.last()), (Some(&InstallState::Running), Some(&InstallState::Installed)), "Settings is told too");
    let carried = machine.hub.seen(|seen| seen.carries.last().cloned()).expect("the hub hears what it carries now");
    assert!(carried.harnesses.iter().any(|harness| harness.name == "codex" && harness.installed), "{carried:?}");
    let (thread, turn) = machine.first_turn().await;
    assert!(turn.ok, "{:?}", turn.error);
    assert_eq!(machine.installs(), 1);
    assert!(!machine.hub.seen(|seen| seen.list(&thread).iter().any(|piece| matches!(&piece.entry, Some(EntryBody::Note { text, .. }) if text.contains("ChatGPT on this machine")))), "nothing said for one already there");
    machine.end();
}

/// A system job (naming the first thread, say) asked for while Codex is
/// still being installed waits for it as a turn does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_system_job_waits_for_the_install_under_way() {
    let machine = Machine::with("fresh-job", settings(&noted(&format!("sleep 3 && {}", puts_codex("0.200.0"))), None)).await;
    let (id, frame) = order("codex");
    assert!(machine.hub.send(&frame));
    machine.hub.wait("the install under way", SOON, |seen| seen.installing.iter().any(|frame| frame.id == id).then_some(())).await;
    let job = pill_proto::wire::AskHarness {
        id: "ask:naming:1".into(),
        harness: "codex".into(),
        model: None,
        effort: None,
        system: "Name the thread in a few words.".into(),
        prompt: "fix the login redirect".into(),
        auth: pill_proto::wire::TurnAuth::Api,
        api_models: Vec::new(),
        token: Some("a-token-for-the-test".into()),
        read_only_thread: None,
        lane: None,
        keep_session: false,
        session_id: None,
        session_thread: None,
    };
    assert!(!machine.codex().exists() && machine.hub.send(&HubFrame::AskHarness(job)));
    // The stand-in is no app-server: the job fails on it, never for want of
    // it.
    let answer = machine.hub.wait("the job's answer", SOON, |seen| seen.harness_answers.iter().find(|answer| answer.id == "ask:naming:1").cloned()).await;
    let why = answer.error.unwrap_or_default();
    assert!(machine.codex().is_file() && !why.contains("not found") && !why.contains("not installed"), "{why}");
    assert_eq!(machine.installs(), 1);
    machine.end();
}

/// A harness that is there runs as it is, however old: a turn never updates
/// what a person installed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_never_updates_a_harness_that_runs_here() {
    let machine = Machine::with("fresh-there", settings(&noted(&puts_codex("0.200.0")), None)).await;
    let put = Command::new("sh").arg("-c").arg(puts_codex("0.0.1")).env("HOME", &machine.home).status().unwrap();
    assert!(put.success());
    let (_, turn) = machine.first_turn().await;
    assert!(turn.ok, "{:?}\n{}", turn.error, machine.node.log_tail());
    assert_eq!(machine.installs(), 0, "left as it is");
    machine.end();
}

/// One whose version its settings rule out (OpenCode 1.x, Pi 0.x) is no
/// harness a turn can run on, and the one they take is installed. A command
/// no machine a test runs on has of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_installs_a_harness_in_place_of_a_version_no_run_takes() {
    let puts = |version: &str| puts_codex(version).replace("codex-cli", "muse").replace("/codex\"", "/muse\"");
    let table: HarnessSettings = serde_json::from_value(json!({
        "harness": "muse",
        "env": { "PILL_MODEL_KEY": "{token}" },
        "setup": {
            "command": "muse", "places": ["~/.local/bin"], "version": ["--version"],
            "install": { "run": noted(&puts("90.2.0")), "timeout_s": 60 },
            "unsupported": { "versions": ["90.0.*"], "why": "Muse 90.2 is required, and {path} is {version}." },
        },
    }))
    .unwrap();
    let settings = Settings { harnesses: vec![table], ..settings("", None) };
    let machine = Machine::with("fresh-ruled-out", settings).await;
    let put = Command::new("sh").arg("-c").arg(puts("90.0.1")).env("HOME", &machine.home).status().unwrap();
    assert!(put.success());
    let thread = machine.hub.create("On a version ruled out", "muse").await;
    let (id, frame) = machine.hub.turn_frame(&thread, "hello", None);
    let turn = machine.hub.order(&id, &frame).await;
    assert!(turn.ok, "{:?}\n{}", turn.error, machine.node.log_tail());
    assert_eq!(machine.installs(), 1);
    assert!(std::fs::read_to_string(machine.home.join(".local/bin/muse")).unwrap().contains("90.2.0"));
    machine.end();
}

/// The digest Pill pinned Antigravity's 1.3.0 server at, where this test
/// runs: a server an earlier build installed is trusted by it.
fn antigravity_1_3_0() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("a1928d59ae7c46edffa4ed00403c4458d7e9a1975c0bba4cb2af23d38dfcbc5224556cf493516f0246f00a6a8208756f1c1da62f55ec565a9eb3016ebf12f11e")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("90ad96470b8f7a72dc361a39bc78dc5430eb3e64205fe56541145d7ab91322f1f07069f56f4a2410bfeeaf24e72dd5ebedf7b28beb984c79d4dacf92388b56e5")
    } else {
        None
    }
}

/// An Antigravity server older than the node keeps still runs: a turn starts
/// on it at once, with no 450 MB fetched and nothing said. Replacing it is
/// the hub's order's, carried out though the same order was done before. The
/// network leads nowhere here.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_antigravity_runs_its_turn_and_only_the_hubs_order_replaces_it() {
    let Some(digest) = antigravity_1_3_0() else { return };
    let scratch = Scratch::new("fresh-old-agy");
    let data = scratch.dir.join("node");
    let adapters = data.join("engine/adapters/antigravity-acp");
    let server = adapters.join("1.3.0/agy_acp_server.par");
    std::fs::create_dir_all(server.parent().unwrap()).unwrap();
    write_executable(&server, "#!/bin/sh\nexit 1\n");
    std::fs::write(adapters.join("1.3.0/.zeron-install-ok"), format!("{digest}\n")).unwrap();
    // The order that installed it, done before this start.
    let (order_id, order) = order("antigravity");
    {
        let store = pill_node::store::Store::open(&data.join("node.sqlite3")).unwrap();
        store.take(&order_id, "{}", common::now_ms()).unwrap();
        store.finish(&order_id, true, None).unwrap();
    }
    let nowhere = "http://127.0.0.1:9";
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("PATH", BARE), ("ZERON_NO_LOGIN_SHELL", "1"), ("HTTPS_PROXY", nowhere), ("https_proxy", nowhere)]);
    hub.hellos(1, SOON).await;
    let table = HarnessSettings { harness: "antigravity".into(), ..HarnessSettings::default() };
    let settings = Settings { id: "settings-agy".into(), harnesses: vec![table], ..Settings::default() };
    assert!(hub.order("settings-agy", &HubFrame::Settings(settings)).await.ok);

    let thread = hub.create("On an older server", "antigravity").await;
    let (id, frame) = hub.turn_frame(&thread, "hello", None);
    let turn = hub.order(&id, &frame).await;
    assert!(turn.ok, "{:?}\n{}", turn.error, node.log_tail());
    hub.seen(|seen| {
        assert!(seen.installing.is_empty(), "nothing is installed for a turn: {:?}", seen.installing);
        assert!(!seen.list(&thread).iter().any(|piece| matches!(&piece.entry, Some(EntryBody::Note { text, .. }) if text.contains("on this machine"))), "nor said");
    });

    let answered = hub.order(&order_id, &order).await;
    assert!(!answered.ok, "it was carried out again, and could fetch nothing: {answered:?}");
    let states: Vec<InstallState> = hub.seen(|seen| seen.installing.iter().filter(|frame| frame.id == order_id).map(|frame| frame.state).collect());
    assert_eq!(states, [InstallState::Running, InstallState::Failed]);
    assert!(server.is_file(), "the one it has stays");
    node.stop();
}

/// An install that fails fails the turn with the installer's own words, and
/// the thread is told; a member's stop ends the wait and not the install.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_install_is_said_and_a_stop_ends_the_wait() {
    let machine = Machine::with("fresh-fails", settings("echo the download failed >&2; exit 3", None)).await;
    let (thread, turn) = machine.first_turn().await;
    let why = turn.error.unwrap_or_default();
    assert!(!turn.ok && why.contains("ChatGPT could not be installed on this machine") && why.contains("the download failed"), "{why}");
    assert!(!why.contains("binary not found"), "{why}");
    machine.told(&thread, "Couldn't install ChatGPT on this machine.").await;

    let slow = Settings { id: "settings-codex-2".into(), ..settings(&noted(&format!("sleep 4 && {}", puts_codex("0.200.0"))), None) };
    assert!(machine.hub.order("settings-codex-2", &HubFrame::Settings(slow)).await.ok);
    let thread = machine.hub.create("Stopped as it installs", "codex").await;
    let (id, frame) = machine.hub.turn_frame(&thread, "hello", None);
    assert!(machine.hub.send(&frame));
    machine.told(&thread, "Installing ChatGPT on this machine…").await;
    machine.hub.interrupt(&thread).await;
    let turn = machine.hub.wait("the stopped turn's answer", SOON, |seen| seen.applied.get(&id).cloned()).await;
    assert!(!turn.ok && turn.stopped, "{turn:?}");
    assert!(!machine.codex().exists(), "the wait ended before the install");
    machine.told(&thread, "Installed ChatGPT on this machine.").await;
    assert!(machine.codex().is_file());
    machine.end();
}

/// The hub's order under its one id is carried out again when it failed
/// before (no network at onboarding), and when its harness is gone since;
/// never while it was answered a moment ago, nor for one that is there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_that_failed_is_carried_out_when_it_is_sent_again() {
    let install = noted(&format!(r#"if [ ! -f "$HOME/online" ]; then echo 'no network' >&2; exit 1; fi; {}"#, puts_codex("0.200.0")));
    let mut machine = Machine::with("fresh-again", settings(&install, None)).await;
    let (id, frame) = order("codex");
    let again = async |machine: &Machine| {
        machine.hub.forget_applied(&id);
        machine.hub.order(&id, &frame).await
    };
    let failed = again(&machine).await;
    assert!(!failed.ok && failed.error.as_deref().unwrap_or_default().contains("no network"), "{failed:?}");
    let same = again(&machine).await;
    assert_eq!((same.ok, &same.error, machine.installs()), (false, &failed.error, 1), "a moment later: answered as it was");

    // Back on the network: a node started again tries at once.
    std::fs::write(machine.home.join("online"), "").unwrap();
    machine.node.stop();
    let codex = machine.codex();
    machine.node.start_again(&env(&codex));
    machine.hub.hellos(2, SOON).await;
    let done = again(&machine).await;
    assert!(done.ok, "{:?}\n{}", done.error, machine.node.log_tail());
    assert_eq!(machine.installs(), 2);
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert!(again(&machine).await.ok);
    assert_eq!(machine.installs(), 2, "there: not installed again");
    // Taken away since: installed again.
    std::fs::remove_file(machine.codex()).unwrap();
    assert!(again(&machine).await.ok);
    assert_eq!(machine.installs(), 3);
    assert!(machine.codex().is_file());
    machine.end();
}

/// A stand-in `npm` that packs and installs `package`, whose command says
/// `version`.
fn fake_npm(bin: &Path, package: &str, version: &str, command: &str) {
    std::fs::create_dir_all(bin).unwrap();
    let tarball = bin.join("tarball");
    std::fs::write(&tarball, "a tarball").unwrap();
    let digest = pill_node::harness_install::sha512_integrity(&tarball).unwrap();
    let script = format!(
        r#"#!/bin/sh
case "$1" in
pack) cp '{tarball}' ./p.tgz; echo '[{{"name":"{package}","version":"{version}","filename":"p.tgz","integrity":"{digest}"}}]' ;;
install)
  while [ $# -gt 0 ]; do case "$1" in --prefix) p="$2"; shift ;; esac; shift; done
  mkdir -p "$p/node_modules/{package}/bin" "$p/node_modules/.bin"
  echo '{{"name":"{package}","version":"{version}"}}' > "$p/node_modules/{package}/package.json"
  printf '#!/bin/sh\necho {command} {version}\n' > "$p/node_modules/{package}/bin/{command}"
  chmod 755 "$p/node_modules/{package}/bin/{command}"
  ln -s "../{package}/bin/{command}" "$p/node_modules/.bin/{command}" ;;
esac
"#,
        tarball = tarball.display(),
    );
    write_executable(&bin.join("npm"), script);
}

/// A shipped harness's own command (`pill-node install-harness`) run by the
/// node itself, with no shell: from a folder whose path has spaces and
/// quotes, under `pill-shim` and without it, into the folder the node and
/// its engine look in first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shipped_harness_is_installed_where_the_node_looks() {
    for (at, shim) in [("shim", None), ("no-shim", Some("/nowhere/pill-shim"))] {
        let scratch = Scratch::new(&format!("fresh-{at}"));
        let dir = scratch.dir.join("My Pill's data");
        let fake = scratch.dir.join("fake bin");
        fake_npm(&fake, "@earendil-works/pi-coding-agent", "1.99.0", "pi");
        let path = format!("{}:{BARE}", fake.display());
        let mut env = vec![("PATH", path.as_str()), ("ZERON_NO_LOGIN_SHELL", "1")];
        env.extend(shim.map(|shim| ("PILL_SHIM_BIN", shim)));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = Hub::start().await;
        let mut node = NodeProcess::start(&dir, &hub.address(), free_port(), &env);
        hub.hellos(1, SOON).await;
        let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/pi.json")).unwrap();
        let shipped: serde_json::Value = serde_json::from_str(&text).unwrap();
        let table: HarnessSettings = serde_json::from_value(json!({ "harness": "pi", "setup": shipped["setup"] })).unwrap();
        let settings = Settings { id: "settings-pi".into(), address: Some("https://hub.example.test".into()), harnesses: vec![table], ..Settings::default() };
        let taken = hub.order("settings-pi", &HubFrame::Settings(settings)).await;
        assert!(taken.ok, "{:?}", taken.error);
        let order = HarnessOrder { id: "install-pi".into(), harness: "pi".into(), version: Some("1.99.0".into()), source: None };
        let applied = hub.order("install-pi", &HubFrame::Harness(order)).await;
        assert!(applied.ok, "{at}: {:?}\n{}", applied.error, node.log_tail());
        let last = hub.seen(|seen| seen.installing.iter().rev().find(|frame| frame.id == "install-pi").cloned()).unwrap();
        let command = node.data.join("engine/harnesses/bin/pi");
        assert_eq!((last.state, last.version.as_deref(), last.path.as_deref()), (InstallState::Installed, Some("pi 1.99.0"), Some(command.to_string_lossy().as_ref())), "{at}");
        let carried = hub.wait("Pi carried", SOON, |seen| seen.carries.last().and_then(|carries| carries.harnesses.iter().find(|harness| harness.name == "pi" && harness.installed).cloned())).await;
        assert_eq!(carried.version.as_deref(), Some("pi 1.99.0"), "{at}: the engine finds it too");
        node.stop();
    }
}

/// A shipped harness its rule passes versions over for (OpenCode, Pi), with
/// one ruled out where its settings look and one they take where only the
/// engine did: the node finds the one the engine runs, says that one is
/// here, and the first turn runs it. Nothing is installed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_runs_the_build_the_engine_finds_and_installs_none() {
    for (name, ruled_out) in [("opencode", "2.3.0"), ("pi", "0.90.1")] {
        let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../harnesses/{name}.json"))).unwrap();
        let shipped: serde_json::Value = serde_json::from_str(&text).unwrap();
        let mut table: HarnessSettings = serde_json::from_value(json!({ "harness": name, "setup": shipped["setup"] })).unwrap();
        table.setup.as_mut().unwrap().install.as_mut().unwrap().run = noted("exit 7");
        let settings = Settings { id: format!("settings-{name}"), harnesses: vec![table], ..settings("", None) };
        let machine = Machine::with(&format!("fresh-engine-{name}"), settings).await;
        // Newer than any this machine may have of its own.
        let taken = machine.home.join(format!(".npm-global/bin/{name}"));
        for (at, version) in [(machine.home.join(format!(".local/bin/{name}")), ruled_out), (taken.clone(), "90.2.0")] {
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            write_executable(&at, format!("#!/bin/sh\necho '{name} v{version}'\n"));
        }
        let look = LookAround { id: format!("look-{name}"), ..LookAround::default() };
        assert!(machine.hub.order(&look.id, &HubFrame::LookAround(look.clone())).await.ok);
        let found = machine.hub.wait("what setup finds", SOON, |seen| seen.found.get(&look.id).cloned()).await;
        let found = found.harnesses.iter().find(|harness| harness.harness == name).unwrap();
        let version = format!("{name} v90.2.0");
        assert_eq!((found.installed, found.version.as_deref(), found.path.as_deref(), &found.error), (true, Some(version.as_str()), taken.to_str(), &None), "{name}");
        let thread = machine.hub.create("The first message", name).await;
        let (id, frame) = machine.hub.turn_frame(&thread, "hello", None);
        let turn = machine.hub.order(&id, &frame).await;
        assert!(turn.ok, "{name}: {:?}\n{}", turn.error, machine.node.log_tail());
        assert_eq!(machine.installs(), 0, "{name}: the one here is run");
        machine.end();
    }
}
