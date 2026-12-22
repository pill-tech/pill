//! What a project has under way (`hub::Busy::of`) takes the paths a thread
//! registered (`focus_paths`) only from threads the project's work sees:
//! its own running and waiting threads (none straddling a sealed wall, none
//! of the assistant's conversations), and the threads holding its claims
//! whose claim its check-in governs (`AskSight::governed_claim_thread`). A
//! thread moved behind a sealed wall, one on the open side of an item moved
//! behind one, another project's thread or helper, the owner's assistant, a
//! contact's conversation, a thread that is gone and a straddler add no
//! paths: none is echoed in a ready item's conflict, a micro digest or a
//! batch dispatch's refusal, and none holds the project's work back. The
//! project's own threads, a sealed project's inside it and a Home thread on
//! open work still do, and a claimed item's own scope and lanes always
//! count.
//!
//! `itm_01M9TF4NAB6N69FC7XWZM6XDRJ` (`waves/active #12656`, `#12455 P2-2`).
//!
//! Run with `cargo test -p pill-record --test walls busy_focus_wall_isolation::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{SqliteStore, EVENT_COALESCE_MS, TOLD};
use serde_json::{json, Value};
use std::path::PathBuf;

const LEASE: Millis = 6 * HOUR;
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";
const DANA_PHONE: &str = "+1 555 0123";
/// A path only the project's own work may hold others back on.
const RUNNER: &str = "crates/hub/src/runner.rs";
const UNDER_WAY: &str = "under way";
/// An ungoverned claimed item's own path.
const HANDBOOK: &str = "/srv/repo/docs/handbook/guide.md";

// ----------------------------------------------------------------- setup

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A world kept in a file, so a test may write a row as an older record
/// keeps it.
fn file_world(tag: &str) -> (World, PathBuf) {
    let (store, path) = file_store(tag);
    (World::with(store), path)
}

fn file_store(tag: &str) -> (SqliteStore, PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-busy-focus-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (SqliteStore::open(&path).unwrap(), path)
}

/// Every overlap queues the new item behind the one it overlaps: a decided
/// overlap, so the items name each other.
struct Queues;

impl pill_record::FileDecider for Queues {
    fn decide(&self, _new: &pill_record::Candidate<'_>, _existing: &Item, _thing: &Thing, _rules: &[Rule]) -> pill_record::Verdict {
        pill_record::Verdict { decision: Decision::Queue, rule: None, note: Some("one at a time".into()) }
    }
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
/// (and one for open work beside it, once there are places at all).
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

/// An item under `outcome` for any agent, never started by the hub.
fn any_item(w: &mut World, outcome: &OutcomeId, title: &str) -> ItemId {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: None });
    file.auto_dispatch = Some(false);
    w.file(w.member(), file).0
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

/// The member moves `item` under `outcome`, its claim kept.
fn move_to(w: &mut World, item: &ItemId, outcome: &OutcomeId) {
    let claimed = w.item(item).claim.map(|c| c.thread);
    w.ok(w.member(), command("item.move", json!({ "item": item, "outcome": outcome })));
    let moved = w.item(item);
    assert_eq!(moved.outcome.as_ref(), Some(outcome), "moved");
    assert_eq!(moved.claim.map(|c| c.thread), claimed, "the claim is kept");
}

/// `thread` registers `paths` as what it works on; a thread that may not
/// register (a contact's conversation) has them written as an older record
/// keeps them. Its registry row says them either way.
fn focus(w: &mut World, path: &PathBuf, thread: &ThreadId, paths: &[&str]) {
    let register = Command::ThreadRegister(ThreadRegister {
        thread: None,
        title: "At work".into(),
        short_desc: "Working on what its paths say.".into(),
        focus_paths: Some(paths.iter().map(|p| p.to_string()).collect()),
        lineage_note: None,
        reason: None,
        expect_revision: None,
    });
    if w.send(World::agent(thread), register).is_err() {
        let raw = rusqlite::Connection::open(path).unwrap();
        let json = serde_json::to_string(paths).unwrap();
        let written = raw.execute("UPDATE thread_registry SET focus_paths_json = ?1 WHERE thread_id = ?2", [json.as_str(), thread.as_str()]).unwrap();
        assert_eq!(written, 1, "the premise: {thread} is registered");
    }
    assert_eq!(registered(path, thread), paths, "the premise: {thread} registered its paths");
}

/// The paths `thread`'s registry row keeps, read from the file itself.
fn registered(path: &PathBuf, thread: &ThreadId) -> Vec<String> {
    let raw = rusqlite::Connection::open(path).unwrap();
    let json: String = raw.query_row("SELECT focus_paths_json FROM thread_registry WHERE thread_id = ?", [thread.as_str()], |row| row.get(0)).unwrap();
    serde_json::from_str(&json).unwrap()
}

/// `item`'s claim written over to `thread`, as a record from before the
/// assistant's conversations were kept from work may keep it.
fn claim_over_to(w: &World, path: &PathBuf, item: &ItemId, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let written = raw
        .execute("UPDATE r_item SET claim_thread = ?1, body = json_set(body, '$.claim.thread', ?1) WHERE id = ?2", [thread.as_str(), item.as_str()])
        .unwrap();
    assert_eq!(written, 1);
    drop(raw);
    assert_eq!(w.item(item).claim.map(|c| c.thread), Some(thread.clone()), "the premise: the claim is the conversation's");
}

/// A thread that is gone, its claim and registry row left as an older
/// record keeps them.
fn forget(w: &World, path: &PathBuf, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(path).unwrap();
    assert_eq!(raw.execute("DELETE FROM r_thread WHERE id = ?", [thread.as_str()]).unwrap(), 1);
    drop(raw);
    assert!(w.store.find::<Thread>(thread.as_str()).unwrap().is_none(), "the premise: gone");
    assert!(!registered(path, thread).is_empty(), "the premise: its registry row is kept");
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

/// A contact on the iMessage line ([`assistant`] first) and their own
/// conversation, opened by their first message.
fn contact(w: &mut World, name: &str, phone: &str, seq: Millis) -> ThreadId {
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: name.into(),
            addresses: vec![Address { channel: "iMessage".into(), address: phone.into(), kind: Some("phone".into()) }],
            place: None,
            projects: Vec::new(),
        }),
    );
    let at = ChannelAddress { kind: "phone".into(), address: phone.into() };
    let landed = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at, format!("Hi, it's {name}"), seq))).unwrap();
    let conversation: ThreadId = events_of(&landed.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(thread_row(w, &conversation).contact_conversation(), "{name}'s own conversation");
    conversation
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
/// ready item per scope in `scopes` (held for its workhorse, Hive's to
/// place): the digest's conflict for each, the digest's words and row, the
/// close-burst and capacity micro digests that name them, and a Hive's
/// batch dispatch of them.
struct Seen {
    ready: Vec<ItemId>,
    conflicts: Vec<Option<String>>,
    digest: String,
    row: String,
    burst: String,
    capacity: String,
    dispatch: Vec<BatchResult>,
}

fn surfaces(w: &mut World, side: &Side, scopes: &[&str]) -> Seen {
    set_at_once(w, &side.role, 8);
    let closing: Vec<ItemId> = (0..3).map(|n| held_item(w, &side.outcome, &format!("Step {n}"), &side.role)).collect();
    let mut ready = Vec::new();
    for (n, scope) in scopes.iter().enumerate() {
        let mut file = item_under(&side.outcome, &format!("Probe {n}"));
        file.holder = Some(Holder::Agent { role: Some(side.role.clone()) });
        file.auto_dispatch = Some(false);
        file.touches = vec![(*scope).to_owned()];
        file.waits_on = vec![waits_on_item(&closing[2])];
        ready.push(w.file(w.member(), file).0);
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
    for item in &ready {
        assert!(burst.contains(item.as_str()), "the burst names what it unblocked: {burst}");
    }
    drain(w, &side.project);

    // The digest a check-in reads.
    let (digest, text) = w.store.check_in_digest(&side.project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let conflicts = ready
        .iter()
        .map(|id| digest.ready.iter().find(|r| r.item == *id).unwrap_or_else(|| panic!("{id} not ready in {text}")).conflict.clone())
        .collect();
    let row = serde_json::to_string(&digest).unwrap();

    // Room freed in the workhorse with Hive's work waiting: a capacity
    // micro check-in naming it.
    let room = w.thread_in(&side.project, &side.role, "Room");
    start(w, &room);
    let ended = end(w, &room);
    let capacity = told(w, &micro_of(&ended, "capacity_freed"));
    for item in &ready {
        assert!(capacity.contains(item.as_str()), "the capacity digest names what waits: {capacity}");
    }
    drain(w, &side.project);

    // Hive places them by hand.
    let dispatch = match w.ok(World::agent(&side.hive), command("item.batch", json!({ "project": side.project, "action": "dispatch", "items": ready, "role": side.role }))).output {
        Output::Batched { results, .. } => results,
        other => panic!("a batch answered {other:?}"),
    };
    Seen { ready, conflicts, digest: text, row, burst, capacity, dispatch }
}

fn result_of<'a>(results: &'a [BatchResult], item: &ItemId) -> &'a BatchResult {
    results.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} not in {results:?}"))
}

/// An item of `side` the hub starts itself, touching `scope`: whether it
/// was started as it was filed.
fn hub_starts(w: &mut World, side: &Side, scope: &str) -> bool {
    let item = for_the_hub(w, side, scope);
    w.item(&item).claim.is_some()
}

/// An item of `side` the hub starts itself, touching `scope`, as filed.
fn for_the_hub(w: &mut World, side: &Side, scope: &str) -> ItemId {
    let mut file = item_under(&side.outcome, &format!("Started by the hub: {scope}"));
    file.holder = Some(Holder::Agent { role: Some(side.role.clone()) });
    file.touches = vec![scope.to_owned()];
    let (item, _) = w.file(w.member(), file);
    assert!(w.item(&item).auto_dispatch, "the premise: the hub's to start");
    item
}

/// A world built by `build`, its project `side`: nothing of `secrets` is
/// said anywhere a ready item touching any of `scopes` is weighed, and
/// nothing holds one back.
fn never_seen(build: impl Fn() -> (World, Side), secrets: &[&str], scopes: &[&str]) {
    let (mut w, side) = build();
    let seen = surfaces(&mut w, &side, scopes);
    for (item, conflict) in seen.ready.iter().zip(&seen.conflicts) {
        assert_eq!(conflict, &None, "{item}: held back on what the project does not see");
    }
    for (what, said) in [("the digest", &seen.digest), ("the digest's row", &seen.row), ("the close burst", &seen.burst), ("the capacity digest", &seen.capacity)] {
        assert!(!said.contains("touches `"), "{what} says a path is under way: {said}");
        for secret in secrets {
            assert!(!said.contains(secret), "{what}: `{secret}` leaked: {said}");
        }
    }
    // The first starts; each after it may wait only on the first, started
    // beside it in the same pass (the probes' scopes meet each other).
    for (n, item) in seen.ready.iter().enumerate() {
        let found = result_of(&seen.dispatch, item);
        let said = serde_json::to_string(found).unwrap();
        for secret in secrets {
            assert!(!said.contains(secret), "dispatch: `{secret}` leaked: {said}");
        }
        if n == 0 || found.ok {
            assert!(found.ok, "{item}: dispatch refused: {said}");
        } else {
            assert_eq!(found.code.as_deref(), Some("path_overlap"), "{said}");
            // Named by the probe claimed in this pass, never a thread.
            assert_eq!(found.error.as_deref(), Some(format!("claimed `{}` touches `{}` {UNDER_WAY}", seen.ready[0], scopes[0]).as_str()), "{item}: held back on more than the probe started beside it: {said}");
        }
    }
    for scope in scopes {
        let (mut w, side) = build();
        assert!(hub_starts(&mut w, &side, scope), "the hub held `{scope}` back on what the project does not see");
    }
}

/// A world built by `build`, its project `side`: a ready item touching
/// `scope` waits on `path` under way, said by every surface.
fn held_back_on(build: impl Fn() -> (World, Side), path: &str, scope: &str) {
    let (mut w, side) = build();
    // The one thread registered on `path`: what the words name.
    let holder = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| w.store.registration(&t.id).unwrap().is_some_and(|r| r.focus_paths.iter().any(|p| p == path)))
        .map(|t| t.id)
        .collect::<Vec<_>>();
    assert_eq!(holder.len(), 1, "the premise: one thread on `{path}`: {holder:?}");
    let words = format!("thread `{}` touches `{path}` {UNDER_WAY}", holder[0]);
    let seen = surfaces(&mut w, &side, &[scope]);
    assert_eq!(seen.conflicts[0].as_deref(), Some(words.as_str()), "the digest: {}", seen.digest);
    assert!(seen.burst.contains(&format!("waits: {words}")), "the close burst: {}", seen.burst);
    assert!(seen.capacity.contains(&format!("waits: {words}")), "the capacity digest: {}", seen.capacity);
    let found = result_of(&seen.dispatch, &seen.ready[0]);
    assert!(!found.ok, "dispatched beside the project's own work: {found:?}");
    assert_eq!(found.code.as_deref(), Some("path_overlap"), "{found:?}");
    assert!(found.error.as_deref().is_some_and(|e| e.contains(path)), "{found:?}");
    // The hub defers it (still its own to start, unclaimed), and starts
    // work beside it that meets nothing under way.
    let (mut w, side) = build();
    let deferred = for_the_hub(&mut w, &side, scope);
    let row = w.item(&deferred);
    assert!(row.claim.is_none(), "the hub started it beside the project's own work: {row:?}");
    assert!(row.auto_dispatch && row.state == ItemState::Open, "deferred, not refused or turned off: {row:?}");
    assert!(hub_starts(&mut w, &side, "unrelated/path.rs"), "the hub starts work that meets nothing under way");
    assert!(w.item(&deferred).claim.is_none(), "still deferred");
}

// ------------------------------------------ (1) a thread moved behind a wall

/// A nested leaf folder of client work an item may touch (a broad
/// `clients/` is refused), holding [`VAULT_PATH`] and [`STRADDLE_PATH`]
/// one level down.
const CLIENTS_DIR: &str = "work/clients/accounts/2026/h2";
const VAULT_PATH: &str = "work/clients/accounts/2026/h2/nightjar-vault/deal.md";

/// An open project's item, claimed by a thread the member then moved into a
/// sealed project, where it registers what it works on.
fn moved_behind_a_wall() -> (World, Side) {
    let (mut w, path) = file_world("moved-behind");
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    let mover = w.role("Mover", |_| {});
    let claimed = any_item(&mut w, &open.outcome, "Claimed, then walled off");
    let far = w.thread_in(&open.project, &mover, "Nightjar ledger");
    claim(&mut w, &far, &claimed);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: far.clone(), project: Some(sealed.project.clone()) }));
    assert_eq!(thread_row(&w, &far).project.as_ref(), Some(&sealed.project), "the premise: behind the wall");
    assert_eq!(w.item(&claimed).claim.map(|c| c.thread), Some(far.clone()), "the premise: the claim is kept");
    focus(&mut w, &path, &far, &[VAULT_PATH]);
    (w, open)
}

#[test]
fn a_claim_thread_moved_behind_a_sealed_wall_adds_no_paths() {
    never_seen(moved_behind_a_wall, &["nightjar-vault", "deal.md"], &[CLIENTS_DIR, VAULT_PATH]);
    // Running there too.
    never_seen(
        || {
            let (mut w, open) = moved_behind_a_wall();
            let far = w.item(&w.store.all::<Item>().unwrap().into_iter().find(|i| i.claim.is_some()).unwrap().id).claim.unwrap().thread;
            start(&mut w, &far);
            (w, open)
        },
        &["nightjar-vault", "deal.md"],
        &[CLIENTS_DIR],
    );
}

// ------------------------------------------ (2) an item moved behind a wall

/// A nested leaf folder holding [`ROADMAP_PATH`] one level down.
const OPEN_SIDE_DIR: &str = "work/open-side/plans/2026/h2";
const ROADMAP_PATH: &str = "work/open-side/plans/2026/h2/secret-roadmap/q4.md";

/// An open project's thread and a Home thread each claim an open item the
/// member then moved into a sealed project; both register what they work
/// on.
fn items_moved_behind_a_wall() -> (World, Side) {
    let (mut w, path) = file_world("items-behind");
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    let theirs = held_item(&mut w, &open.outcome, "Open work, walled off", &open.role);
    let worker = w.thread_in(&open.project, &open.role, "Roadmap");
    claim(&mut w, &worker, &theirs);
    move_to(&mut w, &theirs, &sealed.outcome);
    let homes = any_item(&mut w, &open.outcome, "Home's work, walled off");
    let home = w.thread(None, "Home roadmap");
    claim(&mut w, &home, &homes);
    move_to(&mut w, &homes, &sealed.outcome);
    focus(&mut w, &path, &worker, &[ROADMAP_PATH]);
    focus(&mut w, &path, &home, &[ROADMAP_PATH]);
    (w, sealed)
}

#[test]
fn claim_threads_on_the_open_side_of_a_moved_item_add_no_paths() {
    never_seen(items_moved_behind_a_wall, &["secret-roadmap", "q4.md"], &[OPEN_SIDE_DIR, ROADMAP_PATH]);
}

// ---------------------------------------------- (3) open to open, a helper

/// A nested leaf folder holding [`MERGER_PATH`] one level down.
const DEALS_DIR: &str = "work/deals/desk/2026/h2";
const MERGER_PATH: &str = "work/deals/desk/2026/h2/atlas-merger/terms.md";

/// A thread of one open project and its helper, moved out to Home, each
/// claim an item the member then moved into another open project; both
/// register what they work on.
fn moved_to_another_project() -> (World, Side) {
    let (mut w, path) = file_world("open-to-open");
    let first = side(&mut w, "Spring launch");
    let second = side(&mut w, "Autumn fair");
    let helper_role = w.role("Helper", |_| {});
    let lead = w.thread_in(&first.project, &helper_role, "Lead");
    let leads = any_item(&mut w, &first.outcome, "The lead's");
    claim(&mut w, &lead, &leads);
    let helpers = any_item(&mut w, &first.outcome, "The helper's");
    let mut create = new_thread(None, "Look it up");
    create.parent = Some(ThreadParent { thread: lead.clone(), parent_as: ParentAs::Helper });
    let aide: ThreadId = made(&w.ok(World::agent(&lead), Command::ThreadCreate(create)));
    claim(&mut w, &aide, &helpers);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: aide.clone(), project: None }));
    assert_eq!(thread_row(&w, &aide).project, None, "the premise: the helper is outside projects");
    move_to(&mut w, &leads, &second.outcome);
    move_to(&mut w, &helpers, &second.outcome);
    focus(&mut w, &path, &lead, &[MERGER_PATH]);
    focus(&mut w, &path, &aide, &[MERGER_PATH]);
    (w, second)
}

#[test]
fn another_projects_thread_and_helper_add_no_paths() {
    never_seen(moved_to_another_project, &["atlas-merger", "terms.md"], &[DEALS_DIR, MERGER_PATH]);
}

// ------------------------------- (4) the assistant, a contact, a gone thread

/// A nested leaf folder holding [`DIARY_PATH`], [`DANA_PATH`] and
/// [`GONE_PATH`] one level down.
const PRIVATE_DIR: &str = "work/private/desk/2026/h2";
const DIARY_PATH: &str = "work/private/desk/2026/h2/assistant-notes/diary.md";
const DANA_PATH: &str = "work/private/desk/2026/h2/dana-chat/address.md";
const GONE_PATH: &str = "work/private/desk/2026/h2/gone-thread/plan.md";

/// An open project's items claimed by the owner's assistant, by a contact's
/// conversation (as an older record keeps it) and by a thread that is
/// gone, each having registered what it works on.
fn private_and_gone() -> (World, Side) {
    let (mut w, path) = file_world("private-gone");
    let open = side(&mut w, "Autumn fair");
    let theirs = any_item(&mut w, &open.outcome, "Book the van");
    let owners = assistant(&mut w);
    claim(&mut w, &owners, &theirs);
    focus(&mut w, &path, &owners, &[DIARY_PATH]);
    let danas = any_item(&mut w, &open.outcome, "Call the caterer");
    let dana = contact(&mut w, "Dana", DANA_PHONE, 2);
    let placeholder = w.thread_in(&open.project, &open.role, "Placeholder");
    claim(&mut w, &placeholder, &danas);
    claim_over_to(&w, &path, &danas, &dana);
    focus(&mut w, &path, &dana, &[DANA_PATH]);
    let orphan = held_item(&mut w, &open.outcome, "Hang the signs", &open.role);
    let gone = w.thread_in(&open.project, &open.role, "Signs");
    claim(&mut w, &gone, &orphan);
    focus(&mut w, &path, &gone, &[GONE_PATH]);
    forget(&w, &path, &gone);
    (w, open)
}

#[test]
fn the_assistants_a_contacts_and_a_gone_threads_paths_are_never_read() {
    never_seen(private_and_gone, &["assistant-notes", "diary.md", "dana-chat", "address.md", "gone-thread", "plan.md"], &[PRIVATE_DIR, DIARY_PATH, DANA_PATH, GONE_PATH]);
}

// ------------------------------------------------------- (5) a straddler

const STRADDLE_PATH: &str = "work/clients/accounts/2026/h2/straddle-memo/brief.md";

/// An open project's thread whose parent is sealed work, running or
/// waiting to: it straddles the wall, and registers what it works on.
fn straddling() -> (World, Side) {
    let (mut w, path) = file_world("straddler");
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    let root = w.thread(Some(&sealed.project), "Client work");
    let mut create = new_thread(Some(&open.project), "Straddles");
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    let straddler: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    assert_eq!(thread_row(&w, &straddler).project.as_ref(), Some(&open.project), "the premise: the open project's");
    focus(&mut w, &path, &straddler, &[STRADDLE_PATH]);
    // Running, or waiting for a place reaching both its sides: under way
    // either way.
    let wanted = want_turn(&mut w, &straddler);
    assert!(matches!(wanted, Output::Started | Output::Queued { .. }), "{wanted:?}");
    assert!(matches!(thread_row(&w, &straddler).state, ThreadState::Running | ThreadState::Queued), "the premise: under way");
    (w, open)
}

#[test]
fn a_running_thread_straddling_a_sealed_wall_adds_no_paths() {
    never_seen(straddling, &["straddle-memo", "brief.md"], &[CLIENTS_DIR, STRADDLE_PATH]);
}

// --------------------------------------------------- (6) what still holds

/// An open project's own thread, registered on [`RUNNER`], running.
fn own_running() -> (World, Side) {
    let (mut w, path) = file_world("own-running");
    let open = side(&mut w, "Spring launch");
    let worker = w.thread_in(&open.project, &open.role, "Runner");
    focus(&mut w, &path, &worker, &[RUNNER]);
    start(&mut w, &worker);
    (w, open)
}

/// An open project's own thread, registered on [`RUNNER`], idle between
/// turns with a claim of the project's.
fn own_idle_claim() -> (World, Side) {
    let (mut w, path) = file_world("own-idle");
    let open = side(&mut w, "Spring launch");
    let item = held_item(&mut w, &open.outcome, "Rework the runner", &open.role);
    let worker = w.thread_in(&open.project, &open.role, "Runner");
    claim(&mut w, &worker, &item);
    focus(&mut w, &path, &worker, &[RUNNER]);
    assert!(!matches!(thread_row(&w, &worker).state, ThreadState::Running | ThreadState::Queued), "the premise: idle");
    (w, open)
}

/// A sealed project's own thread, registered on [`RUNNER`], idle with a
/// claim of the project's.
fn sealed_idle_claim() -> (World, Side) {
    let (mut w, path) = file_world("sealed-idle");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    let item = held_item(&mut w, &sealed.outcome, "Rework the runner", &sealed.role);
    let worker = w.thread_in(&sealed.project, &sealed.role, "Runner");
    claim(&mut w, &worker, &item);
    focus(&mut w, &path, &worker, &[RUNNER]);
    (w, sealed)
}

/// A sealed project's own thread, registered on [`RUNNER`], running.
fn sealed_running() -> (World, Side) {
    let (mut w, path) = file_world("sealed-running");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    let worker = w.thread_in(&sealed.project, &sealed.role, "Runner");
    focus(&mut w, &path, &worker, &[RUNNER]);
    start(&mut w, &worker);
    (w, sealed)
}

/// A Home thread, registered on [`RUNNER`], claiming an open project's item.
fn home_on_open_work() -> (World, Side) {
    let (mut w, path) = file_world("home-open");
    let open = side(&mut w, "Spring launch");
    let item = any_item(&mut w, &open.outcome, "Rework the runner");
    let home = w.thread(None, "Home runner");
    claim(&mut w, &home, &item);
    focus(&mut w, &path, &home, &[RUNNER]);
    (w, open)
}

#[test]
fn the_projects_own_threads_still_hold_work_back() {
    held_back_on(own_running, RUNNER, RUNNER);
    held_back_on(own_idle_claim, RUNNER, RUNNER);
}

#[test]
fn a_sealed_projects_own_threads_still_hold_its_work_back() {
    held_back_on(sealed_idle_claim, RUNNER, RUNNER);
    held_back_on(sealed_running, RUNNER, RUNNER);
}

#[test]
fn a_home_thread_on_open_work_still_holds_it_back() {
    held_back_on(home_on_open_work, RUNNER, RUNNER);
}

/// A claimed item whose thread the project does not govern (moved behind a
/// sealed wall) still holds back by its own paths, touches, named overlaps
/// and lanes; only that thread's registered paths are left out.
#[test]
fn an_ungoverned_claims_own_scope_and_lanes_still_count() {
    let (store, path) = file_store("own-scope");
    let mut w = World::with(store.with_decider(Box::new(Queues)));
    let open = side(&mut w, "Spring launch");
    let sealed = side(&mut w, "Client A");
    seal(&mut w, &sealed.project);
    w.ok(w.member(), command("project.set_check_in_policy", json!({ "project": open.project, "lane_limits": { "hot": 1 } })));
    let mover = w.role("Mover", |_| {});
    // Filed first: the claimed item, filed after it about the same thing,
    // queues behind it, and the two name each other.
    let mut file = item_under(&open.outcome, "Names the claimed one");
    file.holder = Some(Holder::Agent { role: Some(open.role.clone()) });
    file.auto_dispatch = Some(false);
    file.things = vec![about("tracker.example/issue/7")];
    let (named, _) = w.file(w.member(), file);
    let mut file = item_under(&open.outcome, "Claimed, then walled off");
    file.holder = Some(Holder::Agent { role: None });
    file.auto_dispatch = Some(false);
    file.paths = vec![HANDBOOK.into()];
    file.touches = vec![RUNNER.into()];
    file.lanes = vec!["hot".into()];
    file.things = vec![about("tracker.example/issue/7")];
    let (claimed, _) = w.file(w.member(), file);
    assert!(w.item(&claimed).overlaps.iter().any(|o| o.other == named && o.decision == Decision::Queue), "the premise: a decided overlap");
    let far = w.thread_in(&open.project, &mover, "Nightjar ledger");
    claim(&mut w, &far, &claimed);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: far.clone(), project: Some(sealed.project.clone()) }));
    focus(&mut w, &path, &far, &[VAULT_PATH]);

    let probe = |w: &mut World, title: &str, paths: &[&str], touches: &[&str], lanes: &[&str]| {
        let mut file = item_under(&open.outcome, title);
        file.holder = Some(Holder::Agent { role: Some(open.role.clone()) });
        file.auto_dispatch = Some(false);
        file.paths = paths.iter().map(|p| p.to_string()).collect();
        file.touches = touches.iter().map(|t| t.to_string()).collect();
        file.lanes = lanes.iter().map(|l| l.to_string()).collect();
        w.file(w.member(), file).0
    };
    let scoped = probe(&mut w, "Beside its touches", &[], &[RUNNER], &[]);
    let pathed = probe(&mut w, "Beside its paths", &["/srv/repo/docs"], &[], &[]);
    let laned = probe(&mut w, "In its lane", &[], &[], &["hot"]);
    let walled = probe(&mut w, "Beside its thread's paths", &[], &[CLIENTS_DIR], &[]);
    // Past the startup grace of the items' own Hive workers (filing one
    // opened or told one, `hub::Placers::being_placed`): Hive's to place.
    w.pass(EVENT_COALESCE_MS);

    let (digest, text) = w.store.check_in_digest(&open.project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let conflict = |id: &ItemId| digest.ready.iter().find(|r| r.item == *id).unwrap_or_else(|| panic!("{id} not ready in {text}")).conflict.clone();
    // Named by the claimed item, never its claim thread across the wall.
    assert_eq!(conflict(&scoped).as_deref(), Some(format!("claimed `{claimed}` touches `{RUNNER}` {UNDER_WAY}").as_str()), "{text}");
    assert_eq!(conflict(&pathed).as_deref(), Some(format!("claimed `{claimed}` touches `{HANDBOOK}` {UNDER_WAY}").as_str()), "{text}");
    assert_eq!(conflict(&named).as_deref(), Some(format!("overlaps claimed `{claimed}`").as_str()), "{text}");
    assert_eq!(conflict(&laned).as_deref(), Some("lane `hot` full 1/1"), "{text}");
    assert_eq!(conflict(&walled), None, "{text}");
    assert!(!text.contains("nightjar-vault") && !serde_json::to_string(&digest).unwrap().contains("nightjar-vault"), "{text}");

    let results = match w.ok(World::agent(&open.hive), command("item.batch", json!({ "project": open.project, "action": "dispatch", "items": [scoped, pathed, named, laned, walled], "role": open.role }))).output {
        Output::Batched { results, .. } => results,
        other => panic!("a batch answered {other:?}"),
    };
    assert_eq!(result_of(&results, &scoped).code.as_deref(), Some("path_overlap"), "{results:?}");
    assert_eq!(result_of(&results, &pathed).code.as_deref(), Some("path_overlap"), "{results:?}");
    assert_eq!(result_of(&results, &scoped).error.as_deref(), Some(format!("claimed `{claimed}` touches `{RUNNER}` {UNDER_WAY}").as_str()), "{results:?}");
    assert!(!serde_json::to_string(&results).unwrap().contains(far.as_str()), "the claim thread across the wall is never named: {results:?}");
    assert_eq!(result_of(&results, &named).code.as_deref(), Some("overlap_conflict"), "{results:?}");
    assert_eq!(result_of(&results, &laned).code.as_deref(), Some("lane_wip_full"), "{results:?}");
    assert!(result_of(&results, &walled).ok, "{results:?}");
    assert!(!serde_json::to_string(&results).unwrap().contains("nightjar-vault"), "{results:?}");
}
