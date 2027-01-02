//! A hub's sandbox links are never dialled before its start has said it is
//! healthy: a turn's `ensure_ready` (and the runner's `wake`), the links'
//! recovery and reaper, a job's transfer and a member's wake all wait until
//! the hub lets links be dialled, and return at once, having dialled
//! nothing and failed no turn, once it refuses them instead (a start that
//! failed or was cancelled, a drain, a stop, a demotion, a shadow). A
//! transfer's wake that would need a dial once refused never returns (so no
//! job is failed for it), holding no thread's lock while it waits.
//!
//! A started hub has let its own links be dialled, so most tests make links
//! of their own over the hub's parts (a store in a folder of its own) that
//! have not been let yet: as a hub's are from their making until healthy.
//! The provider is a stand-in plugin that notes every call beside itself,
//! refuses to make a sandbox and knows of none.
//!
//! Run with `cargo test -p pill-hub --test sandbox_links sandbox_dial_gate::`.
//!
//! Unix only: its stand-in sandbox provider is a `/bin/sh` script.
#![cfg(unix)]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_hub::runner::Msg;
use pill_hub::sandbox_links::{Binding, BindingState, EnsureOpts, LinksConfig, SandboxLinks, Store, DIALLING_REFUSED};
use pill_hub::{Clock, Config, Hub, ManualClock};
use pill_proto::{IdGen, SandboxProvider, ThreadId, Workspace, WORKSPACE_KEY};
use serde_json::json;
use tokio::sync::mpsc;

const WITHIN: Duration = Duration::from_secs(30);
/// Long enough for anything not held back to have dialled.
const A_WHILE: Duration = Duration::from_millis(700);
/// How soon a refusal is said to whoever waits.
const AT_ONCE: Duration = Duration::from_secs(5);

/// Notes every call in `calls`; makes no sandbox (`unavailable`), and knows
/// of none. A `stop` waits while `stop-held` is there. It lists no live
/// sandboxes (`live_sandboxes` off), so the links' recovery asks the
/// `status` of each sleeping one it would stop.
const PLUGIN: &str = r#"#!/bin/sh
here=$(dirname "$0"); c="$1"
echo "$*" >> "$here/calls"
case "$c" in
describe) echo '{"api":1,"name":"Gate Cloud","create":["project","ttl","inbound","isolated"],"fields":{"live_sandboxes":false,"stop_action":true},"capabilities":{"endpoint":true,"resume":true}}' ;;
create) echo '{"error":{"code":"unavailable","message":"cannot make one now"}}'; exit 1 ;;
list) echo '{"sandboxes":[],"next":null}' ;;
count) echo '{"active":0}' ;;
stop) while [ -f "$here/stop-held" ]; do sleep 0.02; done; echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1 ;;
*) echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1 ;;
esac
"#;

struct Gated {
    _scratch: Scratch,
    here: PathBuf,
    links_data: PathBuf,
    hub: Hub,
    clock: Arc<ManualClock>,
    provider: SandboxProvider,
}

async fn setup(name: &str) -> Gated {
    setup_with(name, |_| {}).await
}

async fn setup_with(name: &str, tweak: impl FnOnce(&mut Config)) -> Gated {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let here = scratch.dir.join("plugin");
    std::fs::create_dir_all(&here).unwrap();
    let program = here.join("pill-sandbox-gate");
    std::fs::write(&program, PLUGIN).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();

    let clock = Arc::new(ManualClock::at(pill_hub::now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.sandbox_loopback_endpoints = true;
    config.sandbox_check_ms = 3_600_000;
    config.forced = false;
    tweak(&mut config);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": program.display().to_string(), "name": "Gate Cloud" }));
    let provider = hub.record.read(|s| s.find::<Workspace>(WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == "Gate Cloud").expect("the provider");
    let links_data = scratch.dir.join("links");
    std::fs::create_dir_all(&links_data).unwrap();
    Gated { _scratch: scratch, here, links_data, hub, clock, provider }
}

impl Gated {
    /// Links over the hub's parts, not yet let be dialled, and what they
    /// tell the runner.
    fn links(&self) -> (Arc<SandboxLinks>, mpsc::UnboundedReceiver<Msg>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let clock: Arc<dyn Clock> = self.clock.clone();
        let links = SandboxLinks::new(
            LinksConfig::of(&self.hub.config, Err("no gateway in this test".into())),
            &self.links_data,
            self.hub.keys.clone(),
            self.hub.places.clone(),
            self.hub.record.clone(),
            self.hub.nodes.clone(),
            self.hub.nodes.outbox().clone(),
            self.hub.transcripts.clone(),
            tx,
            clock,
            Arc::new(Mutex::new(IdGen::new())),
        )
        .unwrap();
        (links, rx)
    }

    /// A new thread's binding to `sandbox`, in `state`, last used long ago.
    fn binding(&self, sandbox: &str, state: BindingState) -> Binding {
        let thread: ThreadId = IdGen::new().id(pill_hub::now_ms());
        Binding {
            thread: thread.clone(),
            provider: self.provider.id.clone(),
            sandbox_id: sandbox.into(),
            link: IdGen::new().id(pill_hub::now_ms()),
            state,
            isolated: false,
            closed: false,
            fresh: false,
            workspace: String::new(),
            inbound: pill_hub::sandbox_links::DEFAULT_INBOUND.into(),
            last_active_at: 0,
            created_at: 0,
            secret_key: format!("{}{thread}", pill_hub::sandbox_links::SECRET_PREFIX),
        }
    }

    /// A sleeping sandbox kept for a thread, in the links' store (before
    /// the links are made): woken (`resume`) once dialled.
    fn keep_sleeping(&self, sandbox: &str) -> ThreadId {
        let store = Store::open(&self.links_data.join("sandbox_threads.db")).unwrap();
        let binding = self.binding(sandbox, BindingState::Sleeping);
        store.put(&binding).unwrap();
        binding.thread
    }

    /// The calls to the provider that make, wake, stop or reach a sandbox
    /// (never `describe`, `list` or `count`).
    fn dials(&self) -> Vec<String> {
        dials_at(&self.here)
    }

    /// The calls naming `sandbox`.
    fn dials_of(&self, sandbox: &str) -> Vec<String> {
        self.dials().into_iter().filter(|c| c.split_whitespace().any(|w| w == sandbox)).collect()
    }
}

/// [`Gated::dials`], read from the plugin's folder alone (once the hub has
/// been moved out to stop it).
fn dials_at(here: &Path) -> Vec<String> {
    lines(&here.join("calls")).into_iter().filter(|c| !["describe", "list", "count"].iter().any(|k| c.starts_with(k))).collect()
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).unwrap_or_default().lines().map(str::to_owned).collect()
}

async fn wait_for(what: &str, mut look: impl FnMut() -> bool) {
    let until = tokio::time::Instant::now() + WITHIN;
    while !look() {
        assert!(tokio::time::Instant::now() < until, "waited for {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// `ensure_ready` (a turn's, through `wake`, as the runner asks) waits,
/// making nothing, until links may be dialled; then makes the sandbox (here
/// refused by the provider) and tells the runner. Refused once let, it is
/// never let again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ensure_ready_and_wake_dial_nothing_until_links_may_be_dialled() {
    let g = setup("dial-gate-ensure").await;
    let (links, mut runner) = g.links();
    assert!(!links.dialling());
    let thread: ThreadId = IdGen::new().id(pill_hub::now_ms());
    let woken: ThreadId = IdGen::new().id(pill_hub::now_ms());

    let (l, t, p) = (links.clone(), thread.clone(), g.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    links.wake(&woken, vec![g.provider.clone()], EnsureOpts::default());
    tokio::time::sleep(A_WHILE).await;
    assert!(!made.is_finished(), "ensure_ready waits until links may be dialled");
    assert!(g.dials().is_empty(), "nothing is made, woken or reached before: {:?}", g.dials());
    assert!(runner.try_recv().is_err(), "the runner hears nothing before");

    links.let_dial();
    assert!(links.dialling());
    let why = tokio::time::timeout(WITHIN, made).await.expect("ensure_ready goes on once let").unwrap().unwrap_err();
    assert_ne!(why, DIALLING_REFUSED);
    assert!(g.dials().iter().any(|c| c.starts_with("create")), "the sandbox is made once let: {:?}", g.dials());
    // How its sandbox comes along (`SandboxStatus`) is said on the way.
    let heard = tokio::time::timeout(WITHIN, async {
        loop {
            match runner.recv().await.unwrap() {
                Msg::SandboxStatus { .. } => {}
                heard => break heard,
            }
        }
    })
    .await
    .expect("the runner hears of the woken thread");
    assert!(matches!(heard, Msg::SandboxFailed { ref thread, .. } if thread == &woken), "the runner hears the woken thread's sandbox could not be made");

    // Let once, refusing it again never lets it back.
    links.refuse_dial();
    links.let_dial();
    assert!(!links.dialling());
    let again = tokio::time::timeout(AT_ONCE, links.ensure_ready(&thread, std::slice::from_ref(&g.provider), EnsureOpts::default())).await.expect("at once").unwrap_err();
    assert_eq!(again, DIALLING_REFUSED);
    g.hub.stop().await;
}

/// Refused before it was let (a start that failed or was cancelled, or a
/// stop): whoever waited in `ensure_ready` or `wake` returns at once,
/// having dialled nothing, and the runner is told nothing (no turn is
/// failed for it); later calls return at once too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refused_before_it_was_let_everyone_waiting_returns_having_dialled_nothing() {
    let g = setup("dial-gate-refused").await;
    let transferred = g.keep_sleeping("sb-transfer-undecided");
    let (links, mut runner) = g.links();
    let thread: ThreadId = IdGen::new().id(pill_hub::now_ms());
    let woken: ThreadId = IdGen::new().id(pill_hub::now_ms());

    let (l, t, p) = (links.clone(), thread.clone(), g.provider.clone());
    let made = tokio::spawn(async move { l.ensure_ready(&t, std::slice::from_ref(&p), EnsureOpts::default()).await });
    links.wake(&woken, vec![g.provider.clone()], EnsureOpts::default());
    let (l, t) = (links.clone(), transferred.clone());
    let transfer = tokio::spawn(async move { l.ensure_connected_for_thread(&t, None).await.map(|got| got.map(|(link, _)| link)) });
    tokio::time::sleep(A_WHILE).await;
    assert!(!made.is_finished());
    assert!(!transfer.is_finished());

    links.refuse_dial();
    let why = tokio::time::timeout(AT_ONCE, made).await.expect("ensure_ready returns at once when refused").unwrap().unwrap_err();
    assert_eq!(why, DIALLING_REFUSED);
    let again = tokio::time::timeout(AT_ONCE, links.ensure_ready(&thread, std::slice::from_ref(&g.provider), EnsureOpts::default())).await.expect("at once").unwrap_err();
    assert_eq!(again, DIALLING_REFUSED);
    // Never let after it was refused.
    links.let_dial();
    assert!(!links.dialling());
    // A wake asked after the refusal is not failed either.
    let later: ThreadId = IdGen::new().id(pill_hub::now_ms());
    links.wake(&later, vec![g.provider.clone()], EnsureOpts::default());
    tokio::time::sleep(A_WHILE).await;
    assert!(runner.try_recv().is_err(), "the runner is told nothing of a refused wake (no SandboxFailed)");
    // The transfer that waited is never answered, so its job fails for
    // nothing, and it holds no lock of its thread meanwhile.
    assert!(!transfer.is_finished(), "a refused transfer's wake waits on, never failed");
    tokio::time::timeout(AT_ONCE, links.hold_for_tests(&transferred)).await.expect("the waiting transfer holds no lock of its thread");
    transfer.abort();
    assert!(g.dials().is_empty(), "nothing is made, woken or reached: {:?}", g.dials());
    g.hub.stop().await;
}

/// The links' recovery looks at nothing until links may be dialled: the
/// sleeping sandbox it would stop if still running is not asked of before
/// (`status`), only once let. Refused, it ends having done nothing, and
/// tells the runner nothing (no `NodeDown`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn recovery_waits_until_links_may_be_dialled_and_ends_when_refused() {
    let g = setup("dial-gate-recovery").await;
    g.keep_sleeping("sb-recovered");

    let (links, mut runner) = g.links();
    let recovering = links.start_recovering(links.prepare_recovering().await);
    tokio::time::sleep(A_WHILE).await;
    assert!(!recovering.is_finished(), "recovery waits until links may be dialled");
    assert!(g.dials_of("sb-recovered").is_empty(), "nothing is asked of before: {:?}", g.dials());
    links.let_dial();
    tokio::time::timeout(WITHIN, recovering).await.expect("recovery runs once let").unwrap();
    assert!(g.dials_of("sb-recovered").iter().any(|c| c.starts_with("status")), "the sleeping sandbox is looked at once let: {:?}", g.dials());
    assert!(runner.try_recv().is_err(), "a sandbox with no turn open is never said down");
    drop(links);

    let links_data = g.links_data.join("refused");
    std::fs::create_dir_all(&links_data).unwrap();
    let g = Gated { links_data, ..g };
    g.keep_sleeping("sb-refused");
    let (links, mut runner) = g.links();
    let recovering = links.start_recovering(links.prepare_recovering().await);
    tokio::time::sleep(A_WHILE).await;
    assert!(!recovering.is_finished());
    links.refuse_dial();
    tokio::time::timeout(AT_ONCE, recovering).await.expect("recovery ends at once when refused").unwrap();
    tokio::time::sleep(A_WHILE).await;
    assert!(runner.try_recv().is_err(), "a refused recovery tells the runner nothing");
    assert!(g.dials_of("sb-refused").is_empty(), "{:?}", g.dials());
    g.hub.stop().await;
}

/// The reaper looks at nothing until links may be dialled, and a refused
/// one ends; a reaper refused only once it runs ends at its next tick.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reaper_waits_until_links_may_be_dialled_and_ends_when_refused() {
    let g = setup("dial-gate-reaper").await;
    let (links, _runner) = g.links();
    let reaping = links.reaping();
    tokio::time::sleep(A_WHILE).await;
    assert!(!reaping.is_finished(), "the reaper waits");
    links.refuse_dial();
    tokio::time::timeout(AT_ONCE, reaping).await.expect("the reaper ends at once when refused").unwrap();

    let links_data = g.links_data.join("let");
    std::fs::create_dir_all(&links_data).unwrap();
    let g = Gated { links_data, ..g };
    let (links, _runner) = g.links();
    let reaping = links.reaping();
    links.let_dial();
    tokio::time::sleep(A_WHILE).await;
    assert!(!reaping.is_finished(), "a let reaper goes on");
    reaping.abort();
    g.hub.stop().await;
}

/// The queue of threads waiting for room is not looked at, so no idle
/// sandbox is put to sleep to make any, until links may be dialled; refused,
/// that ends too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_thread_is_let_in_from_the_queue_until_links_may_be_dialled() {
    let g = setup("dial-gate-queue").await;
    let (links, _runner) = g.links();
    let admitting = links.admitting();
    links.waits_for_room([None]);
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(links.room_looks(), 0, "not looked at before");
    links.let_dial();
    wait_for("the queue to be looked at once let", || links.room_looks() > 0).await;
    links.refuse_dial();
    links.waits_for_room([None]);
    tokio::time::timeout(AT_ONCE, admitting).await.expect("it ends once refused").unwrap();

    let links_data = g.links_data.join("refused");
    std::fs::create_dir_all(&links_data).unwrap();
    let g = Gated { links_data, ..g };
    let (links, _runner) = g.links();
    let admitting = links.admitting();
    links.waits_for_room([None]);
    links.refuse_dial();
    tokio::time::timeout(AT_ONCE, admitting).await.expect("at once").unwrap();
    assert_eq!(links.room_looks(), 0);
    g.hub.stop().await;
}

/// A member's wake of a thread's sleeping sandbox (from Settings) waits,
/// waking nothing, until links may be dialled; refused, it says so and
/// wakes nothing. A transfer's wake (a job handing its files on) alike.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_wake_and_a_transfer_wait_until_links_may_be_dialled() {
    let g = setup("dial-gate-member-wake").await;
    g.keep_sleeping("sb-asleep");
    g.keep_sleeping("sb-refused");
    let transferred = g.keep_sleeping("sb-transfer");
    // Its own: the first transfer's sandbox is let go once its provider
    // says it is gone.
    let refused_transfer = g.keep_sleeping("sb-refused-transfer");
    let (links, _runner) = g.links();

    let (l, p) = (links.clone(), g.provider.clone());
    let woken = tokio::spawn(async move { l.wake_sandbox(&p, "sb-asleep").await });
    let (l, t) = (links.clone(), transferred.clone());
    let transfer = tokio::spawn(async move { l.ensure_connected_for_thread(&t, None).await.map(|got| got.map(|(link, _)| link)) });
    tokio::time::sleep(A_WHILE).await;
    assert!(!woken.is_finished(), "a member's wake waits until links may be dialled");
    assert!(!transfer.is_finished(), "a transfer's wake waits until links may be dialled");
    assert!(g.dials().is_empty(), "{:?}", g.dials());

    links.let_dial();
    let unwoken = tokio::time::timeout(WITHIN, woken).await.expect("the wake goes on once let").unwrap().expect("the sandbox is a thread's").unwrap_err();
    assert_ne!(unwoken.why, DIALLING_REFUSED);
    wait_for("the sandbox to be woken", || g.dials_of("sb-asleep").iter().any(|c| c.starts_with("resume"))).await;
    let moved = tokio::time::timeout(WITHIN, transfer).await.expect("the transfer goes on once let").unwrap();
    assert_ne!(moved, Err(DIALLING_REFUSED.to_owned()));
    assert!(g.dials_of("sb-transfer").iter().any(|c| c.starts_with("resume")), "{:?}", g.dials());

    links.refuse_dial();
    let (l, p) = (links.clone(), g.provider.clone());
    let refused = tokio::time::timeout(AT_ONCE, async move { l.wake_sandbox(&p, "sb-refused").await }).await.expect("at once").expect("the sandbox is a thread's");
    assert_eq!(refused.unwrap_err().why, DIALLING_REFUSED);
    // A transfer that would need its sandbox reached is never answered once
    // refused (its job is failed for nothing), and holds no lock of its
    // thread while it waits: whatever else takes that lock goes on.
    let (l, t) = (links.clone(), refused_transfer.clone());
    let transfer = tokio::spawn(async move { l.ensure_connected_for_thread(&t, None).await.map(|got| got.map(|(link, _)| link)) });
    tokio::time::sleep(A_WHILE).await;
    assert!(!transfer.is_finished(), "a refused transfer's wake waits on, never failed");
    tokio::time::timeout(AT_ONCE, links.hold_for_tests(&refused_transfer)).await.expect("the waiting transfer holds no lock of its thread");
    transfer.abort();
    assert!(g.dials_of("sb-refused").is_empty(), "{:?}", g.dials());
    assert!(g.dials_of("sb-refused-transfer").is_empty(), "{:?}", g.dials());
    g.hub.stop().await;
}

/// A hub's own links are let be dialled once it has started (said it is
/// healthy), and refused once it stops.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_started_hub_dials_its_links_and_a_stopped_one_refuses_them() {
    let g = setup("dial-gate-hub").await;
    let links = g.hub.sandbox_links.clone();
    assert!(links.dialling(), "a hub that started (and said it is healthy) dials its links");
    g.hub.stop().await;
    assert!(!links.dialling(), "a stopped hub dials none");
    let thread: ThreadId = IdGen::new().id(pill_hub::now_ms());
    let why = tokio::time::timeout(AT_ONCE, links.ensure_ready(&thread, std::slice::from_ref(&g.provider), EnsureOpts::default())).await.expect("at once").unwrap_err();
    assert_eq!(why, DIALLING_REFUSED);
    let dials = dials_at(&g.here);
    assert!(dials.is_empty(), "{dials:?}");
}

/// A hub demoted by a move while it runs dials its links no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_demoted_while_it_runs_refuses_its_links() {
    let g = setup("dial-gate-demoted").await;
    let links = g.hub.sandbox_links.clone();
    assert!(links.dialling());
    g.hub.places.demote();
    wait_for("the demoted hub to refuse its links", || !links.dialling()).await;
    let thread: ThreadId = IdGen::new().id(pill_hub::now_ms());
    let why = tokio::time::timeout(AT_ONCE, links.ensure_ready(&thread, std::slice::from_ref(&g.provider), EnsureOpts::default())).await.expect("at once").unwrap_err();
    assert_eq!(why, DIALLING_REFUSED);
    assert!(g.dials().is_empty(), "{:?}", g.dials());
    g.hub.stop().await;
}

/// A hub demoted while its reaper puts idle sandboxes to sleep stops that
/// sweep where it is: none after the one being stopped is asked to stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_demoted_during_a_sweep_puts_no_further_sandbox_to_sleep() {
    let g = setup_with("dial-gate-demoted-sweep", |config| config.sandbox_check_ms = 50).await;
    let links = g.hub.sandbox_links.clone();
    std::fs::write(g.here.join("stop-held"), "").unwrap();
    for sandbox in ["sb-first", "sb-second"] {
        links.put_binding_for_tests(&Binding { last_active_at: g.clock.now(), ..g.binding(sandbox, BindingState::Running) }).unwrap();
    }
    let stops = || g.dials().into_iter().filter(|c| c.starts_with("stop")).count();
    assert_eq!(stops(), 0, "in use until now");
    // Both idle at once, so one sweep finds both.
    g.clock.advance(31 * 60_000);
    wait_for("the sweep to ask one to stop", || stops() > 0).await;
    assert_eq!(stops(), 1, "one at a time");
    // The signal alone: the record does not say the hub moved, so nothing
    // but the demotion stops the sweep.
    g.hub.places.demote();
    wait_for("the demoted hub to refuse its links", || !links.dialling()).await;
    tokio::time::sleep(A_WHILE).await;
    std::fs::remove_file(g.here.join("stop-held")).unwrap();
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(stops(), 1, "{:?}", g.dials());
    g.hub.stop().await;
}

/// A shadow hub (a copy read beside the one that runs) never dials its
/// links: refused from its start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shadow_hub_never_dials_its_links() {
    let scratch = Scratch::new("dial-gate-shadow");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(pill_hub::now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    config.shadow = true;
    let shadow = Hub::start(config, clock.clone()).await.expect("a shadow starts");
    assert!(!shadow.sandbox_links.dialling(), "a shadow dials no link");
    let thread: ThreadId = IdGen::new().id(pill_hub::now_ms());
    let why = tokio::time::timeout(AT_ONCE, shadow.sandbox_links.ensure_ready(&thread, &[], EnsureOpts::default())).await.expect("at once").unwrap_err();
    assert_eq!(why, DIALLING_REFUSED);
    shadow.stop().await;
}

/// A drained hub dials its links no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drained_hub_refuses_its_links() {
    let g = setup("dial-gate-drain").await;
    let links = g.hub.sandbox_links.clone();
    assert!(links.dialling());
    let Gated { hub, provider, here, .. } = g;
    let _ = hub.drain(Duration::from_secs(5)).await;
    assert!(!links.dialling(), "a drained hub dials none");
    let thread: ThreadId = IdGen::new().id(pill_hub::now_ms());
    let why = tokio::time::timeout(AT_ONCE, links.ensure_ready(&thread, std::slice::from_ref(&provider), EnsureOpts::default())).await.expect("at once").unwrap_err();
    assert_eq!(why, DIALLING_REFUSED);
    let dials = dials_at(&here);
    assert!(dials.is_empty(), "{dials:?}");
}

/// A start that fails once its sandbox links are made (here: its nodes'
/// port is taken) refuses them as it returns, so nothing left waiting on
/// them (its recovery, its reaper) dials, or waits for ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_start_refuses_the_links_it_made() {
    let scratch = Scratch::new("dial-gate-failed-start");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let clock = Arc::new(ManualClock::at(pill_hub::now_ms()));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.nodes = taken.local_addr().unwrap().to_string();
    pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let before = pill_hub::LINKS_REFUSED_BY_STARTS.load(std::sync::atomic::Ordering::Relaxed);
    let failed = Hub::start(config, clock.clone()).await;
    assert!(failed.is_err(), "the start fails on its taken nodes' port");
    assert!(pill_hub::LINKS_REFUSED_BY_STARTS.load(std::sync::atomic::Ordering::Relaxed) > before, "the failed start refused the links it made");
    drop(taken);
}
