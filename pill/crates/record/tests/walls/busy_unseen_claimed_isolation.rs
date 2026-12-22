//! A claimed item a project's work does not see is left out of what the
//! project has under way (`hub::Busy::of`) and of its lane limits
//! (`hub::lane_wip_full`) altogether: one owed by a thread moved behind a
//! sealed wall, by one of the owner's assistant's conversations held from
//! work, or by a helper straddling a sealed wall once its parent moved
//! there. Its paths and touches are never echoed in a ready item's
//! conflict, a micro digest or a batch dispatch's answer, and hold nothing
//! back; its lanes count it nowhere, so the digest, the micro digests, a
//! Hive's batch dispatch, the hub's own dispatch and a direct claim all
//! agree a lane it is in has room. A claimed item the project's work sees
//! still holds work back by its own paths, touches and lanes everywhere:
//! one owed by no thread whose claim thread moved behind a sealed wall,
//! one owed by the project's own thread, and a sealed project's own inside
//! it.
//!
//! `itm_01M9VKJ8SMX8P33VMKWDMVEYY4` (`waves/active #14960`, `#13819 P2-1`).
//!
//! Run with `cargo test -p pill-record --test walls busy_unseen_claimed_isolation::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{SqliteStore, TOLD};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const LEASE: Millis = 6 * HOUR;
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";
const UNDER_WAY: &str = "under way";
/// The one limited lane: room for one claimed item.
const HOT: &str = "hot";
/// A ready item's path, holding a claimed item's path under it.
const PROBE_PATH: &str = "/srv/repo/clients";
/// A ready item's touch, holding a claimed item's touch under it: a
/// nested leaf folder (a broad `crates/` is refused).
const PROBE_TOUCH: &str = "work/crates/shared/mods/v2";

// ----------------------------------------------------------------- setup

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A scratch folder, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A world kept in a file, so a test may write a row as an older record
/// keeps it; its folder goes when it is dropped (after the world: fields
/// drop in order).
struct Built {
    w: World,
    side: Side,
    /// The claimed item on the secret: what holds the project's work back
    /// when its work sees it.
    blocker: ItemId,
    _scratch: Scratch,
}

fn file_world(tag: &str) -> (World, PathBuf, Scratch) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pill-busy-unseen-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scratch = Scratch(dir.clone());
    let db = dir.join("record.db");
    let store = SqliteStore::open(&db).unwrap();
    (World::with(store), db, scratch)
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// A project: its outcome, its workhorse and its Hive discussion.
#[derive(Clone)]
struct Side {
    project: ProjectId,
    outcome: OutcomeId,
    role: RoleId,
    hive: ThreadId,
}

fn side(w: &mut World, name: &str) -> Side {
    let project = w.project(name);
    let outcome = w.outcome(&project, "The work");
    let role = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    Side { project, outcome, role, hive }
}

/// `project` put behind a sealed wall, with a place of its own to run on
/// (and one for open work beside it).
fn seal(w: &mut World, project: &ProjectId) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault.clone()) }));
    let place = w.place("The vault machine", 16);
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet {
            inherit: false,
            target: ReachTarget::Place { place },
            reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![vault] }, ..Reach::nowhere() }),
            force: true,
        }),
    );
    w.place("The office machine", 16);
}

/// `project`'s lane [`HOT`] limited to one claimed item.
fn limit_hot(w: &mut World, project: &ProjectId) {
    w.ok(w.member(), command("project.set_check_in_policy", json!({ "project": project, "lane_limits": { HOT: 1 } })));
}

/// What a claimed item works on: a path and a touch only it names, and
/// the lane [`HOT`].
#[derive(Clone, Copy)]
struct Secret {
    path: &'static str,
    touch: &'static str,
    /// What of it must never be said where the project's work reads.
    words: &'static [&'static str],
}

const VAULT: Secret = Secret { path: "/srv/repo/clients/nightjar-vault/ledger.rs", touch: "work/crates/shared/mods/v2/secret_vault/mod.rs", words: &["nightjar-vault", "ledger.rs", "secret_vault"] };
const DIARY: Secret = Secret { path: "/srv/repo/clients/assistant-diary/notes.md", touch: "work/crates/shared/mods/v2/private_diary/mod.rs", words: &["assistant-diary", "notes.md", "private_diary"] };
const MEMO: Secret = Secret { path: "/srv/repo/clients/straddle-memo/brief.md", touch: "work/crates/shared/mods/v2/helper_secret/mod.rs", words: &["straddle-memo", "brief.md", "helper_secret"] };
const HANDBOOK: Secret = Secret { path: "/srv/repo/clients/handbook/guide.md", touch: "work/crates/shared/mods/v2/hub/mod.rs", words: &[] };
const RUNNER: Secret = Secret { path: "/srv/repo/clients/runner/plan.md", touch: "work/crates/shared/mods/v2/runner/mod.rs", words: &[] };

fn scoped(file: &mut ItemFile, secret: Secret) {
    file.holder = Some(Holder::Agent { role: None });
    file.auto_dispatch = Some(false);
    file.paths = vec![secret.path.into()];
    file.touches = vec![secret.touch.into()];
    file.lanes = vec![HOT.into()];
}

/// An item under `outcome` for any agent, on `secret`, never started by the
/// hub.
fn item_on(w: &mut World, outcome: &OutcomeId, title: &str, secret: Secret) -> ItemId {
    let mut file = item_under(outcome, title);
    scoped(&mut file, secret);
    w.file(w.member(), file).0
}

/// An item `thread` owes (under no outcome, in the thread's project), on
/// `secret`, never started by the hub.
fn owed_by(w: &mut World, outcome: &OutcomeId, thread: &ThreadId, title: &str, secret: Secret) -> ItemId {
    let mut file = item_under(outcome, title);
    file.outcome = None;
    file.thread = Some(thread.clone());
    scoped(&mut file, secret);
    let item = w.file(w.member(), file).0;
    assert_eq!(w.item(&item).thread.as_ref(), Some(thread), "the premise: owed by {thread}");
    item
}

/// An item under `outcome` held for `role`, never started by the hub.
fn held_item(w: &mut World, outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemId {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    w.file(w.member(), file).0
}

fn claim(w: &mut World, by: &ThreadId, item: &ItemId) {
    w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: LEASE }));
    assert_eq!(w.item(item).claim.map(|c| c.thread), Some(by.clone()), "the premise: claimed");
}

fn move_thread(w: &mut World, thread: &ThreadId, to: &ProjectId) {
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(to.clone()) }));
    assert_eq!(thread_row(w, thread).project.as_ref(), Some(to), "the premise: moved");
}

/// `item` owed by `thread` and under no outcome, as an older record keeps
/// it (no filing puts a project's item on the assistant's conversation).
fn owe_to(w: &World, db: &Path, item: &ItemId, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(db).unwrap();
    let written = raw
        .execute(
            "UPDATE r_item SET thread = ?1, outcome = NULL, body = json_set(body, '$.thread', ?1, '$.outcome', NULL) WHERE id = ?2",
            [thread.as_str(), item.as_str()],
        )
        .unwrap();
    assert_eq!(written, 1);
    drop(raw);
    let row = w.item(item);
    assert_eq!(row.thread.as_ref(), Some(thread), "the premise: owed by the conversation");
    assert_eq!(row.outcome, None, "the premise: under no outcome");
}

/// The premise of every world here: `item` is open, claimed, in `project`
/// and owed as `owed` says.
fn premise(w: &World, item: &ItemId, project: &ProjectId, owed: Option<&ThreadId>) {
    let row = w.item(item);
    assert_eq!(row.state, ItemState::Open, "the premise: open");
    assert!(row.claim.is_some(), "the premise: claimed");
    assert_eq!(row.project.as_ref(), Some(project), "the premise: in the project");
    assert_eq!(row.thread.as_ref(), owed, "the premise: owed by {owed:?}");
    assert_eq!(row.lanes, vec![HOT.to_owned()], "the premise: in the lane");
}

fn want_turn(w: &mut World, thread: &ThreadId) -> Output {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap().output
}

fn start(w: &mut World, thread: &ThreadId) {
    assert_eq!(want_turn(w, thread), Output::Started);
    assert_eq!(thread_row(w, thread).state, ThreadState::Running, "the premise: running");
}

fn end(w: &mut World, thread: &ThreadId) -> Applied {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap()
}

/// Every message waiting in the project's threads taken, as a turn would.
fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
}

fn set_at_once(w: &mut World, role: &RoleId, at_once: u32) {
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: role.clone(),
            name: None,
            model: None,
            harness: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: None,
            may_use: None,
            drafts_outward: None,
            asks_first: None,
            at_once: Some(at_once),
            compact: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    );
}

/// The iMessage line, with the owner's own conversation on it opened: his
/// assistant thread, outside every project.
fn assistant(w: &mut World) -> ThreadId {
    let at = |kind: &str, address: &str| ChannelAddress { kind: kind.into(), address: address.into() };
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

// ----------------------------------------------------------------- probes

/// A ready item of the project, meeting a claimed item one way only.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Probe {
    /// Its path holds the claimed item's path.
    Path,
    /// Its touch holds the claimed item's touch.
    Touch,
    /// It is in the claimed item's lane.
    Lane,
}

const PROBES: [Probe; 3] = [Probe::Path, Probe::Touch, Probe::Lane];

impl Probe {
    fn shape(self, file: &mut ItemFile) {
        match self {
            Probe::Path => file.paths = vec![PROBE_PATH.into()],
            Probe::Touch => file.touches = vec![PROBE_TOUCH.into()],
            Probe::Lane => file.lanes = vec![HOT.into()],
        }
    }

    /// What holds it back beside `blocker`, a claimed item on `secret` the
    /// project's work sees: named by the item, never its claim thread.
    fn held_by(self, secret: Secret, blocker: &ItemId) -> String {
        match self {
            Probe::Path => format!("claimed `{blocker}` touches `{}` {UNDER_WAY}", secret.path),
            Probe::Touch => format!("claimed `{blocker}` touches `{}` {UNDER_WAY}", secret.touch),
            Probe::Lane => format!("lane `{HOT}` full 1/1"),
        }
    }

    fn code(self) -> &'static str {
        match self {
            Probe::Path | Probe::Touch => "path_overlap",
            Probe::Lane => "lane_wip_full",
        }
    }
}

// --------------------------------------------------------------- surfaces

/// What the hub tells a hidden check-in, all of it, waiting in its queue.
fn told(w: &World, thread: &ThreadId) -> String {
    thread_row(w, thread).queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

/// The one micro check-in `applied` opened for `trigger`: its thread.
fn micro_of(applied: &Applied, trigger: &str) -> ThreadId {
    let micro = events_of(&applied.events, EventKind::ProjectMicroCheckIn);
    assert_eq!(micro.len(), 1, "one {trigger} micro check-in: {:?}", applied.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(micro[0].detail["trigger"], trigger);
    micro[0].detail["thread"].as_str().unwrap().parse().unwrap()
}

/// Every surface that says what holds a ready item of `side` back, for one
/// ready item per [`Probe`] (held for its workhorse, Hive's to place): the
/// digest's conflict for each and its lane loads, the digest's words and
/// row, the close-burst and capacity micro digests that name them, and a
/// Hive's batch dispatch of them.
struct Seen {
    ready: Vec<(Probe, ItemId)>,
    conflicts: Vec<Option<String>>,
    /// The digest's load of [`HOT`]: used and limit.
    hot: (u32, u32),
    digest: String,
    row: String,
    burst: String,
    capacity: String,
    dispatch: Vec<BatchResult>,
}

fn surfaces(w: &mut World, side: &Side) -> Seen {
    set_at_once(w, &side.role, 8);
    let closing: Vec<ItemId> = (0..3).map(|n| held_item(w, &side.outcome, &format!("Step {n}"), &side.role)).collect();
    let mut ready = Vec::new();
    for probe in PROBES {
        let mut file = item_under(&side.outcome, &format!("Probe {probe:?}"));
        file.holder = Some(Holder::Agent { role: Some(side.role.clone()) });
        file.auto_dispatch = Some(false);
        file.waits_on = vec![waits_on_item(&closing[2])];
        probe.shape(&mut file);
        ready.push((probe, w.file(w.member(), file).0));
    }
    drain(w, &side.project);
    w.pass(HOUR);

    // Three closes: a close-burst micro check-in naming what they unblocked.
    let mut burst = None;
    for item in &closing {
        let closed = w.close(item, "done");
        if !events_of(&closed.events, EventKind::ProjectMicroCheckIn).is_empty() {
            burst = Some(micro_of(&closed, "close_burst"));
        }
        w.pass(MINUTE);
    }
    let burst = told(w, &burst.expect("a close-burst micro check-in"));
    for (_, item) in &ready {
        assert!(burst.contains(item.as_str()), "the burst names what it unblocked: {burst}");
    }
    drain(w, &side.project);

    // The digest a check-in reads.
    let (digest, text) = w.store.check_in_digest(&side.project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let conflicts = ready
        .iter()
        .map(|(_, id)| digest.ready.iter().find(|r| r.item == *id).unwrap_or_else(|| panic!("{id} not ready in {text}")).conflict.clone())
        .collect();
    let hot = digest.lanes.iter().find(|l| l.lane == HOT).map(|l| (l.used, l.limit)).unwrap_or_else(|| panic!("no `{HOT}` lane in {text}"));
    let row = serde_json::to_string(&digest).unwrap();

    // Room freed in the workhorse with Hive's work waiting: a capacity
    // micro check-in naming it.
    let room = w.thread_in(&side.project, &side.role, "Room");
    start(w, &room);
    let ended = end(w, &room);
    let capacity = told(w, &micro_of(&ended, "capacity_freed"));
    for (_, item) in &ready {
        assert!(capacity.contains(item.as_str()), "the capacity digest names what waits: {capacity}");
    }
    drain(w, &side.project);

    // Hive places them by hand.
    let items: Vec<&ItemId> = ready.iter().map(|(_, id)| id).collect();
    let dispatch = match w.ok(World::agent(&side.hive), command("item.batch", json!({ "project": side.project, "action": "dispatch", "items": items, "role": side.role }))).output {
        Output::Batched { results, .. } => results,
        other => panic!("a batch answered {other:?}"),
    };
    Seen { ready, conflicts, hot, digest: text, row, burst, capacity, dispatch }
}

fn result_of<'a>(results: &'a [BatchResult], item: &ItemId) -> &'a BatchResult {
    results.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} not in {results:?}"))
}

/// A [`Probe`] of `side` the hub starts itself, as filed.
fn for_the_hub(w: &mut World, side: &Side, probe: Probe) -> ItemId {
    let mut file = item_under(&side.outcome, &format!("Started by the hub: {probe:?}"));
    file.holder = Some(Holder::Agent { role: Some(side.role.clone()) });
    probe.shape(&mut file);
    let (item, _) = w.file(w.member(), file);
    assert!(w.item(&item).auto_dispatch || w.item(&item).claim.is_some(), "the premise: the hub's to start");
    item
}

/// How a claim is made by hand: each way `lane_wip_full` refuses one.
#[derive(Clone, Copy, Debug)]
enum Direct {
    /// A fresh worker's `item.claim`.
    Claim,
    /// Hive starting a worker with `thread.create { claim_item }`.
    Create,
    /// A fresh worker filing it and claiming it in one step,
    /// `item.file { claim }`.
    File,
}

const DIRECT: [Direct; 3] = [Direct::Claim, Direct::Create, Direct::File];

/// A [`Probe::Lane`] item of `side`, never started by the hub, claimed
/// directly as `how` says.
fn claim_directly(w: &mut World, side: &Side, how: Direct) -> Result<Applied, Rejected> {
    let mut file = item_under(&side.outcome, "Claimed by hand");
    file.holder = Some(Holder::Agent { role: Some(side.role.clone()) });
    file.auto_dispatch = Some(false);
    Probe::Lane.shape(&mut file);
    match how {
        Direct::Claim => {
            let (item, _) = w.file(w.member(), file);
            let worker = w.thread_in(&side.project, &side.role, "Claimer");
            w.send(World::agent(&worker), Command::ItemClaim(ItemClaim { item, thread: None, lease: LEASE }))
        }
        Direct::Create => {
            let (item, _) = w.file(w.member(), file);
            let mut create = new_thread(Some(&side.project), "Claims it");
            create.role = Some(side.role.clone());
            create.claim_item = Some(item);
            w.send(World::agent(&side.hive), Command::ThreadCreate(create))
        }
        Direct::File => {
            let worker = w.thread_in(&side.project, &side.role, "Filer");
            file.claim = Some(NewClaim { thread: None, lease: LEASE });
            let filed = w.send(World::agent(&worker), Command::ItemFile(file));
            if let Ok(applied) = &filed {
                let Output::Filed { item, .. } = &applied.output else { panic!("filing gave {:?}", applied.output) };
                assert_eq!(w.item(item).claim.map(|c| c.thread), Some(worker), "filed and claimed in one step");
            }
            filed
        }
    }
}

/// A world built by `build`: nothing of `secret` is said anywhere a ready
/// item of its project is weighed, its lane has room everywhere, and
/// nothing holds a probe back: not the digest, the micro digests, a Hive's
/// batch dispatch, the hub's own dispatch, nor a direct claim.
fn never_seen(build: impl Fn() -> Built, secret: Secret) {
    let mut b = build();
    let seen = surfaces(&mut b.w, &b.side);
    for ((probe, item), conflict) in seen.ready.iter().zip(&seen.conflicts) {
        assert_eq!(conflict, &None, "{probe:?} {item}: held back on what the project does not see: {}", seen.digest);
    }
    assert_eq!(seen.hot, (0, 1), "the digest counts in `{HOT}` what the project does not see: {}", seen.digest);
    assert!(seen.digest.contains(&format!("{HOT} 0/1")), "the digest's lanes: {}", seen.digest);
    assert!(seen.capacity.contains(&format!("{HOT} 0/1")), "the capacity digest's lanes: {}", seen.capacity);
    for (what, said) in [("the digest", &seen.digest), ("the digest's row", &seen.row), ("the close burst", &seen.burst), ("the capacity digest", &seen.capacity)] {
        assert!(!said.contains("touches `"), "{what} says a path is under way: {said}");
        assert!(!said.contains(&format!("lane `{HOT}` full")), "{what} says the lane is full: {said}");
        assert!(!said.contains(&format!("{HOT} 1/1")), "{what} counts the lane full: {said}");
        assert!(!said.contains("waits:"), "{what} holds a probe back: {said}");
        for word in secret.words {
            assert!(!said.contains(word), "{what}: `{word}` leaked: {said}");
        }
    }
    let said = serde_json::to_string(&seen.dispatch).unwrap();
    for word in secret.words {
        assert!(!said.contains(word), "dispatch: `{word}` leaked: {said}");
    }
    for (probe, item) in &seen.ready {
        let found = result_of(&seen.dispatch, item);
        assert!(found.ok, "{probe:?} {item}: dispatch refused on what the project does not see: {found:?}");
    }
    for probe in PROBES {
        let mut b = build();
        let item = for_the_hub(&mut b.w, &b.side, probe);
        let row = b.w.item(&item);
        assert!(row.claim.is_some(), "{probe:?}: the hub held it back (or was refused) on what the project does not see: {row:?}");
    }
    for how in DIRECT {
        let mut b = build();
        if let Err(refused) = claim_directly(&mut b.w, &b.side, how) {
            panic!("a direct claim ({how:?}) refused on what the project does not see: {refused:?}");
        }
    }
}

/// A world built by `build`: a claimed item on `secret` the project's work
/// sees holds each probe back by its own path, touch and lane, said by
/// every surface, and its lane is full everywhere.
fn held_back(build: impl Fn() -> Built, secret: Secret) {
    let mut b = build();
    let seen = surfaces(&mut b.w, &b.side);
    for ((probe, item), conflict) in seen.ready.iter().zip(&seen.conflicts) {
        let words = probe.held_by(secret, &b.blocker);
        assert_eq!(conflict.as_deref(), Some(words.as_str()), "{probe:?} {item}: the digest: {}", seen.digest);
        assert!(seen.burst.contains(&format!("waits: {words}")), "{probe:?}: the close burst: {}", seen.burst);
        assert!(seen.capacity.contains(&format!("waits: {words}")), "{probe:?}: the capacity digest: {}", seen.capacity);
        let found = result_of(&seen.dispatch, item);
        assert!(!found.ok, "{probe:?}: dispatched beside the project's own claimed work: {found:?}");
        assert_eq!(found.code.as_deref(), Some(probe.code()), "{probe:?}: {found:?}");
        assert_eq!(found.error.as_deref(), Some(words.as_str()), "{probe:?}: {found:?}");
    }
    assert_eq!(seen.hot, (1, 1), "the digest's `{HOT}` load: {}", seen.digest);
    assert!(seen.digest.contains(&format!("{HOT} 1/1 FULL")), "the digest's lanes: {}", seen.digest);
    assert!(seen.capacity.contains(&format!("{HOT} 1/1 FULL")), "the capacity digest's lanes: {}", seen.capacity);
    // The hub defers each (still its own to start, unclaimed), held back
    // by the claimed item alone: once it closes, the hub starts it.
    for probe in PROBES {
        let mut b = build();
        let item = for_the_hub(&mut b.w, &b.side, probe);
        let row = b.w.item(&item);
        assert!(row.claim.is_none(), "{probe:?}: the hub started it beside the project's own claimed work: {row:?}");
        assert!(row.auto_dispatch && row.state == ItemState::Open, "{probe:?}: deferred, not refused or turned off: {row:?}");
        let blocker = b.blocker.clone();
        b.w.close(&blocker, "done");
        let row = b.w.item(&item);
        assert!(row.claim.is_some(), "{probe:?}: not started once what held it back closed: {row:?}");
    }
    // A direct claim is refused on the full lane, however it is made.
    for how in DIRECT {
        let mut b = build();
        let refused = claim_directly(&mut b.w, &b.side, how).expect_err("claimed past a full lane");
        assert!(format!("{refused:?}").contains(&format!("lane `{HOT}` full 1/1")), "{how:?}: {refused:?}");
    }
}

// ------------------------- (1) owed by a thread moved behind a sealed wall

/// An open project's item owed by its own thread, claimed by it; the member
/// then moved the thread into a sealed project, the item and its claim
/// kept in the open one.
fn owner_moved_behind_a_wall() -> Built {
    let (mut w, _, scratch) = file_world("owner-moved");
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    limit_hot(&mut w, &open.project);
    let mover = w.role("Mover", |_| {});
    let owner = w.thread_in(&open.project, &mover, "Nightjar ledger");
    let item = owed_by(&mut w, &open.outcome, &owner, "Owed, then walled off", VAULT);
    claim(&mut w, &owner, &item);
    move_thread(&mut w, &owner, &sealed.project);
    premise(&w, &item, &open.project, Some(&owner));
    assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(owner), "the premise: the claim is kept");
    Built { w, side: open, blocker: item, _scratch: scratch }
}

#[test]
fn a_claimed_item_owed_across_a_sealed_wall_is_never_under_way() {
    never_seen(owner_moved_behind_a_wall, VAULT);
}

// ------------------------- (2) owed by the assistant's conversation

/// An open project's item claimed by the owner's assistant and owed by it,
/// as an older record keeps it: held from work.
fn owed_by_the_assistant() -> Built {
    let (mut w, db, scratch) = file_world("assistant");
    let open = side(&mut w, "Autumn fair");
    limit_hot(&mut w, &open.project);
    let owners = assistant(&mut w);
    let item = item_on(&mut w, &open.outcome, "Book the van", DIARY);
    claim(&mut w, &owners, &item);
    owe_to(&w, &db, &item, &owners);
    premise(&w, &item, &open.project, Some(&owners));
    Built { w, side: open, blocker: item, _scratch: scratch }
}

#[test]
fn a_claimed_item_owed_by_the_assistants_conversation_is_never_under_way() {
    never_seen(owed_by_the_assistant, DIARY);
}

// ------------------------- (3) owed by a helper straddling a sealed wall

/// An open project's helper owes and claims an item of the project; the
/// member then moved its parent into a sealed project, so the helper
/// straddles the wall.
fn helper_straddling() -> Built {
    let (mut w, _, scratch) = file_world("helper-straddles");
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    limit_hot(&mut w, &open.project);
    let mover = w.role("Mover", |_| {});
    let parent = w.thread_in(&open.project, &mover, "Lead");
    let mut create = new_thread(Some(&open.project), "Look it up");
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&parent), Command::ThreadCreate(create)));
    assert_eq!(thread_row(&w, &helper).project.as_ref(), Some(&open.project), "the premise: the open project's helper");
    let item = owed_by(&mut w, &open.outcome, &helper, "The helper's", MEMO);
    claim(&mut w, &helper, &item);
    move_thread(&mut w, &parent, &sealed.project);
    assert_eq!(thread_row(&w, &helper).project.as_ref(), Some(&open.project), "the premise: the helper stays, straddling");
    premise(&w, &item, &open.project, Some(&helper));
    Built { w, side: open, blocker: item, _scratch: scratch }
}

#[test]
fn a_claimed_item_owed_by_a_straddling_helper_is_never_under_way() {
    never_seen(helper_straddling, MEMO);
}

// ------------------------- (3b) a sealed project's, owed by a thread moved out

const OPEN_SIDE: Secret = Secret { path: "/srv/repo/clients/open-side-notes/todo.md", touch: "work/crates/shared/mods/v2/open_side_secret/mod.rs", words: &["open-side-notes", "todo.md", "open_side_secret"] };

/// A sealed project's item owed by one of its discussions and claimed by
/// its own workhorse; the member then moved the discussion out into an
/// open project, the item and its claim kept in the sealed one.
fn owner_moved_out_of_a_wall() -> Built {
    let (mut w, _, scratch) = file_world("owner-moved-out");
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    let owner = w.discussion(&sealed.project, "Open-side notes");
    seal(&mut w, &sealed.project);
    limit_hot(&mut w, &sealed.project);
    let item = owed_by(&mut w, &sealed.outcome, &owner, "Owed, then moved out", OPEN_SIDE);
    let worker = w.thread_in(&sealed.project, &sealed.role, "Open-side worker");
    claim(&mut w, &worker, &item);
    move_thread(&mut w, &owner, &open.project);
    premise(&w, &item, &sealed.project, Some(&owner));
    assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(worker), "the premise: the claim is kept");
    Built { w, side: sealed, blocker: item, _scratch: scratch }
}

#[test]
fn a_sealed_projects_claimed_item_owed_by_a_thread_moved_out_is_never_under_way() {
    never_seen(owner_moved_out_of_a_wall, OPEN_SIDE);
}

// ------------------------- (4) owed by no thread, its claim walled off

/// An open project's item owed by no thread, claimed by a thread the member
/// then moved behind a sealed wall: the project's own work still.
fn ungoverned_claim() -> Built {
    let (mut w, _, scratch) = file_world("ungoverned");
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    limit_hot(&mut w, &open.project);
    let mover = w.role("Mover", |_| {});
    let item = item_on(&mut w, &open.outcome, "Claimed, then walled off", HANDBOOK);
    let far = w.thread_in(&open.project, &mover, "Far");
    claim(&mut w, &far, &item);
    move_thread(&mut w, &far, &sealed.project);
    premise(&w, &item, &open.project, None);
    Built { w, side: open, blocker: item, _scratch: scratch }
}

#[test]
fn an_ungoverned_claim_on_the_projects_own_item_still_holds_work_back() {
    held_back(ungoverned_claim, HANDBOOK);
}

// ------------------------- (5) owed by the project's own thread

/// An open project's item owed by its own workhorse thread, claimed by it.
fn owed_on_the_same_wall() -> Built {
    let (mut w, _, scratch) = file_world("same-wall");
    let open = side(&mut w, "Spring launch");
    limit_hot(&mut w, &open.project);
    let owner = w.thread_in(&open.project, &open.role, "Runner");
    let item = owed_by(&mut w, &open.outcome, &owner, "Rework the runner", RUNNER);
    claim(&mut w, &owner, &item);
    premise(&w, &item, &open.project, Some(&owner));
    Built { w, side: open, blocker: item, _scratch: scratch }
}

#[test]
fn a_claimed_item_owed_by_the_projects_own_thread_still_holds_work_back() {
    held_back(owed_on_the_same_wall, RUNNER);
}

// ------------------------- (6) a sealed project's own

/// A sealed project's item owed by its own thread, claimed by it.
fn sealed_own() -> Built {
    let (mut w, _, scratch) = file_world("sealed-own");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    limit_hot(&mut w, &sealed.project);
    let owner = w.thread_in(&sealed.project, &sealed.role, "Vault runner");
    let item = owed_by(&mut w, &sealed.outcome, &owner, "Rework the vault runner", VAULT);
    claim(&mut w, &owner, &item);
    premise(&w, &item, &sealed.project, Some(&owner));
    Built { w, side: sealed, blocker: item, _scratch: scratch }
}

#[test]
fn a_sealed_projects_own_claimed_item_still_holds_its_work_back() {
    held_back(sealed_own, VAULT);
}

// ------------------------- (7) a repo-root read grant beside leaf touches

/// A repo root a claimed item reads, as `item.paths` grants a node or a
/// sandbox (`itm_01MA4EE4TT3PDK78N45WMB07V7`).
const REPO_ROOT: &str = "/Volumes/External/pill";
const JOBS: &str = "pill/crates/hub/src/jobs.rs";
const COMPOSER: &str = "pill/client/app/src/thread/Composer.tsx";

/// A ready item of `side` held for its workhorse, on `paths` and `touches`.
fn ready_on(w: &mut World, side: &Side, title: &str, paths: &[&str], touches: &[&str]) -> ItemId {
    let mut file = item_under(&side.outcome, title);
    file.holder = Some(Holder::Agent { role: Some(side.role.clone()) });
    file.auto_dispatch = Some(false);
    file.paths = paths.iter().map(|p| (*p).into()).collect();
    file.touches = touches.iter().map(|t| (*t).into()).collect();
    w.file(w.member(), file).0
}

/// What the check-in digest says holds each of `items` back.
fn conflicts(w: &World, side: &Side, items: &[&ItemId]) -> Vec<Option<String>> {
    let (digest, text) = w.store.check_in_digest(&side.project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    items
        .iter()
        .map(|id| digest.ready.iter().find(|r| r.item == **id).unwrap_or_else(|| panic!("{id} not ready in {text}")).conflict.clone())
        .collect()
}

#[test]
fn a_repo_root_read_grant_beside_leaf_touches_holds_back_only_what_its_touches_meet() {
    let (mut w, _, _scratch) = file_world("repo-root-grant");
    let side = side(&mut w, "Spring launch");
    set_at_once(&mut w, &side.role, 8);
    let blocker = ready_on(&mut w, &side, "Rework the jobs table", &[REPO_ROOT], &[JOBS]);
    let worker = w.thread_in(&side.project, &side.role, "Jobs");
    claim(&mut w, &worker, &blocker);

    let composer_path = format!("{REPO_ROOT}/{COMPOSER}");
    let jobs_path = format!("{REPO_ROOT}/{JOBS}");
    let elsewhere = ready_on(&mut w, &side, "Composer polish", &[&composer_path], &[COMPOSER]);
    // Its own repo-root read grant beside a leaf touch holds it back on
    // nothing either.
    let granted = ready_on(&mut w, &side, "Composer copy", &[REPO_ROOT], &[COMPOSER]);
    let same_touch = ready_on(&mut w, &side, "Jobs retries", &[&composer_path], &[JOBS]);
    let same_path = ready_on(&mut w, &side, "Jobs audit", &[&jobs_path], &[]);
    drain(&mut w, &side.project);

    let held = |touch: &str| Some(format!("claimed `{blocker}` touches `{touch}` {UNDER_WAY}"));
    assert_eq!(
        conflicts(&w, &side, &[&elsewhere, &granted, &same_touch, &same_path]),
        vec![None, None, held(JOBS), held(JOBS)],
        "a read grant on the whole repo holds nothing back; the leaf touch still does",
    );
}

#[test]
fn a_repo_root_path_with_no_touches_still_holds_work_under_it_back() {
    let (mut w, _, _scratch) = file_world("repo-root-only");
    let side = side(&mut w, "Spring launch");
    set_at_once(&mut w, &side.role, 8);
    let blocker = ready_on(&mut w, &side, "Whole-repo sweep", &[REPO_ROOT], &[]);
    let worker = w.thread_in(&side.project, &side.role, "Sweep");
    claim(&mut w, &worker, &blocker);

    let composer_path = format!("{REPO_ROOT}/{COMPOSER}");
    let under = ready_on(&mut w, &side, "Composer polish", &[&composer_path], &[COMPOSER]);
    drain(&mut w, &side.project);

    assert_eq!(
        conflicts(&w, &side, &[&under]),
        vec![Some(format!("claimed `{blocker}` touches `{REPO_ROOT}` {UNDER_WAY}"))],
        "paths are all an item with no touches says it works on",
    );
}

/// One claimed item, then what the digest says holds back each item filed
/// after it: `(paths, touches)` each. A path the claimed item holds is
/// said as [`by_blocker`] says it.
fn held_beside(tag: &str, claimed: (&[&str], &[&str]), ready: &[(&[&str], &[&str])]) -> Vec<Option<String>> {
    let (mut w, _, _scratch) = file_world(tag);
    let side = side(&mut w, "Spring launch");
    set_at_once(&mut w, &side.role, 8);
    let blocker = ready_on(&mut w, &side, "Under way", claimed.0, claimed.1);
    let worker = w.thread_in(&side.project, &side.role, "Worker");
    claim(&mut w, &worker, &blocker);
    let items: Vec<ItemId> = ready.iter().enumerate().map(|(n, (paths, touches))| ready_on(&mut w, &side, &format!("Ready {n}"), paths, touches)).collect();
    drain(&mut w, &side.project);
    // Named by the claimed item, never its worker: said with the item's id
    // put back as [`by_blocker`] has it, so a test need not know the id.
    let named = format!("claimed `{blocker}` ");
    let said = conflicts(&w, &side, &items.iter().collect::<Vec<_>>());
    assert!(said.iter().flatten().all(|c| c.starts_with(&named) && !c.contains(worker.as_str())), "{said:?}");
    said.into_iter().map(|c| c.map(|c| by_blocker(&c[named.len()..]))).collect()
}

/// [`held_beside`]'s words for what its claimed item holds: `rest` after
/// the item named.
fn by_blocker(rest: &str) -> String {
    format!("claimed `the blocker` {rest}")
}

#[test]
fn a_repo_root_sweep_with_no_touches_holds_back_a_narrowed_item_in_the_repo() {
    assert_eq!(
        held_beside("probe-a", (&[REPO_ROOT], &[]), &[(&[REPO_ROOT], &[COMPOSER])]),
        vec![Some(by_blocker(&format!("touches `{REPO_ROOT}` {UNDER_WAY}")))],
        "the narrowed item's touch, anchored under its grant, is inside the sweep",
    );
}

#[test]
fn a_repo_root_sweep_with_no_touches_waits_for_a_narrowed_claim_in_the_repo() {
    assert_eq!(
        held_beside("probe-b", (&[REPO_ROOT], &[JOBS]), &[(&[REPO_ROOT], &[])]),
        vec![Some(by_blocker(&format!("touches `{REPO_ROOT}/{JOBS}` {UNDER_WAY}")))],
        "the claim's touch, anchored under its grant, is inside the sweep",
    );
}

#[test]
fn a_narrowed_item_touching_inside_a_claimed_crate_folder_is_held_back() {
    let hub_crate = format!("{REPO_ROOT}/pill/crates/hub");
    assert_eq!(
        held_beside("probe-c", (&[&hub_crate], &[]), &[(&[REPO_ROOT], &[JOBS]), (&[REPO_ROOT], &[COMPOSER])]),
        vec![Some(by_blocker(&format!("touches `{hub_crate}` {UNDER_WAY}"))), None],
        "a touch inside the claimed crate meets it; one outside does not",
    );
}

#[test]
fn a_home_rooted_grant_anchors_its_touches_as_a_repo_root_does() {
    const HOME_REPO: &str = "~/code/pill";
    let hub_crate = format!("{HOME_REPO}/pill/crates/hub");
    assert_eq!(
        held_beside("probe-home", (&[&hub_crate], &[]), &[(&[HOME_REPO], &[JOBS]), (&[HOME_REPO], &[COMPOSER])]),
        vec![Some(by_blocker(&format!("touches `{hub_crate}` {UNDER_WAY}"))), None],
        "`~/code/pill` and a touch inside the claimed crate meet it; one outside does not",
    );
}
