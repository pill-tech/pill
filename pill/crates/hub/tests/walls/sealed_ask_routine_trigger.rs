//! An `on: ask.*` routine is set off, and handed the ask's title and the
//! event's detail, only where its own work sees the whole ask (`#14557`
//! P2-4, `#11459` P2-1), end to end through a real hub: the hub's
//! `dispatch_on` builds the payload (`parts_of`: the ask's title, the
//! event's detail) for every routine on the event, and the record's gate
//! (`routine::event_in_reach`, for an ask `routine::ask_in_reach`) refuses it
//! quietly for one whose work the ask is kept from.
//!
//! The record's own sign-in for a sealed compartment's account
//! (`account::raise_connect_ask`: in no project, on no thread or item,
//! titled and detailed with the account's name) sets off only the routine
//! of the compartment the account is kept for: not the workspace's, not an
//! open project's, not another sealed compartment's, and none of them is
//! handed the account's name. The record's sign-in for an account kept
//! everywhere sets off the open routines (the workspace's, an open
//! project's) and no sealed compartment's, whose work is told only of what
//! covers it (`setting::reach_seen`). An account removed before its
//! sign-in's `ask.withdrawn` is dispatched no longer says whose it was:
//! that event sets off no routine at all, the compartment's own included.
//! While the key is still there, a member withdrawing its sign-in sets off
//! the covering compartment's `on: ask.withdrawn` routine alone.
//!
//! An item's events go the same way: each routine is handed one with no
//! thread or source its work does not see (`routine::event_told`), and the
//! telling of a source (`item.source_told`) sets off only those that see it.
//!
//! Every name and key here is synthetic.
//!
//! `itm_01M9W24W9GYTPB13V9RZKCKW3Q`, with `itm_01MA06NVP5MA52P4FPA9F8XRJT`
//! (`#19782`: a sign-in whose account is gone, or never was, sets off no
//! routine and is read by no thread).
//!
//! Run with `cargo test -p pill-hub --test walls sealed_ask_routine_trigger::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

const T0: i64 = 1_900_000_000_000;
const SEALED_KEY: &str = "Vault-only key 7f3a";
const SHARED_KEY: &str = "Shared key 2c9d";

fn made<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Created { row } => row.id.parse().expect("the id is of the kind asked for"),
        Output::Raised { ask } => ask.id.as_str().parse().expect("the id is of the kind asked for"),
        other => panic!("the command made no row: {other:?}"),
    }
}

struct Started {
    _scratch: Scratch,
    hub: Hub,
    owner: MemberId,
}

async fn start(name: &str) -> Started {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock).await.unwrap();
    Started { _scratch: scratch, hub, owner }
}

impl Started {
    fn me(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    async fn apply(&self, id: &str, command: Command) -> Applied {
        self.hub.record.apply(Envelope::new(id, self.me(), command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
    }

    async fn made<T: std::str::FromStr>(&self, id: &str, command: Command) -> T
    where
        T::Err: std::fmt::Debug,
    {
        made(&self.apply(id, command).await)
    }

    /// A project, without the Project setup discussion it opens on (its
    /// Hive's turn on it would keep it from being sealed while it runs).
    async fn project(&self, name: &str) -> ProjectId {
        let applied = self.apply(&format!("project {name}"), Command::ProjectCreate(serde_json::from_value(json!({ "name": name })).unwrap())).await;
        let setup = applied.events.iter().find(|e| e.kind == EventKind::ProjectCreated).and_then(|e| e.detail["setup_thread"].as_str()).map(|id| id.parse::<ThreadId>().unwrap());
        if let Some(thread) = setup {
            self.apply(&format!("project {name}'s setup"), Command::ThreadRemove(ThreadRemove { thread, only_if_empty: false })).await;
        }
        made(&applied)
    }

    async fn seal(&self, project: &ProjectId, name: &str) -> CompartmentId {
        let vault: CompartmentId = self.made(&format!("compartment {name}"), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })).await;
        self.apply(&format!("seal {name}"), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault.clone()) })).await;
        vault
    }

    async fn account(&self, name: &str, reach: Reach) {
        let add = AccountAdd {
            name: name.into(),
            provider: "a provider".into(),
            kind: AccountKind::Key,
            plan: String::new(),
            format: "messages".into(),
            address: "https://models.example".into(),
            credential: format!("the key of {name}"),
            key_in: None,
            models: Default::default(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        };
        self.apply(&format!("account {name}"), Command::AccountAdd(add)).await;
        self.apply(&format!("reach {name}"), Command::ReachSet(ReachSet { target: ReachTarget::Account { account: name.into() }, reach: Some(reach), force: true, inherit: false })).await;
    }

    /// An `on: ask.raised` routine in `scope`.
    async fn on_ask_raised(&self, scope: Scope, name: &str) -> RoutineId {
        self.on_event(scope, "ask.raised", name).await
    }

    /// An `on: <event>` routine in `scope`.
    async fn on_event(&self, scope: Scope, event: &str, name: &str) -> RoutineId {
        let when = RoutineWhen::On { event: event.into(), filter: None, debounce_ms: Some(1_000), coalesce: true };
        let create = RoutineCreate { id: None, scope, name: name.into(), note: String::new(), reads: None, when, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
        self.made(&format!("routine {name}"), Command::RoutineCreate(create)).await
    }

    /// The payloads each run of `routine` was handed.
    async fn payloads(&self, routine: &RoutineId) -> Vec<String> {
        let routine = routine.clone();
        self.hub
            .record
            .read(move |store| Ok(store.all::<Run>()?.into_iter().filter(|run| run.routine == routine).flat_map(|run| run.trigger.map(|t| t.payloads).unwrap_or_default()).collect()))
            .await
            .unwrap()
    }

    /// The payloads `routine` was handed: each run's, and those folded into
    /// its next.
    async fn handed(&self, routine: &RoutineId) -> Vec<String> {
        let mut given = self.payloads(routine).await;
        let routine = routine.clone();
        let folded = self.hub.record.read(move |store| store.find::<Routine>(routine.as_str())).await.unwrap().and_then(|row| row.pending);
        given.extend(folded.into_iter().flat_map(|trigger| trigger.payloads));
        given
    }

    /// The hub learns `account` needs signing in again: the record raises
    /// its own sign-in (`account::raise_connect_ask`).
    async fn record_sign_in(&self, account: &str) {
        self.hub
            .record
            .hub(format!("learned {account}"), Command::HubAccountLearned(AccountLearned { account: account.into(), learned: Learned::SignIn { cause: "token expired".into() } }))
            .await
            .unwrap();
        self.hub.settle().await;
    }
}

/// The routines on `ask.raised`: the workspace's, an open project's, a
/// sealed project's in the compartment the sealed key is kept for, and a
/// sibling sealed compartment's.
struct Routines {
    workspace: RoutineId,
    open: RoutineId,
    covering: RoutineId,
    sibling: RoutineId,
}

async fn walls(s: &Started) -> (Routines, ProjectId) {
    let launch = s.project("Spring launch").await;
    let client_a = s.project("Client A").await;
    let client_b = s.project("Client B").await;
    let clients = s.seal(&client_a, "Clients").await;
    s.seal(&client_b, "Others").await;
    s.account(SEALED_KEY, Reach { projects: ProjectReach::Compartments { compartments: vec![clients] }, ..Reach::nowhere() }).await;
    s.account(SHARED_KEY, Reach::everywhere()).await;
    let routines = Routines {
        workspace: s.on_ask_raised(Scope::Workspace, "Every ask").await,
        open: s.on_ask_raised(Scope::Project { project: launch }, "Launch asks").await,
        covering: s.on_ask_raised(Scope::Project { project: client_a.clone() }, "Client A asks").await,
        sibling: s.on_ask_raised(Scope::Project { project: client_b }, "Client B asks").await,
    };
    s.hub.settle().await;
    (routines, client_a)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_records_sealed_sign_in_reaches_only_its_compartments_routine() {
    let s = start("sealed-ask-routines").await;
    let (r, _) = walls(&s).await;

    // The sealed key's sign-in: only the covering compartment's routine is
    // set off and handed the account's name; no other is set off at all.
    s.record_sign_in(SEALED_KEY).await;
    let inside = s.payloads(&r.covering).await;
    assert_eq!(inside.len(), 1, "the covering compartment's routine is set off: {inside:?}");
    assert!(inside[0].contains(SEALED_KEY), "inside the wall it is told the account: {}", inside[0]);
    for (who, routine) in [("the workspace's", &r.workspace), ("an open project's", &r.open), ("a sibling compartment's", &r.sibling)] {
        let given = s.payloads(routine).await;
        assert!(given.is_empty(), "{who} routine was set off by the sealed sign-in: {given:?}");
    }

    // The shared key's sign-in is outside every project and names a key
    // open work may use: it sets off the open routines alone, never a
    // sealed compartment's.
    s.record_sign_in(SHARED_KEY).await;
    for (who, routine) in [("the workspace's", &r.workspace), ("an open project's", &r.open)] {
        let given = s.payloads(routine).await;
        assert_eq!(given.len(), 1, "{who} routine is set off by the open sign-in: {given:?}");
        assert!(given[0].contains(SHARED_KEY) && !given[0].contains(SEALED_KEY), "{who}: {}", given[0]);
    }
    let sibling = s.payloads(&r.sibling).await;
    assert!(sibling.is_empty(), "a sibling compartment's routine was set off by the open sign-in: {sibling:?}");
    let covering = s.payloads(&r.covering).await;
    assert_eq!(covering.len(), 1, "the covering compartment's routine is set off by its own sign-in alone: {covering:?}");
    assert!(!covering[0].contains(SHARED_KEY), "the covering compartment's routine was handed the open sign-in: {}", covering[0]);
    // Nothing kept anywhere outside the covering compartment names the
    // sealed key: no run, no folded payload, no routine row.
    let covering = r.covering.clone();
    let leaked: Vec<String> = s
        .hub
        .record
        .read(move |store| {
            let runs = store.all::<Run>()?.into_iter().filter(|run| run.routine != covering).map(|run| serde_json::to_string(&run).unwrap_or_default());
            let routines: Vec<String> = store.all::<Routine>()?.into_iter().filter(|row| row.id != covering).map(|row| serde_json::to_string(&row).unwrap_or_default()).collect();
            Ok(runs.chain(routines).filter(|text| text.contains(SEALED_KEY)).collect())
        })
        .await
        .unwrap();
    assert!(leaked.is_empty(), "the sealed key reached a routine outside its compartment: {leaked:?}");
}

/// The positive control for the removed key below: the record's sign-in
/// for the sealed key, withdrawn by the member while the key is still
/// there, sets off the covering compartment's `on: ask.withdrawn` routine
/// (handed the ask's title, which names the key) and none of the
/// workspace's, an open project's or a sibling compartment's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_sealed_sign_in_withdrawn_by_the_member_reaches_only_its_compartments_routine() {
    let s = start("sealed-ask-withdrawn-live").await;
    let launch = s.project("Spring launch").await;
    let client_a = s.project("Client A").await;
    let client_b = s.project("Client B").await;
    let clients = s.seal(&client_a, "Clients").await;
    s.seal(&client_b, "Others").await;
    s.account(SEALED_KEY, Reach { projects: ProjectReach::Compartments { compartments: vec![clients] }, ..Reach::nowhere() }).await;
    let covering = s.on_event(Scope::Project { project: client_a }, "ask.withdrawn", "Client A withdrawn asks").await;
    let outside = [
        ("the workspace's", s.on_event(Scope::Workspace, "ask.withdrawn", "Every withdrawn ask").await),
        ("an open project's", s.on_event(Scope::Project { project: launch }, "ask.withdrawn", "Launch withdrawn asks").await),
        ("a sibling compartment's", s.on_event(Scope::Project { project: client_b }, "ask.withdrawn", "Client B withdrawn asks").await),
    ];
    s.hub.settle().await;

    s.record_sign_in(SEALED_KEY).await;
    let ask: AskId = s
        .hub
        .record
        .read(|store| {
            Ok(store
                .all::<Ask>()?
                .into_iter()
                .find(|a| a.state == AskState::Open && a.parts.iter().any(|p| matches!(&p.spec, PartSpec::Connect { account: Some(name), .. } if name == SEALED_KEY)))
                .map(|a| a.id))
        })
        .await
        .unwrap()
        .expect("the record's open sign-in");
    let applied = s.apply("withdraw the sealed sign-in", Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() })).await;
    assert!(
        applied.events.iter().any(|e| e.kind == EventKind::AskWithdrawn && e.row.id == ask.as_str()),
        "the premise: the member withdrew it: {:?}",
        applied.events
    );
    let key_there = s.hub.record.read(|store| store.find::<Account>(SEALED_KEY)).await.unwrap();
    assert!(key_there.is_some(), "the premise: the key is still there");
    s.hub.settle().await;

    let inside = s.payloads(&covering).await;
    assert_eq!(inside.len(), 1, "the covering compartment's routine is set off by the withdrawal: {inside:?}");
    assert!(inside[0].contains(SEALED_KEY), "inside the wall it is told the account: {}", inside[0]);
    for (who, routine) in &outside {
        let given = s.payloads(routine).await;
        assert!(given.is_empty(), "{who} routine was set off by the sealed sign-in's withdrawal: {given:?}");
    }
}

/// The record's sign-in for the sealed key, the key then removed by the
/// member (`account::remove_row` removes the row before it withdraws the
/// sign-in): the hub dispatches its `ask.withdrawn` to every `on:
/// ask.withdrawn` routine, and the record sets off none of them, the
/// covering compartment's included. Nothing kept names the key.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_sealed_accounts_withdrawn_sign_in_sets_off_no_routine() {
    let s = start("sealed-ask-withdrawn-routines").await;
    let launch = s.project("Spring launch").await;
    let client_a = s.project("Client A").await;
    let client_b = s.project("Client B").await;
    let clients = s.seal(&client_a, "Clients").await;
    s.seal(&client_b, "Others").await;
    s.account(SEALED_KEY, Reach { projects: ProjectReach::Compartments { compartments: vec![clients] }, ..Reach::nowhere() }).await;
    let routines = [
        ("the workspace's", s.on_event(Scope::Workspace, "ask.withdrawn", "Every withdrawn ask").await),
        ("an open project's", s.on_event(Scope::Project { project: launch }, "ask.withdrawn", "Launch withdrawn asks").await),
        ("the covering compartment's", s.on_event(Scope::Project { project: client_a }, "ask.withdrawn", "Client A withdrawn asks").await),
        ("a sibling compartment's", s.on_event(Scope::Project { project: client_b }, "ask.withdrawn", "Client B withdrawn asks").await),
    ];
    s.hub.settle().await;

    s.record_sign_in(SEALED_KEY).await;
    let applied = s.apply("remove the sealed key", Command::AccountRemove(OnAccount { account: SEALED_KEY.into() })).await;
    assert!(
        applied.events.iter().any(|e| e.kind == EventKind::AskWithdrawn && e.row.kind == RowKind::Ask),
        "the premise: the sign-in is withdrawn with its account: {:?}",
        applied.events
    );
    s.hub.settle().await;

    for (who, routine) in &routines {
        let given = s.payloads(routine).await;
        assert!(given.is_empty(), "{who} routine was set off by the removed key's withdrawn sign-in: {given:?}");
    }
    let leaked: Vec<String> = s
        .hub
        .record
        .read(move |store| {
            let runs: Vec<String> = store.all::<Run>()?.into_iter().map(|run| serde_json::to_string(&run).unwrap_or_default()).collect();
            let routines: Vec<String> = store.all::<Routine>()?.into_iter().map(|row| serde_json::to_string(&row).unwrap_or_default()).collect();
            Ok(runs.into_iter().chain(routines).filter(|text| text.contains(SEALED_KEY)).collect())
        })
        .await
        .unwrap();
    assert!(leaked.is_empty(), "the removed sealed key reached a routine: {leaked:?}");
}

/// An item's events, through the same dispatch: each routine is handed the
/// event as its own work sees it (`Worker::told`). An open item's worker, its
/// reporter too, moves behind a wall: the open routines are still set off as
/// its claim is let go of and as the item closes, handed no id of that
/// thread; the telling of that source (`item.source_told`) sets off none of
/// them. A worker and reporter they see is named to them in both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_open_items_events_name_no_walled_thread_to_a_routine() {
    let s = start("sealed-item-events").await;
    let launch = s.project("Spring launch").await;
    let client_a = s.project("Client A").await;
    s.seal(&client_a, "Clients").await;
    let here = Scope::Project { project: launch.clone() };
    let mut routines = Vec::new();
    for (who, scope) in [("the workspace's", Scope::Workspace), ("the project's", here)] {
        let mut on = Vec::new();
        for event in ["item.released", "item.closed", "item.source_told"] {
            on.push(s.on_event(scope.clone(), event, &format!("{who} {event}")).await);
        }
        routines.push((who, on));
    }
    s.hub.settle().await;

    for moves in [false, true] {
        let title = if moves { "Proof the poster" } else { "Proof the banner" };
        let id = |what: &str| format!("{title}: {what}");
        let worker: ThreadId = s.made(&id("worker"), Command::ThreadCreate(serde_json::from_value(json!({ "project": launch, "title": title })).unwrap())).await;
        let filed = s.apply(&id("file"), Command::ItemFile(serde_json::from_value(json!({ "project": launch, "title": title, "source": { "kind": "thread", "thread": worker } })).unwrap())).await;
        let item = match &filed.output {
            Output::Filed { item, .. } => item.clone(),
            other => panic!("filing gave {other:?}"),
        };
        let by_worker = Envelope::new(id("claim"), Actor::Thread { thread: worker.clone() }, Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 3_600_000 }));
        s.hub.record.apply(by_worker).await.unwrap_or_else(|why| panic!("the claim was refused: {why:?}"));
        if moves {
            s.apply(&id("move"), Command::ThreadMove(ThreadMove { thread: worker.clone(), project: Some(client_a.clone()) })).await;
        }
        let claimed = item.clone();
        if s.hub.record.read(move |store| Ok(store.find::<Item>(claimed.as_str())?.and_then(|row| row.claim).is_some())).await.unwrap() {
            s.apply(&id("release"), Command::ItemRelease(serde_json::from_value(json!({ "item": item, "note": "Handed back." })).unwrap())).await;
        }
        s.apply(&id("close"), Command::ItemClose(serde_json::from_value(json!({ "item": item, "proof": { "kind": "manual", "note": "Done." } })).unwrap())).await;
        s.hub.settle().await;

        for (who, on) in &routines {
            let mut given = Vec::new();
            for routine in on {
                given.push(s.handed(routine).await.into_iter().filter(|payload| payload.contains(item.as_str())).collect::<Vec<_>>());
            }
            let [released, closed, told] = &given[..] else { panic!("three routines") };
            assert_eq!((released.len(), closed.len(), told.len()), (1, 1, usize::from(!moves)), "{who}, moved: {moves}: {given:?}");
            assert!(released[0].contains(title) && closed[0].contains("Done."), "{who} is told the rest: {given:?}");
            assert_eq!(released[0].contains(worker.as_str()), !moves, "{who} is told who let it go only where it sees it: {}", released[0]);
            assert_eq!(given.iter().flatten().any(|payload| payload.contains(worker.as_str())), !moves, "{who}: {given:?}");
        }
    }
}
