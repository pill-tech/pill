//! Duplicate work collapsing to one drive (Hive Mind v2, Wave HM-10), end
//! to end through the hub and a stand-in node, and the matcher and planner
//! behind it.
//!
//! The same work asked of ten threads at once collapses to the one that
//! takes it on: once it claims the item (or registers what it does), every
//! other running thread doing the same work is steered once, in its turn,
//! to stand down (`[System message — Duplicate work detected]`, at most 600
//! bytes, past the eight a stale-work change steers), and the leader is
//! never told to stand down by a thread it leads. Asked again minutes later,
//! each new thread is told on its first turn that the work is underway
//! (`[Active duplicate work]`, at most 350 bytes, in the message's context).
//! A coordinator and the workers it starts, two workers holding different
//! items on different files, an unrelated thread, an idle one and an item
//! filed unclaimed are told nothing; nor is anyone told across a wall, of a
//! contact's conversation, a hidden check-in, a project whose memory is
//! off, or a routine's thread taking work on. A thread registering what it
//! does is answered with what it overlaps (`thread_register` advisories).
//!
//! Run with `cargo test -p pill-hub --test duplicate_work duplicate_work_collapse::`.

use crate::common;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use pill_hub::clock::Clock;
use pill_hub::stale_work::{
    drive_view, duplicate_intent_match, duplicate_targets, exact_or_contained_path, grounded_title_words, is_file_like_identifier, leader_of, pick_leader, format_active_duplicate_notice, work_item, different_items, format_duplicate_notice, leader_drive, newest_work_claims, outranks, plan_duplicates, project_words, request_words, stood_down_for, walled_targets,
    ActiveWork, ClaimedWork, DuplicateLeader, DuplicateReason, PlanContext, ProjectView, ReactiveAction, ReactivePolicy, ReactiveStaleWork, ReadChange, StaleDispatchGuard, StaleSourceEvent, StaleSourceKind, StoodDownLedger, WorkActivity, ACTIVE_DUPLICATE_NOTICE_MOST,
    DELIVERED_KEPT_MS, DELIVERED_MOST, DUPLICATE_JACCARD_MIN, DUPLICATE_LARGER_MIN, DUPLICATE_MIN_SHARED, DUPLICATE_NOTICE_MOST, DUPLICATE_OVERLAP_MIN, DUPLICATE_SAME_PATH_OVERLAP_MIN, GROUNDED_TITLE_MIN, MAX_DUPLICATE_WORK_TARGETS, MAX_REACTIVE_TARGETS,
};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::transcript::MessageFrom;
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, Steer, TurnOutcome, SYSTEM_MESSAGE_FEATURE};
use pill_proto::{IdGen, NodeId, ProjectId, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const SECOND: i64 = 1_000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 3_600_000;
const WITHIN: Duration = Duration::from_secs(20);
/// How long nothing more is looked for, once what should come came.
const QUIET: Duration = Duration::from_millis(1_500);
const DUPLICATE: &str = "[System message — Duplicate work detected]";
const ACTIVE: &str = "[Active duplicate work]";
const KEY: &str = "the-key-this-node-was-given";

/// The work everyone asks for.
const REQUEST: &str = "Fix the checkout coupon rounding bug in the cart totals";
/// The same work, in other words.
const PARAPHRASE: &str = "Please fix the coupon rounding bug that breaks cart totals at checkout";
/// The item it is filed as.
const ITEM: &str = "Fix the checkout coupon rounding bug";
/// Other work of the same project.
const UNRELATED: &str = "Rotate the signing keys for the release pipeline";

struct World {
    _scratch: Scratch,
    hub: Hub,
    clock: Arc<ManualClock>,
    client: Client,
    node: StandIn,
    seq: HashMap<ThreadId, u64>,
    frames: Vec<HubFrame>,
}

impl World {
    async fn start(name: &str) -> World {
        // The thread_register lookup is given room on a loaded test machine.
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| std::env::set_var("PILL_HUB_COLLISION_READ_MS", "10000"));
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        config.node_away_ms = 600_000;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let node_id: NodeId = IdGen::new().id(1);
        let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(KEY) }));
        client.harness("a-harness");
        let node = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), node_id.as_str(), KEY, None, false, &["durable_steer", SYSTEM_MESSAGE_FEATURE]).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        let mut world = World { _scratch: scratch, hub, clock, client, node, seq: HashMap::new(), frames: Vec::new() };
        let places = world.client.get("rows", json!({ "kind": "place" }));
        if let Some(place) = places.as_array().unwrap().iter().map(|place| &place["row"]).find(|place| place["node"].as_str() == Some(node_id.as_str())) {
            let place = place["id"].as_str().unwrap().to_owned();
            world.client.done("place.update", json!({ "place": place, "at_once": 32 }));
        }
        world
    }

    fn project(&mut self, name: &str) -> String {
        self.client.project_with(name, json!({ "harness": "a-harness" })).0
    }

    /// A thread of `project` the member named, registered by its first
    /// message (never by itself).
    fn drive(&mut self, project: &str, title: &str) -> String {
        self.client.created("thread.create", json!({ "title": title, "project": project, "harness": "a-harness" }))
    }

    fn as_thread(&self, thread: &str) -> Client {
        connect_thread(&self.hub, &thread_id(thread), self.clock.now())
    }

    fn next_seq(&mut self, thread: &ThreadId) -> u64 {
        let seq = self.seq.entry(thread.clone()).or_insert(0);
        *seq += 1;
        *seq
    }

    async fn until<T>(&mut self, what: &str, wanted: impl Fn(&HubFrame) -> Option<T>) -> T {
        self.until_from(0, what, wanted).await
    }

    async fn until_from<T>(&mut self, from: usize, what: &str, wanted: impl Fn(&HubFrame) -> Option<T>) -> T {
        let deadline = Instant::now() + WITHIN;
        let mut looked = from;
        loop {
            if let Some(found) = self.frames[looked..].iter().find_map(&wanted) {
                return found;
            }
            looked = self.frames.len();
            let left = deadline.saturating_duration_since(Instant::now());
            let frame = self.node.next(left).await.unwrap_or_else(|why| panic!("waiting for {what}: {why}"));
            self.answer(&frame).await;
            self.frames.push(frame);
        }
    }

    async fn quiet(&mut self) {
        while let Ok(frame) = self.node.next(QUIET).await {
            self.answer(&frame).await;
            self.frames.push(frame);
        }
    }

    async fn answer(&mut self, frame: &HubFrame) {
        let id = match frame {
            HubFrame::CreateThread(create) => Some(create.id.clone()),
            HubFrame::Settings(settings) => Some(settings.id.clone()),
            HubFrame::Tools(tools) => Some(tools.id.clone()),
            HubFrame::Steer(steer) => Some(steer.id.clone()),
            _ => None,
        };
        if let Some(id) = id {
            self.node.applied(&id).await;
        }
    }

    fn turns_of(&self, thread: &str) -> Vec<StartTurn> {
        let id = thread_id(thread);
        self.frames
            .iter()
            .filter_map(|frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.clone()),
                _ => None,
            })
            .collect()
    }

    fn steers_of(&self, thread: &str) -> Vec<Steer> {
        let id = thread_id(thread);
        self.frames
            .iter()
            .filter_map(|frame| match frame {
                HubFrame::Steer(steer) if steer.thread == id => Some(steer.clone()),
                _ => None,
            })
            .collect()
    }

    /// The duplicate-work steers a thread was sent.
    fn stand_downs(&self, thread: &str) -> Vec<Steer> {
        self.steers_of(thread).into_iter().filter(|steer| steer.message.text.contains(DUPLICATE)).collect()
    }

    /// Every byte a thread was handed that tells of duplicate work, either
    /// way: its turns' words and contexts, and its steers'.
    fn duplicate_bytes(&self, thread: &str) -> usize {
        let told = |text: &str| [DUPLICATE, ACTIVE].iter().filter_map(|head| text.find(head)).map(|at| text[at..].len()).sum::<usize>();
        let turns = self.turns_of(thread).into_iter().map(|turn| told(&turn.message.text) + told(turn.message.context.as_deref().unwrap_or_default()));
        let steers = self.steers_of(thread).into_iter().map(|steer| told(&steer.message.text) + told(steer.message.context.as_deref().unwrap_or_default()));
        turns.chain(steers).sum()
    }

    async fn take_turn(&mut self, thread: &str, seen: usize) -> StartTurn {
        let id = thread_id(thread);
        let turn = loop {
            let turns = self.turns_of(thread);
            if turns.len() > seen {
                break turns[seen].clone();
            }
            let from = self.frames.len();
            self.until_from(from, &format!("turn {} of {thread}", seen + 1), |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == id => Some(()),
                _ => None,
            })
            .await;
        };
        self.node.applied(&turn.id).await;
        let seq = self.next_seq(&id);
        self.node.send(&NodeFrame::Entry(mark_piece(&id, seq, started()))).await;
        self.until("the start, acknowledged", |frame| acked(frame, &id, seq)).await;
        turn
    }

    /// Sends `text` to a thread, as the member, now.
    fn send(&mut self, thread: &str, text: &str) {
        self.client.done("thread.send", json!({ "thread": thread, "text": text }));
    }

    /// Sends a thread a message a minute on and runs the turn it starts.
    async fn run(&mut self, thread: &str, text: &str) -> StartTurn {
        self.run_after(thread, text, MINUTE).await
    }

    /// Sends a thread a message `after` on and runs the turn it starts.
    async fn run_after(&mut self, thread: &str, text: &str, after: i64) -> StartTurn {
        self.clock.advance(after);
        let seen = self.turns_of(thread).len();
        self.send(thread, text);
        self.take_turn(thread, seen).await
    }

    async fn end(&mut self, thread: &str) {
        let id = thread_id(thread);
        let seq = self.next_seq(&id);
        self.node.send(&NodeFrame::Entry(text_piece(&id, seq, seq, false, "Done for now"))).await;
        let seq = self.next_seq(&id);
        self.node.send(&NodeFrame::Entry(mark_piece(&id, seq, ended(TurnOutcome::Completed)))).await;
        self.until("the end, acknowledged", |frame| acked(frame, &id, seq)).await;
        self.client.at_rest(thread, 0, WITHIN);
    }

    /// An item of `project` the member files, unclaimed.
    fn item(&mut self, project: &str, title: &str, paths: &[&str]) -> String {
        let answer = self.client.done("item.file", json!({ "project": project, "title": title, "auto_dispatch": false, "paths": paths }));
        answer["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {answer}")).to_owned()
    }

    /// `thread` claims `item`, as itself.
    fn claim(&mut self, thread: &str, item: &str) -> Value {
        self.as_thread(thread).done("item.claim", json!({ "item": item, "lease": HOUR }))
    }

    async fn change_thread(&self, thread: &str, change: impl FnOnce(&mut pill_proto::Thread) + Send + 'static) {
        let key = thread.to_owned();
        let mut row = self.hub.record.read(move |store| store.find::<pill_proto::Thread>(&key)).await.unwrap().expect("the thread's row");
        change(&mut row);
        let raw = rusqlite::Connection::open(self.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        raw.execute("UPDATE r_thread SET body = ?2, state = ?3 WHERE id = ?1", rusqlite::params![thread, serde_json::to_string(&row).unwrap(), row.state.as_str()]).unwrap();
    }

    async fn stop(self) {
        drop(self.client);
        self.node.close().await;
        self.hub.stop().await;
    }
}

fn context_of(turn: &StartTurn) -> String {
    turn.message.context.clone().unwrap_or_default()
}

/// The turn-start block a turn was told, if any.
fn active_block(turn: &StartTurn) -> Option<String> {
    let context = context_of(turn);
    let at = context.find(ACTIVE)?;
    Some(context[at..].lines().next().unwrap_or_default().to_owned())
}

fn no_raw_ids(text: &str) {
    for prefix in ["thr_", "itm_", "prj_"] {
        assert!(!text.contains(prefix), "no raw ids: {text}");
    }
}

/// Turns a project's memory off, through the ask it raises.
fn memory_off(member: &mut Client, project: &str) {
    let asked = member.done("project.set_memory", json!({ "project": project, "on": false }));
    let ask = asked["output"]["ask"]["id"].as_str().expect("turning memory off is asked").to_owned();
    member.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "the app" }));
}

// ============================================================ end to end

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ten_drives_asked_at_once_collapse_to_the_one_that_claims_the_work() {
    let mut world = World::start("duplicate-work-at-once").await;
    let project = world.project("Shop");
    // A thread asked the same thing earlier, at rest now; another doing
    // other work, running.
    let twin = world.drive(&project, "Earlier twin");
    world.run(&twin, REQUEST).await;
    world.end(&twin).await;
    let keys = world.drive(&project, "Signing keys");
    world.run(&keys, UNRELATED).await;
    world.clock.advance(MINUTE);

    // Ten threads asked the same at one instant, all running before any
    // first turn ends (none has a last line yet).
    let drives: Vec<String> = (1..=10).map(|n| world.drive(&project, &format!("Drive {n}"))).collect();
    for drive in &drives {
        world.send(drive, REQUEST);
    }
    for drive in &drives {
        let turn = world.take_turn(drive, 0).await;
        assert!(active_block(&turn).is_none(), "asked together, told by the claim alone: {:?}", turn.message.context);
    }
    world.quiet().await;

    // The item filed unclaimed steers no one.
    let item = world.item(&project, ITEM, &["/srv/shop/cart/totals.rs"]);
    world.quiet().await;
    for drive in &drives {
        assert!(world.stand_downs(drive).is_empty(), "an unclaimed item steered {drive}");
    }

    // The first claims it: the other nine, past the eight a change steers,
    // are steered once, naming it, and it is steered never.
    assert!(drives.len() - 1 > MAX_REACTIVE_TARGETS);
    world.claim(&drives[0], &item);
    for drive in &drives[1..] {
        let id = thread_id(drive);
        let steer = world
            .until(&format!("the stand-down of {drive}"), |frame| match frame {
                HubFrame::Steer(steer) if steer.thread == id && steer.message.text.contains(DUPLICATE) => Some(steer.clone()),
                _ => None,
            })
            .await;
        let text = &steer.message.text;
        assert!(text.len() <= DUPLICATE_NOTICE_MOST, "{}", text.len());
        assert!(text.contains("'Drive 1' is already actively working on this") && text.contains("Stand down"), "{text}");
        no_raw_ids(text);
        assert!(matches!(steer.message.from, MessageFrom::System { .. }), "told as the hub's own: {:?}", steer.message.from);
    }

    // The second registers what it does, as the first does: the first is
    // never told to stand down, and the rest are told no more.
    world.clock.advance(SECOND);
    world.as_thread(&drives[1]).done("thread.register", json!({ "title": "Drive 2", "short_desc": REQUEST, "focus_paths": ["shop/cart/totals.rs"] }));
    world.quiet().await;
    assert!(world.stand_downs(&drives[0]).is_empty(), "the leader was told to stand down");
    assert_eq!(world.duplicate_bytes(&drives[0]), 0);
    for drive in &drives[1..] {
        assert_eq!(world.stand_downs(drive).len(), 1, "{drive} told once");
    }
    // The idle twin is never woken nor told; the unrelated thread is told
    // nothing.
    assert_eq!(world.turns_of(&twin).len(), 1, "the idle twin was woken");
    assert_eq!(world.duplicate_bytes(&twin), 0);
    assert_eq!(world.duplicate_bytes(&keys), 0);

    // HM-14: the index says which siblings stood down, and for whom. The
    // leader reads each of the nine as standing down for it (brief, as a
    // thread reads it), and nothing at all of the threads that stood down
    // for no one.
    let leader = json!(drives[0]);
    let mut as_leader = world.as_thread(&drives[0]);
    let brief = index_entries(&mut as_leader, json!({}));
    for drive in &drives[1..] {
        assert_eq!(entry_of(&brief, drive)["stood_down_for"], leader, "{drive}");
    }
    // The reader is never in its own index.
    assert!(brief.iter().all(|entry| entry["thread"] != drives[0].as_str()), "{brief:?}");
    for other in [&twin, &keys] {
        let entry = entry_of(&brief, other);
        assert!(entry.get("stood_down_for").is_none(), "0 bytes for a thread that stood down for no one: {entry}");
    }
    // Full, the key is always there (`null` for no one), and the member
    // reads it as the leader does: the leader is on the same page.
    let full = index_entries(&mut world.client, json!({ "view": "full" }));
    for drive in &drives[1..] {
        assert_eq!(entry_of(&full, drive)["stood_down_for"], leader, "{drive}");
    }
    for other in [&drives[0], &twin, &keys] {
        assert_eq!(entry_of(&full, other)["stood_down_for"], Value::Null, "{other}");
    }
    let brief = index_entries(&mut world.client, json!({ "view": "brief" }));
    assert!(entry_of(&brief, &twin).get("stood_down_for").is_none());
    assert_eq!(entry_of(&brief, &drives[1])["stood_down_for"], leader);
    // A page the leader is not on names it never (nothing of a thread the
    // reader does not see there), save to the leader itself.
    let alone = index_entries(&mut world.client, json!({ "view": "full", "root_thread": drives[1] }));
    assert_eq!(alone.len(), 1, "{alone:?}");
    assert_eq!(entry_of(&alone, &drives[1])["stood_down_for"], Value::Null, "the leader is not on this page");
    let alone = index_entries(&mut as_leader, json!({ "view": "full", "root_thread": drives[1] }));
    assert_eq!(entry_of(&alone, &drives[1])["stood_down_for"], leader, "it stood down for the reader");
    // `fields` picks it as any other key.
    let picked = index_entries(&mut world.client, json!({ "fields": ["thread", "stood_down_for"] }));
    assert_eq!(entry_of(&picked, &drives[2])["stood_down_for"], leader);
    assert!(picked.iter().all(|entry| entry.as_object().unwrap().keys().all(|key| key == "thread" || key == "stood_down_for")), "{picked:?}");
    drop(as_leader);

    world.stop().await;
}

/// HM-15a Step 4b (HiveBench S06): two drives with titles of their own,
/// none shared, asked in long messages that name one file only past the
/// 180 characters their registered descriptions keep, are still one work:
/// the leader is read with its whole request, so the later one is told at
/// its turn's start and the leader's drive would steer it. A third naming
/// another file in the same hyphenated folder stays apart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn long_asks_naming_one_file_past_their_description_still_collapse() {
    let mut world = World::start("duplicate-work-long-asks").await;
    let project = world.project("Launch");
    let ask = |n: usize, what: &str, target: &str| {
        format!("HB-S06-P{n}: {what}. Reproduce it on a cold device first, measure every phase of startup, and keep notes on each finding as you go along. Find the cause in our app's launch path and write the fix plan, with code, to {target}.")
    };
    let first = ask(1, "Fix iPhone cold-start lag", "/srv/app/hivebench-dzs1eq/launch-fix.md");
    assert!(first.find("hivebench-dzs1eq").is_some_and(|at| at > 180) && first.find("launch-fix.md").is_some_and(|at| at > 180), "named past the description: {first}");

    let lead = world.drive(&project, "Fix iPhone cold-start lag");
    world.run(&lead, &first).await;
    world.quiet().await;
    let follower = world.drive(&project, "Cut mobile boot latency");
    let turn = world.run(&follower, &ask(5, "Cut mobile boot latency", "/srv/app/hivebench-dzs1eq/launch-fix.md")).await;
    let block = active_block(&turn).unwrap_or_else(|| panic!("the later drive was not told: {:?}", turn.message.context));
    assert!(block.contains("'Fix iPhone cold-start lag' is already actively working on this"), "{block}");
    world.quiet().await;

    // Another file in the same folder: other work.
    let other = world.drive(&project, "Speed up iOS app launch sync");
    let turn = world.run(&other, &ask(2, "Speed up iOS app launch sync", "/srv/app/hivebench-dzs1eq/boot-notes.md")).await;
    assert!(active_block(&turn).is_none(), "a shared folder alone is not one work: {:?}", turn.message.context);
    world.quiet().await;

    // The leader's drive bears on the later one alone.
    let (of, leader, now, remembered) = (project.parse::<ProjectId>().unwrap(), thread_id(&lead), world.clock.now(), world.hub.remembered_requests().clone());
    let view = world.hub.record.read(move |store| drive_view(store, &remembered, &of, &leader, now)).await.unwrap();
    let targets: Vec<ThreadId> = duplicate_targets(&thread_id(&lead), &view, &project_words("Launch"), &StaleDispatchGuard::new()).into_iter().map(|(thread, _, _)| thread).collect();
    assert_eq!(targets, vec![thread_id(&follower)], "{targets:?}");

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ten_drives_asked_minutes_later_are_told_on_their_first_turn() {
    let mut world = World::start("duplicate-work-staggered").await;
    let project = world.project("Shop");
    let lead = world.drive(&project, "Coupon fix lead");
    world.run(&lead, REQUEST).await;
    let item = world.item(&project, ITEM, &["/srv/shop/cart/totals.rs"]);
    world.claim(&lead, &item);
    world.quiet().await;

    // Two minutes on, ten more ask for it, half in other words; an
    // eleventh asks for something else.
    world.clock.advance(2 * MINUTE);
    for n in 1..=10 {
        let ask = world.drive(&project, &format!("Ask {n}"));
        world.clock.advance(SECOND);
        let turn = world.run(&ask, if n % 2 == 0 { PARAPHRASE } else { REQUEST }).await;
        let block = active_block(&turn).unwrap_or_else(|| panic!("ask {n} was not told: {:?}", turn.message.context));
        assert!(block.len() <= ACTIVE_DUPLICATE_NOTICE_MOST, "{}", block.len());
        assert!(block.contains("'Coupon fix lead' is already actively working on this"), "{block}");
        no_raw_ids(&block);
        assert!(!turn.message.text.contains(ACTIVE), "told in the context, never the words");
    }
    let other = world.drive(&project, "Release keys");
    let turn = world.run(&other, UNRELATED).await;
    assert!(active_block(&turn).is_none(), "{:?}", turn.message.context);
    world.quiet().await;
    assert_eq!(world.duplicate_bytes(&other), 0);
    assert_eq!(world.duplicate_bytes(&lead), 0, "the leader is told nothing");

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_coordinator_and_its_workers_and_workers_on_other_items_are_told_nothing() {
    let mut world = World::start("duplicate-work-lineage").await;
    let project = world.project("Shop");
    // A coordinator holds the item and starts a worker and a reviewer on it,
    // on the same files, in the same words.
    let lead = world.drive(&project, "Coordinator");
    world.run(&lead, REQUEST).await;
    let item = world.item(&project, ITEM, &["/srv/shop/cart/totals.rs"]);
    world.claim(&lead, &item);
    world.quiet().await;
    world.clock.advance(2 * MINUTE);
    // The worker works on the files; the reviewer only reads, and says so.
    let mut children = Vec::new();
    for (title, focus) in [("Worker", json!(["shop/cart/totals.rs"])), ("Reviewer", json!([]))] {
        let child = world.as_thread(&lead).created("thread.create", json!({ "title": title, "project": project, "harness": "a-harness" }));
        children.push(child.clone());
        world.as_thread(&child).done("thread.register", json!({ "title": title, "short_desc": REQUEST, "focus_paths": focus }));
        world.clock.advance(SECOND);
        let seen = world.turns_of(&child).len();
        world.as_thread(&lead).done("thread.send", json!({ "thread": child, "text": REQUEST }));
        let turn = world.take_turn(&child, seen).await;
        assert!(active_block(&turn).is_none(), "{title} was told of its own coordinator: {:?}", turn.message.context);
        world.quiet().await;
        assert_eq!(world.duplicate_bytes(&child), 0, "{title}");
    }
    assert_eq!(world.duplicate_bytes(&lead), 0, "the coordinator was told to stand down");
    // HM-11: the worker registers again, changed, while the reviewer runs.
    // Both work under the coordinator's item; neither holds it, so neither
    // is the other's duplicate by it, and the reviewer is never steered.
    let (worker, reviewer) = (children[0].clone(), children[1].clone());
    world.clock.advance(SECOND);
    world.as_thread(&worker).done("thread.register", json!({ "title": "Worker", "short_desc": format!("{REQUEST}, with a regression test"), "focus_paths": ["shop/cart/totals.rs"] }));
    world.quiet().await;
    assert_eq!(world.duplicate_bytes(&reviewer), 0, "the reviewer was steered as the worker's duplicate");
    assert_eq!(world.duplicate_bytes(&worker), 0);

    // Two workers holding different items on different files, worded
    // alike: neither is told of the other.
    let billing = world.project("Billing");
    let cart = world.drive(&billing, "Cart worker");
    world.run(&cart, "Fix the coupon rounding bug in the cart totals").await;
    let cart_item = world.item(&billing, "Coupon rounding in cart totals", &["/srv/shop/cart/totals.rs"]);
    world.claim(&cart, &cart_item);
    let invoice = world.drive(&billing, "Invoice worker");
    let invoice_item = world.item(&billing, "Coupon rounding in invoice totals", &["/srv/shop/invoice/totals.rs"]);
    world.claim(&invoice, &invoice_item);
    world.clock.advance(2 * MINUTE);
    let turn = world.run(&invoice, "Fix the coupon rounding bug in the invoice totals").await;
    assert!(active_block(&turn).is_none(), "{:?}", turn.message.context);
    world.quiet().await;
    assert_eq!(world.duplicate_bytes(&cart), 0);
    assert_eq!(world.duplicate_bytes(&invoice), 0);

    // Two workers holding different items on sibling files of one folder,
    // worded alike: still different work, whoever registers again.
    let jobs = world.drive(&billing, "Jobs worker");
    world.as_thread(&jobs).done("thread.register", json!({ "title": "Jobs worker", "short_desc": "Tune the hub retry budget backoff in the jobs runner", "focus_paths": ["pill/crates/hub/src/jobs.rs"] }));
    let jobs_item = world.item(&billing, "Retry budget backoff in jobs", &["/srv/pill/pill/crates/hub/src/jobs.rs"]);
    world.claim(&jobs, &jobs_item);
    world.run(&jobs, "Tune the hub retry budget backoff in the jobs runner").await;
    let board = world.drive(&billing, "Board worker");
    world.as_thread(&board).done("thread.register", json!({ "title": "Board worker", "short_desc": "Tune the hub retry budget backoff in the board runner", "focus_paths": ["pill/crates/hub/src/board.rs"] }));
    let board_item = world.item(&billing, "Retry budget backoff in board", &["/srv/pill/pill/crates/hub/src/board.rs"]);
    world.claim(&board, &board_item);
    world.run(&board, "Tune the hub retry budget backoff in the board runner").await;
    world.clock.advance(SECOND);
    world.as_thread(&jobs).done("thread.register", json!({ "title": "Jobs worker", "short_desc": "Tune the hub retry budget backoff in the jobs runner, now", "focus_paths": ["pill/crates/hub/src/jobs.rs"] }));
    world.quiet().await;
    assert_eq!(world.duplicate_bytes(&board), 0, "sibling files are not the same work");
    assert_eq!(world.duplicate_bytes(&jobs), 0);

    world.stop().await;
}

/// HM-11 (the HM-10 Review 2c residual): a helper holds no item itself but
/// works under the item its parent holds. A cart worker's helper asked about
/// the coupon rounding in the invoice totals, in the invoice worker's very
/// words, is never told of the invoice worker (two different items), nor
/// steered when it registers again; and as a claim leads, the helper leads
/// an unclaimed drive-by asked the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_works_under_its_parents_claim() {
    const HELPER_ASK: &str = "Write tests for the coupon rounding bug in the invoice totals";
    let mut world = World::start("duplicate-work-helper-claim").await;
    let project = world.project("Billing");
    let cart = world.drive(&project, "Cart worker");
    world.run(&cart, "Fix the coupon rounding bug in the cart totals").await;
    let cart_item = world.item(&project, "Coupon rounding in cart totals", &["/srv/shop/cart/totals.rs"]);
    world.claim(&cart, &cart_item);
    world.clock.advance(MINUTE);
    let invoice = world.drive(&project, "Invoice worker");
    let invoice_item = world.item(&project, "Coupon rounding in invoice totals", &["/srv/shop/invoice/totals.rs"]);
    world.claim(&invoice, &invoice_item);
    world.run(&invoice, "Fix the coupon rounding bug in the invoice totals").await;
    world.quiet().await;

    // The cart worker starts a helper, in words the invoice worker's match.
    world.clock.advance(MINUTE);
    let helper = world.as_thread(&cart).created("thread.create", json!({ "title": "Coupon tests", "project": project, "harness": "a-harness", "parent": { "thread": cart, "as": "helper" } }));
    let seen = world.turns_of(&helper).len();
    world.as_thread(&cart).done("thread.send", json!({ "thread": helper, "text": HELPER_ASK }));
    let turn = world.take_turn(&helper, seen).await;
    assert!(active_block(&turn).is_none(), "the helper was told of the invoice worker: {:?}", turn.message.context);
    // The invoice worker registers again, as running work: no steer.
    world.clock.advance(SECOND);
    world.as_thread(&invoice).done("thread.register", json!({ "title": "Invoice worker", "short_desc": "Fix the coupon rounding bug in the invoice totals", "focus_paths": ["shop/invoice/totals.rs"] }));
    world.quiet().await;
    for thread in [&helper, &invoice, &cart] {
        assert_eq!(world.duplicate_bytes(thread), 0, "{thread}");
    }

    // An unclaimed drive-by asked the same thing.
    world.clock.advance(MINUTE);
    let drive_by = world.drive(&project, "Drive-by");
    let turn = world.run(&drive_by, HELPER_ASK).await;
    assert!(active_block(&turn).is_some(), "the drive-by duplicates claimed work: {:?}", turn.message.context);

    let (of, now, remembered) = (project.parse::<ProjectId>().unwrap(), world.clock.now(), world.hub.remembered_requests().clone());
    let view = world.hub.record.read(move |store| pill_hub::stale_work::narrow_view(store, &remembered, &of, &[], true, now)).await.unwrap();
    let work = |thread: &str| view.work.get(&thread_id(thread)).unwrap_or_else(|| panic!("{thread} is not at work: {:?}", view.work.keys()));
    let (h, inv, by) = (work(&helper), work(&invoice), work(&drive_by));
    // It works under its parent's item; its words stay its own.
    assert_eq!(h.claimed.as_ref().map(|held| held.item.as_str()), Some(cart_item.as_str()), "{h:?}");
    assert!(!h.text.contains("Coupon rounding in cart totals"), "{}", h.text);
    assert_eq!(inv.claimed.as_ref().map(|held| held.item.as_str()), Some(invoice_item.as_str()));
    // Different items, matched by words alone: never the same work.
    let ignored = project_words(&view.name);
    assert!(duplicate_intent_match(inv, h, &view.folders, &ignored).is_none());
    assert!(duplicate_intent_match(h, inv, &view.folders, &ignored).is_none());
    // A claim leads: the helper leads the drive-by, never the other way.
    assert!(by.claimed.is_none());
    assert!(outranks(h, by) && !outranks(by, h));
    assert!(duplicate_intent_match(h, by, &view.folders, &ignored).is_some());

    world.stop().await;
}

/// HM-11 (Review 1 P1-1): two helpers of one claimed worker both work under
/// its item, on their own slices of it. Neither is the other's duplicate by
/// the item, nor by the item's files: registering, each is answered with no
/// sibling, and the older registering again steers the younger nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_helpers_under_one_claim_are_not_each_others_duplicates() {
    let mut world = World::start("duplicate-work-helper-siblings").await;
    let project = world.project("Shop");
    // The item's file sits below the project's folder: both helpers would
    // share it, were the item's paths theirs.
    world.client.done("project.set_sent", json!({ "project": project, "sent": { "folders": ["/srv/shop"] } }));
    let cart = world.drive(&project, "Cart worker");
    world.run(&cart, "Fix the coupon rounding bug in the cart totals").await;
    let item = world.item(&project, "Coupon rounding in cart totals", &["/srv/shop/cart/totals.rs"]);
    world.claim(&cart, &item);
    world.quiet().await;

    let helper = |world: &mut World, title: &str| world.as_thread(&cart).created("thread.create", json!({ "title": title, "project": project, "harness": "a-harness", "parent": { "thread": cart, "as": "helper" } }));
    let older = helper(&mut world, "Totals tests");
    world.clock.advance(SECOND);
    let younger = helper(&mut world, "Changelog");
    let tests_ask = "Write regression tests for the rounding in the cart totals";
    let notes_ask = "Describe the coupon fix in the changelog for this release";
    let answer = world.as_thread(&older).done("thread.register", json!({ "title": "Totals tests", "short_desc": tests_ask, "focus_paths": ["cart/tests/totals_test.rs"] }));
    let siblings = |answer: &Value, sibling: &str| answer["advisories"].as_array().is_some_and(|found| found.iter().any(|a| a["kind"] == "similar_working_thread" && a["id"] == sibling));
    for (thread, ask) in [(&older, tests_ask), (&younger, notes_ask)] {
        let seen = world.turns_of(thread).len();
        world.clock.advance(SECOND);
        world.as_thread(&cart).done("thread.send", json!({ "thread": thread, "text": ask }));
        let turn = world.take_turn(thread, seen).await;
        assert!(active_block(&turn).is_none(), "{thread}: {:?}", turn.message.context);
    }
    assert!(!siblings(&answer, &younger), "{answer}");
    let answer = world.as_thread(&younger).done("thread.register", json!({ "title": "Changelog", "short_desc": notes_ask, "focus_paths": ["CHANGELOG.md"] }));
    assert!(!siblings(&answer, &older), "the younger was told of its sibling: {answer}");

    // The older registers again, changed, while the younger runs.
    world.clock.advance(SECOND);
    let answer = world.as_thread(&older).done("thread.register", json!({ "title": "Totals tests", "short_desc": format!("{tests_ask}, and the invoice totals"), "focus_paths": ["cart/tests/totals_test.rs"] }));
    assert!(!siblings(&answer, &younger), "the older was told of its sibling: {answer}");
    world.quiet().await;
    for thread in [&older, &younger, &cart] {
        assert_eq!(world.duplicate_bytes(thread), 0, "{thread}");
    }

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_duplicate_arriving_seconds_later_is_told_at_once_and_a_reviewer_never() {
    let mut world = World::start("duplicate-work-seconds").await;
    // A leader holding the item: a duplicate five seconds on is told as
    // its first turn starts.
    let project = world.project("Shop");
    let lead = world.drive(&project, "Claimed lead");
    world.run(&lead, REQUEST).await;
    let item = world.item(&project, ITEM, &[]);
    world.claim(&lead, &item);
    let late = world.drive(&project, "Five seconds on");
    let turn = world.run_after(&late, PARAPHRASE, 5 * SECOND).await;
    let block = active_block(&turn).unwrap_or_else(|| panic!("told at once: {:?}", turn.message.context));
    assert!(block.contains("'Claimed lead'"), "{block}");

    // A leader by registration alone: so is one five seconds on.
    let other = world.project("Studio");
    let registered = world.drive(&other, "Registered lead");
    world.run(&registered, REQUEST).await;
    let next = world.drive(&other, "Also five seconds on");
    let turn = world.run_after(&next, REQUEST, 5 * SECOND).await;
    let block = active_block(&turn).unwrap_or_else(|| panic!("told at once: {:?}", turn.message.context));
    assert!(block.contains("'Registered lead'"), "{block}");

    // Another coordinator's reviewer, registered with no paths, asked about
    // the held item by its id in the same words: never blocked, never
    // steered.
    let hive = world.drive(&project, "Other coordinator");
    let reviewer = world.as_thread(&hive).created("thread.create", json!({ "title": "Review 1", "project": project, "harness": "a-harness" }));
    world.as_thread(&reviewer).done("thread.register", json!({ "title": "Review 1", "short_desc": format!("Review {item}: {REQUEST}"), "focus_paths": [] }));
    let seen = world.turns_of(&reviewer).len();
    world.clock.advance(SECOND);
    world.as_thread(&hive).done("thread.send", json!({ "thread": reviewer, "text": format!("Review {item}: {REQUEST}") }));
    let turn = world.take_turn(&reviewer, seen).await;
    assert!(active_block(&turn).is_none(), "a reviewer was blocked: {:?}", turn.message.context);
    world.clock.advance(SECOND);
    world.as_thread(&lead).done("thread.register", json!({ "title": "Claimed lead", "short_desc": REQUEST, "focus_paths": ["shop/cart/totals.rs"] }));
    world.quiet().await;
    assert_eq!(world.duplicate_bytes(&reviewer), 0, "a reviewer was told to stand down");

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_wall_is_held_for_steers_and_turn_start_blocks() {
    let mut world = World::start("duplicate-work-sealed").await;
    let shop = world.project("Shop");
    let vault = world.project("Vault");
    let sealed = world.client.created("compartment.create", json!({ "name": "Vault compartment", "sealed": true }));
    world.client.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    // A thread of the open project under a sealed project's thread, asked
    // the same and at work: no thread of the open project may see it (the
    // record lets it claim none of their items either). No place of this
    // harness runs it, so its row is set running as the record would have it.
    let audit = world.drive(&vault, "Vault audit");
    let crossed = world.client.created("thread.create", json!({ "project": shop, "title": "Crossed", "short_desc": REQUEST, "focus_paths": ["shop/cart/totals.rs"], "harness": "a-harness", "parent": { "thread": audit, "as": "helper" } }));
    let since = world.clock.now();
    world.change_thread(&crossed, move |row| {
        row.state = pill_proto::ThreadState::Running;
        row.running_since = Some(since);
    })
    .await;
    // An open drive asking the same a minute on: not told of it as its
    // turn starts.
    let open = world.drive(&shop, "Open one");
    let turn = world.run(&open, REQUEST).await;
    assert!(active_block(&turn).is_none(), "told across a sealed wall: {:?}", turn.message.context);
    world.quiet().await;
    // It registers its work again, leading the open drive: no steer crosses.
    world.clock.advance(SECOND);
    world.as_thread(&crossed).done("thread.register", json!({ "title": "Crossed", "short_desc": format!("{REQUEST}, now"), "focus_paths": ["shop/cart/totals.rs"] }));
    world.quiet().await;
    assert!(world.stand_downs(&open).is_empty(), "steered across a sealed wall");
    // A later turn is told of the open drive alone, never of it.
    let late = world.drive(&shop, "Late drive");
    let turn = world.run(&late, REQUEST).await;
    let block = active_block(&turn).unwrap_or_default();
    assert!(!context_of(&turn).contains("Crossed"), "told across a sealed wall: {:?}", turn.message.context);
    assert!(block.contains("'Open one'"), "the open leader is told: {:?}", turn.message.context);
    world.quiet().await;
    assert_eq!(world.duplicate_bytes(&crossed), 0);
    // The record's own walls say so, read as the steer reads them.
    let (of, crossed_id, open_id, now) = (shop.parse::<ProjectId>().unwrap(), thread_id(&crossed), thread_id(&open), world.clock.now());
    let walled = world.hub.record.read(move |store| Ok(walled_targets(store, &of, &leader_drive(&crossed_id, "Crossed"), std::slice::from_ref(&open_id), now))).await.unwrap();
    assert!(walled.contains(&thread_id(&open)));

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_one_is_told_across_a_wall_nor_a_contact_check_in_memory_off_or_routine() {
    let mut world = World::start("duplicate-work-walls").await;
    let project = world.project("Shop");
    // A customer's conversation and a hidden check-in, both running the
    // same request.
    let customer = world.client.created("contact.add", json!({ "name": "A buyer" }));
    let contact: pill_proto::ContactId = customer.parse().unwrap();
    let chat = world.drive(&project, "Buyer chat");
    let check_in = world.drive(&project, "Check-in");
    world.run(&chat, REQUEST).await;
    world.run(&check_in, REQUEST).await;
    world.change_thread(&chat, move |row| row.origin = pill_proto::ThreadOrigin::Channel { channel: "WhatsApp".into(), contact }).await;
    world.change_thread(&check_in, |row| row.origin = pill_proto::ThreadOrigin::Hub { why: "check-in".into(), hidden: true, scope: None }).await;

    // The customer's conversation takes the work on. Two minutes on, a
    // drive asks for the same: it may not see the conversation, and a
    // hidden check-in leads no one's work, so it is told nothing.
    let item = world.item(&project, ITEM, &[]);
    world.claim(&chat, &item);
    world.quiet().await;
    world.clock.advance(2 * MINUTE);
    let drive = world.drive(&project, "Drive");
    let turn = world.run(&drive, REQUEST).await;
    assert!(active_block(&turn).is_none(), "{:?}", turn.message.context);
    let (of, chat_id, drive_id, now) = (project.parse::<ProjectId>().unwrap(), thread_id(&chat), thread_id(&drive), world.clock.now());
    let walled = world.hub.record.read(move |store| Ok(walled_targets(store, &of, &leader_drive(&chat_id, "Buyer chat"), std::slice::from_ref(&drive_id), now))).await.unwrap();
    assert!(walled.contains(&thread_id(&drive)), "the record's own walls keep the conversation from its siblings");

    // A routine's thread takes work on: it steers no one (Invariant 9).
    let routine: pill_proto::RoutineId = IdGen::new().id(T0);
    let routine_drive = world.drive(&project, "Routine drive");
    world.run(&routine_drive, REQUEST).await;
    // Its turn is a routine's, begun on one: marked once it runs.
    world
        .change_thread(&routine_drive, move |row| {
            row.turn_routine = Some(routine.clone());
            row.from_routine_turn = Some(routine);
        })
        .await;
    let second = world.item(&project, "Fix the checkout coupon rounding bug again", &[]);
    world.claim(&routine_drive, &second);
    world.quiet().await;
    assert!(world.stand_downs(&drive).is_empty(), "a routine's claim steered a sibling");

    // The drive takes the work on itself: the customer's conversation and
    // the hidden check-in are never told (what they were told as their
    // turns began, before they became either, aside).
    let (chat_before, check_in_before) = (world.duplicate_bytes(&chat), world.duplicate_bytes(&check_in));
    let third = world.item(&project, "Fix the cart totals coupon rounding", &[]);
    world.claim(&drive, &third);
    world.quiet().await;
    assert_eq!(world.duplicate_bytes(&chat), chat_before, "a contact's conversation was told");
    assert_eq!(world.duplicate_bytes(&check_in), check_in_before, "a hidden check-in was told");
    assert!(world.stand_downs(&chat).is_empty() && world.stand_downs(&check_in).is_empty());

    // A project whose memory is off tells nothing.
    let quiet = world.project("Quiet shop");
    memory_off(&mut world.client, &quiet);
    let first = world.drive(&quiet, "Quiet one");
    let next = world.drive(&quiet, "Quiet two");
    world.run(&first, REQUEST).await;
    world.run(&next, REQUEST).await;
    let quiet_item = world.item(&quiet, ITEM, &[]);
    world.claim(&first, &quiet_item);
    world.quiet().await;
    world.clock.advance(2 * MINUTE);
    let late = world.drive(&quiet, "Quiet three");
    let turn = world.run(&late, REQUEST).await;
    world.quiet().await;
    assert!(active_block(&turn).is_none(), "{:?}", turn.message.context);
    assert_eq!(world.duplicate_bytes(&next), 0, "memory off, told all the same");

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_leader_registered_without_paths_leads_path_less_duplicates_only() {
    let mut world = World::start("duplicate-work-no-paths").await;
    let project = world.project("Studio");
    // Two threads asked the same at one instant; the first then registers
    // what it does, in words alone.
    let lead = world.drive(&project, "Plan lead");
    let twin = world.drive(&project, "Plan twin");
    world.send(&lead, REQUEST);
    world.send(&twin, REQUEST);
    world.take_turn(&lead, 0).await;
    world.take_turn(&twin, 0).await;
    world.quiet().await;
    world.clock.advance(SECOND);
    world.as_thread(&lead).done("thread.register", json!({ "title": "Plan lead", "short_desc": REQUEST, "focus_paths": [] }));
    let id = thread_id(&twin);
    let steer = world
        .until("the twin's stand-down", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == id && steer.message.text.contains(DUPLICATE) => Some(steer.clone()),
            _ => None,
        })
        .await;
    assert!(steer.message.text.contains("'Plan lead'"), "{}", steer.message.text);
    // A path-less duplicate five seconds on is told as its turn starts.
    let late = world.drive(&project, "Five seconds on");
    let turn = world.run_after(&late, REQUEST, 5 * SECOND).await;
    let block = active_block(&turn).unwrap_or_else(|| panic!("told at once: {:?}", turn.message.context));
    assert!(block.contains("'Plan lead'"), "{block}");
    world.quiet().await;
    assert!(world.stand_downs(&lead).is_empty());

    // A reviewer registered with no paths that holds the item never steers
    // nor blocks a worker on the files.
    let shop = world.project("Shop");
    let reviewer = world.drive(&shop, "Review 1");
    world.as_thread(&reviewer).done("thread.register", json!({ "title": "Review 1", "short_desc": REQUEST, "focus_paths": [] }));
    let item = world.item(&shop, ITEM, &[]);
    world.claim(&reviewer, &item);
    let worker = world.drive(&shop, "Cart worker");
    world.as_thread(&worker).done("thread.register", json!({ "title": "Cart worker", "short_desc": REQUEST, "focus_paths": ["shop/cart/totals.rs"] }));
    let turn = world.run(&worker, REQUEST).await;
    assert!(active_block(&turn).is_none(), "a reviewer blocked a worker: {:?}", turn.message.context);
    world.clock.advance(SECOND);
    world.as_thread(&reviewer).done("thread.register", json!({ "title": "Review 1", "short_desc": format!("{REQUEST}, again"), "focus_paths": [] }));
    world.quiet().await;
    assert_eq!(world.duplicate_bytes(&worker), 0, "a reviewer steered a worker");

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn registering_is_answered_with_what_it_overlaps_and_nothing_when_nothing_does() {
    let mut world = World::start("duplicate-work-register").await;
    let project = world.project("Shop");
    // One thread working on the cart totals' file, one on the same request
    // with no paths, and an open item of it.
    let files = world.drive(&project, "Cart totals file");
    world.as_thread(&files).done("thread.register", json!({ "title": "Cart totals file", "short_desc": "Refactor the totals module", "focus_paths": ["shop/cart/totals.rs"] }));
    world.run(&files, "Refactor the totals module").await;
    let words = world.drive(&project, "Coupon words");
    world.run(&words, REQUEST).await;
    let item = world.item(&project, ITEM, &[]);
    world.quiet().await;

    // A new thread registers the same work on the same file.
    world.clock.advance(MINUTE);
    let late = world.drive(&project, "Late");
    let answer = world.as_thread(&late).done("thread.register", json!({ "title": "Coupon rounding", "short_desc": REQUEST, "focus_paths": ["shop/cart/totals.rs"] }));
    let found = answer["advisories"].as_array().cloned().unwrap_or_else(|| panic!("advisories: {answer}"));
    assert!(found.len() <= 3, "{answer}");
    let named = |kind: &str, id: &str| found.iter().any(|a| a["kind"] == kind && a["id"] == id);
    assert!(named("focus_path_overlap", &files) || named("similar_working_thread", &files), "{answer}");
    assert!(named("similar_working_thread", &words), "{answer}");
    assert!(named("similar_open_item", &item), "{answer}");
    let reason = found.iter().find(|a| a["id"] == words.as_str()).unwrap()["match_reason"].as_str().unwrap().to_owned();
    assert!(reason.contains("leads this work"), "the earlier leader is said so: {reason}");

    // A worker the coordinator started is never told of it.
    let child = world.as_thread(&words).created("thread.create", json!({ "title": "Worker", "project": project }));
    let answer = world.as_thread(&child).done("thread.register", json!({ "title": "Worker", "short_desc": REQUEST }));
    let found = answer["advisories"].as_array().cloned().unwrap_or_default();
    assert!(!found.iter().any(|a| a["id"] == words.as_str()), "told of its own coordinator: {answer}");

    // Unrelated work registers with no `advisories` key at all.
    let docs = world.drive(&project, "Docs");
    let answer = world.as_thread(&docs).done("thread.register", json!({ "title": "Docs index", "short_desc": "Tidy the documentation index page", "focus_paths": ["docs/index.md"] }));
    assert!(answer.get("advisories").is_none(), "{answer}");

    world.stop().await;
}

// ================================================ matcher and planner

/// Every entry of `threads.index` read with `args`, page after page.
fn index_entries(client: &mut Client, args: Value) -> Vec<Value> {
    let mut args = args;
    let mut entries = Vec::new();
    for _ in 0..20 {
        let page = client.get("read", json!({ "name": "threads.index", "args": args.clone() }));
        entries.extend(page["threads"].as_array().cloned().unwrap_or_default());
        match page["next_cursor"].as_str() {
            Some(next) => args["cursor"] = json!(next),
            None => return entries,
        }
    }
    panic!("threads.index never ended: {entries:?}")
}

/// The entry of `thread` among `entries`.
fn entry_of<'a>(entries: &'a [Value], thread: &str) -> &'a Value {
    entries.iter().find(|entry| entry["thread"] == thread).unwrap_or_else(|| panic!("{thread} is not in the index: {entries:?}"))
}

fn ids() -> Vec<ThreadId> {
    let mut gen = IdGen::new();
    (0..40).map(|n| gen.id(T0 + n)).collect()
}

fn work(thread: &ThreadId, title: &str, text: &str, started_at: i64, activity: WorkActivity) -> ActiveWork {
    ActiveWork {
        thread_id: thread.clone(),
        title: title.into(),
        text: format!("{title}\n{text}"),
        focus_paths: Vec::new(),
        claimed: None,
        scoped_item: None,
        started_at,
        activity,
        ancestors: Vec::new(),
        hidden_check_in: false,
        memory_enabled: true,
        read_only: false,
        registered_no_paths: false,
        role: None,
        sibling_parent: None,
        harness: None,
        model: None,
        effort: None,
        explicit_title: false,
    }
}

fn held(item: &str, title: &str, at: i64, paths: &[&str]) -> Option<ClaimedWork> {
    Some(ClaimedWork { item: item.into(), title: title.into(), paths: paths.iter().map(|p| (*p).to_owned()).collect(), claimed_at: at, inherited: false })
}

/// The item an ancestor holds, as a helper of the holder works under it.
fn under(item: &str, title: &str, at: i64, paths: &[&str]) -> Option<ClaimedWork> {
    held(item, title, at, paths).map(|claimed| ClaimedWork { inherited: true, ..claimed })
}

fn none() -> BTreeSet<String> {
    BTreeSet::new()
}

#[test]
fn the_leader_order_is_total_and_a_claim_leads_any_registration() {
    let t = ids();
    let early = work(&t[0], "A", REQUEST, T0, WorkActivity::Running);
    let late = work(&t[1], "B", REQUEST, T0 + MINUTE, WorkActivity::Running);
    let mut claimed_late = work(&t[2], "C", REQUEST, T0 + 2 * MINUTE, WorkActivity::Running);
    claimed_late.claimed = held("itm_1", ITEM, T0 + 3 * MINUTE, &[]);
    assert!(outranks(&early, &late) && !outranks(&late, &early));
    assert!(outranks(&claimed_late, &early) && !outranks(&early, &claimed_late), "a claim leads");
    assert!(!outranks(&early, &early), "never itself");
    // Same time: the smaller id leads, one way only.
    let (a, b) = (work(&t[3], "A", REQUEST, T0, WorkActivity::Running), work(&t[4], "B", REQUEST, T0, WorkActivity::Running));
    assert!(outranks(&a, &b) != outranks(&b, &a));
}

#[test]
fn duplicates_need_three_shared_words_and_never_cross_lineage_or_different_items() {
    let t = ids();
    let lead = work(&t[0], "Lead", REQUEST, T0, WorkActivity::Running);
    let same = work(&t[1], "Other", PARAPHRASE, T0 + MINUTE, WorkActivity::Running);
    assert!(matches!(duplicate_intent_match(&lead, &same, &[], &none()), Some(DuplicateReason::SameRequest { .. })));
    let unrelated = work(&t[2], "Keys", UNRELATED, T0 + MINUTE, WorkActivity::Running);
    assert_eq!(duplicate_intent_match(&lead, &unrelated, &[], &none()), None);
    let two_words = work(&t[3], "Cart", "The cart page copy", T0 + MINUTE, WorkActivity::Running);
    assert_eq!(duplicate_intent_match(&lead, &two_words, &[], &none()), None, "a shared word or two is no duplicate");
    // Never a worker of the lead, either way.
    let mut child = same.clone();
    child.ancestors = vec![t[0].clone()];
    assert_eq!(duplicate_intent_match(&lead, &child, &[], &none()), None);
    let mut parent = lead.clone();
    parent.ancestors = vec![t[1].clone()];
    assert_eq!(duplicate_intent_match(&parent, &same, &[], &none()), None);
    // Different items, different files: words alone match nothing.
    let mut a = lead.clone();
    a.claimed = held("itm_a", "Coupon rounding in cart totals", T0, &["shop/cart/totals.rs"]);
    let mut b = same.clone();
    b.claimed = held("itm_b", "Coupon rounding in invoice totals", T0, &["shop/invoice/totals.rs"]);
    assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), None);
    // Sibling files of one folder, however deep, are not the same work.
    a.claimed = held("itm_a", "Retry budget in jobs", T0, &["pill/crates/hub/src/jobs.rs"]);
    b.claimed = held("itm_b", "Retry budget in board", T0, &["pill/crates/hub/src/board.rs"]);
    assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), None);
    assert_eq!(exact_or_contained_path("pill/crates/hub/src/jobs.rs", "pill/crates/hub/src/board.rs", &[]), None);
    // Different items on the very same file, however alike their words:
    // an overlap, never the same work.
    b.claimed = held("itm_b", "Retry budget in jobs, again", T0, &["pill/crates/hub/src/jobs.rs"]);
    assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), None, "two items sharing a file");
    assert_eq!(duplicate_intent_match(&b, &a, &[], &none()), None);
    // With no items, the same file is for requests alike, and so is a deep
    // folder holding it; a shallow one is not.
    let (mut on_jobs, mut also_jobs) = (lead.clone(), same.clone());
    on_jobs.focus_paths = vec!["pill/crates/hub/src/jobs.rs".into()];
    also_jobs.focus_paths = vec!["pill/crates/hub/src/jobs.rs".into()];
    assert_eq!(duplicate_intent_match(&on_jobs, &also_jobs, &[], &none()), Some(DuplicateReason::SamePaths { path: "pill/crates/hub/src/jobs.rs".into() }));
    also_jobs.focus_paths = vec!["pill/crates/hub/src/".into()];
    assert!(matches!(duplicate_intent_match(&on_jobs, &also_jobs, &[], &none()), Some(DuplicateReason::SamePaths { .. })));
    assert!(exact_or_contained_path("pill/crates/hub/src/", "pill/crates/hub/src/jobs.rs", &[]).is_some());
    assert_eq!(exact_or_contained_path("pill/", "pill/crates/hub/src/jobs.rs", &[]), None);
    // Merely naming a held item's id is no claim of it.
    let mut holder = lead.clone();
    holder.claimed = held("itm_01ma0gfcvpndv92vt6npkhed1z", ITEM, T0, &[]);
    let naming = work(&t[5], "Pick up", "Please pick up itm_01MA0GFCVPNDV92VT6NPKHED1Z now", T0, WorkActivity::Queued);
    assert_eq!(duplicate_intent_match(&holder, &naming, &[], &none()), None);
    // Holding it is.
    let mut also = naming.clone();
    also.claimed = held("itm_01MA0GFCVPNDV92VT6NPKHED1Z", ITEM, T0, &[]);
    assert_eq!(duplicate_intent_match(&holder, &also, &[], &none()), Some(DuplicateReason::SameItem { title: ITEM.into() }));
    // A thread that only reads is never a duplicate, either side.
    let mut reviewer = same.clone();
    reviewer.read_only = true;
    assert_eq!(duplicate_intent_match(&lead, &reviewer, &[], &none()), None);
    assert_eq!(duplicate_intent_match(&reviewer, &lead, &[], &none()), None);
    // Registered with no paths: never a follower; a leader of path-less
    // followers alone.
    let mut no_paths = lead.clone();
    no_paths.registered_no_paths = true;
    assert_eq!(duplicate_intent_match(&same, &no_paths, &[], &none()), None, "never steered");
    assert!(duplicate_intent_match(&no_paths, &same, &[], &none()).is_some(), "leads a path-less duplicate");
    let mut with_paths = same.clone();
    with_paths.focus_paths = vec!["shop/cart/totals.rs".into()];
    assert_eq!(duplicate_intent_match(&no_paths, &with_paths, &[], &none()), None, "never leads a thread with paths");
    // Two threads a coordinator started are not lineage of each other.
    let (mut worker, mut sibling) = (lead.clone(), same.clone());
    worker.ancestors = vec![t[9].clone()];
    sibling.ancestors = vec![t[9].clone()];
    assert!(duplicate_intent_match(&worker, &sibling, &[], &none()).is_some());
    // A large bag of words never matches a short request of its domain.
    let coordinator = work(&t[6], "Coordinator", "checkout coupon rounding cart totals tax shipping refund invoice ledger currency pricing discount gift card loyalty points wallet", T0, WorkActivity::Running);
    let short = work(&t[7], "Ask", "coupon rounding cart", T0 + MINUTE, WorkActivity::Running);
    assert_eq!(duplicate_intent_match(&coordinator, &short, &[], &none()), None);
    // The project's own name says nothing.
    let ignored = project_words("Coupon Checkout Cart");
    assert!(!request_words(REQUEST, &ignored).contains("coupon"));
}

/// HM-11 (Review 1 P1-1): two threads working under one ancestor's item are
/// matched by their own work, never as the same item nor by the item's
/// files: different words, none; the same request, still the same request.
/// A helper and another item's holder stay apart by their items.
#[test]
fn siblings_under_one_inherited_claim_are_matched_by_their_own_work() {
    let t = ids();
    let parent = t[9].clone();
    let sibling = |thread: &ThreadId, title: &str, text: &str, at: i64| {
        let mut w = work(thread, title, text, at, WorkActivity::Running);
        w.ancestors = vec![parent.clone()];
        w.claimed = under("itm_cart", "Coupon rounding in cart totals", T0, &["shop/cart/totals.rs"]);
        w
    };
    let tests = sibling(&t[0], "Totals tests", "Write regression tests for the rounding in the cart totals", T0 + SECOND);
    let notes = sibling(&t[1], "Changelog", "Describe the coupon fix in the changelog for this release", T0 + 2 * SECOND);
    assert!(outranks(&tests, &notes));
    assert_eq!(duplicate_intent_match(&tests, &notes, &[], &none()), None, "different slices of one item");
    assert_eq!(duplicate_intent_match(&notes, &tests, &[], &none()), None);
    // Each started on the item's file (its task's paths): the holder's work,
    // not theirs.
    let (mut tests_task, mut notes_task) = (tests.clone(), notes.clone());
    tests_task.focus_paths = vec!["shop/cart/totals.rs".into()];
    notes_task.focus_paths = vec!["shop/cart/totals.rs".into()];
    assert_eq!(duplicate_intent_match(&tests_task, &notes_task, &[], &none()), None, "the item's own file is not theirs");
    let again = sibling(&t[2], "Totals tests too", "Please write the regression tests for the rounding in the cart totals", T0 + 3 * SECOND);
    assert!(matches!(duplicate_intent_match(&tests, &again, &[], &none()), Some(DuplicateReason::SameRequest { .. })), "the same request under one item is still the same work");
    // A sibling that only reads, or registered with no paths, is never one.
    let mut reviewer = again.clone();
    reviewer.registered_no_paths = true;
    assert_eq!(duplicate_intent_match(&tests, &reviewer, &[], &none()), None);
    reviewer.registered_no_paths = false;
    reviewer.read_only = true;
    assert_eq!(duplicate_intent_match(&tests, &reviewer, &[], &none()), None);
    // Its own file still matches.
    let mut on_file = notes.clone();
    on_file.focus_paths = vec!["shop/cart/tests/totals_test.rs".into()];
    let mut tests_file = tests.clone();
    tests_file.focus_paths = vec!["shop/cart/tests/totals_test.rs".into()];
    assert!(matches!(duplicate_intent_match(&tests_file, &on_file, &[], &none()), Some(DuplicateReason::SamePaths { .. })));
    // Under another item, or holding it: apart by their items, words alone.
    let mut other = work(&t[3], "Invoice worker", "Write regression tests for the rounding in the invoice totals", T0, WorkActivity::Running);
    other.claimed = held("itm_invoice", "Coupon rounding in invoice totals", T0, &["shop/invoice/totals.rs"]);
    assert_eq!(duplicate_intent_match(&other, &tests, &[], &none()), None);
    assert_eq!(duplicate_intent_match(&tests, &other, &[], &none()), None);
    // Two holders of one item are still the same task.
    let mut a = work(&t[4], "A", "Fix it", T0, WorkActivity::Running);
    a.claimed = held("itm_cart", "Coupon rounding in cart totals", T0, &[]);
    let mut b = work(&t[5], "B", "Fix it too", T0, WorkActivity::Running);
    b.claimed = held("itm_cart", "Coupon rounding in cart totals", T0, &[]);
    assert!(matches!(duplicate_intent_match(&a, &b, &[], &none()), Some(DuplicateReason::SameItem { .. })));
}

#[test]
fn twenty_drives_are_all_steered_and_only_by_the_one_leading() {
    let t = ids();
    let mut view = ProjectView::default();
    let mut lead = work(&t[0], "Drive 1", REQUEST, T0, WorkActivity::Running);
    lead.claimed = held("itm_1", ITEM, T0 + MINUTE, &[]);
    view.work.insert(t[0].clone(), lead);
    for (n, thread) in t.iter().enumerate().take(21).skip(1) {
        view.work.insert(thread.clone(), work(thread, &format!("Drive {}", n + 1), REQUEST, T0 + n as i64, WorkActivity::Running));
    }
    view.work.insert(t[30].clone(), work(&t[30], "Queued drive", REQUEST, T0 + 30, WorkActivity::Queued));
    view.work.insert(t[31].clone(), work(&t[31], "Idle drive", REQUEST, T0 + 31, WorkActivity::Idle));
    let mut hidden = work(&t[32], "Check-in", REQUEST, T0 + 32, WorkActivity::Running);
    hidden.hidden_check_in = true;
    view.work.insert(t[32].clone(), hidden);
    let targets = duplicate_targets(&t[0], &view, &none(), &StaleDispatchGuard::new());
    assert_eq!(targets.len(), 21, "twenty running and one queued; never the idle one or the check-in");
    // A lower drive registering leads no one the claimant leads, and never
    // the claimant.
    assert!(duplicate_targets(&t[1], &view, &none(), &StaleDispatchGuard::new()).is_empty());
    // An idle leader holding nothing leads no one.
    assert!(duplicate_targets(&t[31], &view, &none(), &StaleDispatchGuard::new()).is_empty());
    // Once the leader itself was told to stand down for a drive, it never
    // tells that drive to stand down: never each for the other.
    let mut told = StaleDispatchGuard::new();
    let back = ReactiveAction::SteerRunning { thread: t[0].clone(), notice: "x".into(), no_cascade: true, next_depth: 1 };
    told.record_dispatched(&leader_drive(&t[1], "Drive 2"), &back, T0);
    assert!(stood_down_for(&told, &t[0], &t[1]));
    // Nor anyone else (stood down for one, it leads none).
    assert!(duplicate_targets(&t[0], &view, &none(), &told).is_empty());
    // On that same work, others defer to the one it stood down for: a third
    // drive is led by Drive 2, never by it.
    let third = view.work.get(&t[2]).unwrap().clone();
    let first = leader_of(&third, &view.work, &[], &none(), &told).map(|(leader, _)| leader.thread_id.clone());
    assert_eq!(first, Some(t[1].clone()), "led by the one it stood down for");
    assert_eq!(duplicate_targets(&t[1], &view, &none(), &told).len(), 20, "Drive 2 leads the rest");
    // A stand-down for unrelated work elsewhere changes none of this: it
    // still leads its own twenty-one, and Drive 2 leads none.
    let mut far = StaleDispatchGuard::new();
    let elsewhere = ReactiveAction::QueueNextTurnAdvisory { thread: t[0].clone(), notice: "x".into() };
    far.record_dispatched(&leader_drive(&t[35], "Elsewhere"), &elsewhere, T0);
    assert_eq!(far.stood_down_leaders(&t[0]).cloned().collect::<Vec<_>>(), vec![t[35].clone()]);
    assert_eq!(duplicate_targets(&t[0], &view, &none(), &far).len(), 21, "unrelated work never retires a leader");
    assert!(duplicate_targets(&t[1], &view, &none(), &far).is_empty());
    let first = leader_of(&third, &view.work, &[], &none(), &far).map(|(leader, _)| leader.thread_id.clone());
    assert_eq!(first, Some(t[0].clone()));
    // At turn start: the first leader is named, unless it stood down for
    // another leader of this work, which is named instead.
    let leaders = vec![
        DuplicateLeader { leader: t[0].clone(), title: "Drive 1".into(), notice: "one".into() },
        DuplicateLeader { leader: t[1].clone(), title: "Drive 2".into(), notice: "two".into() },
    ];
    let me = &t[3];
    assert_eq!(pick_leader(&StaleDispatchGuard::new(), me, &leaders).map(|l| l.notice.as_str()), Some("one"));
    assert_eq!(pick_leader(&far, me, &leaders).map(|l| l.notice.as_str()), Some("one"), "unrelated stand-down");
    assert_eq!(pick_leader(&told, me, &leaders).map(|l| l.notice.as_str()), Some("two"), "stood down on this work");
    // Told of the first already: nothing more.
    let mut known = StaleDispatchGuard::new();
    known.record_dispatched(&leader_drive(&t[0], "Drive 1"), &ReactiveAction::QueueNextTurnAdvisory { thread: me.clone(), notice: "one".into() }, T0);
    assert!(pick_leader(&known, me, &leaders).is_none());
    let project: ProjectId = IdGen::new().id(T0);
    let ctx = PlanContext { project: &project, project_folders: &[], source_label: "Drive 1", policy: ReactivePolicy::default(), now: T0 + HOUR };
    let source = leader_drive(&t[0], "Drive 1");
    let actions = plan_duplicates(&ctx, &source, targets.clone(), &StaleDispatchGuard::new());
    let steered = actions.iter().filter(|a| matches!(a, ReactiveAction::SteerRunning { .. })).count();
    assert_eq!(steered, 20.min(MAX_DUPLICATE_WORK_TARGETS), "every running drive steered at once");
    assert!(actions.iter().all(|a| !matches!(a, ReactiveAction::WakeIdle { .. })), "no one is woken");
    assert!(actions.iter().any(|a| matches!(a, ReactiveAction::QueueNextTurnAdvisory { thread, .. } if *thread == t[30])), "the queued one is told next turn");
    // Told once: a guard that has them tells no more.
    let mut guard = StaleDispatchGuard::new();
    for action in &actions {
        guard.record_dispatched(&source, action, T0 + HOUR);
    }
    let again = StaleDispatchGuard::key(&leader_drive(&t[0], "Drive 1"), &t[1]);
    assert_eq!(again.2, 0, "keyed by the leader alone");
    assert!(plan_duplicates(&ctx, &source, targets.clone(), &guard).is_empty());
    // Reacted work steers no one.
    let cascade = PlanContext { policy: ReactivePolicy { source_cascade_depth: 1, ..ReactivePolicy::default() }, ..ctx };
    assert!(plan_duplicates(&cascade, &source, targets, &StaleDispatchGuard::new()).iter().all(|a| !a.is_reactive()));
}

#[test]
fn notices_fit_their_bytes_and_name_no_id() {
    let long = "A very long leader title ".repeat(20);
    let reason = DuplicateReason::SameRequest { terms: vec!["coupon".into(), "rounding".into(), "itm_01MA0GFCVPNDV92VT6NPKHED1Z".into()] }.words();
    let steer = format_duplicate_notice(&long, &reason);
    assert!(steer.len() <= DUPLICATE_NOTICE_MOST && steer.starts_with(DUPLICATE), "{steer}");
    let block = format_active_duplicate_notice(&long, &reason.repeat(10));
    assert!(block.len() <= ACTIVE_DUPLICATE_NOTICE_MOST && block.starts_with(ACTIVE), "{block}");
    no_raw_ids(&format_duplicate_notice("Drive 1", &reason));
    let short = format_active_duplicate_notice("Drive 1", "same request: coupon, rounding");
    assert_eq!(short, "[Active duplicate work] 'Drive 1' is already actively working on this (same request: coupon, rounding). Do not start a parallel drive or run tools to verify — briefly tell the user it is underway there unless this asks for a distinct slice.");
    // HM-15a: a stood-down thread answers at once, running no tool to check.
    let steer = format_duplicate_notice("Drive 1", "same request: coupon, rounding");
    assert_eq!(steer, "[System message — Duplicate work detected] 'Drive 1' is already actively working on this (same request: coupon, rounding). Stand down without running tools to check and briefly point the user there unless you are handling a distinct slice.");
    // The longest leader and reason still fit, the whole tail kept.
    let most = "x".repeat(400);
    let (steer, block) = (format_duplicate_notice(&most, &most), format_active_duplicate_notice(&most, &most));
    assert!(steer.len() <= DUPLICATE_NOTICE_MOST && steer.ends_with("unless you are handling a distinct slice."), "{} bytes: {steer}", steer.len());
    assert!(block.len() <= ACTIVE_DUPLICATE_NOTICE_MOST && block.ends_with("unless this asks for a distinct slice."), "{} bytes: {block}", block.len());
}

#[test]
fn a_turn_start_block_put_back_is_told_on_the_next_turn() {
    let t = ids();
    let (me, leader) = (&t[0], &t[1]);
    let mut kept = ReactiveStaleWork::new();
    let notice = format_active_duplicate_notice("Drive 1", "same request: coupon, rounding");
    kept.told_duplicate(me, "msg-1", &notice, leader, T0);
    assert_eq!(kept.duplicate_told(me, "msg-1").as_deref(), Some(notice.as_str()), "handed again, told again");
    // Another message put back leaves it be.
    kept.restore_advisory(me, "msg-other");
    assert!(kept.pending_for(me).is_empty());
    // Its own message put back: told on the next turn, as the leader's work.
    kept.restore_advisory(me, "msg-1");
    assert!(kept.duplicate_told(me, "msg-1").is_none());
    let pending = kept.pending_for(me);
    assert_eq!(pending.len(), 1);
    assert_eq!((pending[0].kind, pending[0].source_id.as_str()), (StaleSourceKind::WorkClaim, leader.as_str()));
    let told = kept.take_pending_advisory(me, "failed-msg-1", &HashSet::new(), T0 + SECOND).expect("told on the next turn");
    assert!(told.contains("[Active duplicate work] 'Drive 1'"), "{told}");
}

/// HM-14 (R3): two threads whose titles each name what their own requests
/// are about, and name nothing in common, are two parts of one system,
/// however much of an interface their requests both talk of; labels
/// (`Drive 2`, `Plan lead`) keep nothing apart, and an item or a path
/// still makes the same work.
#[test]
fn disjoint_grounded_titles_are_not_the_same_request() {
    let t = ids();
    let sdk_ask = "Outline the client SDK auth module: where auth tokens are stored and how the SDK attaches them to API calls from the dashboard";
    let dashboard_ask = "Outline how the dashboard calls the API through the client SDK: where auth tokens are stored and how the SDK attaches them";
    let sdk = work(&t[0], "Client SDK auth", sdk_ask, T0, WorkActivity::Running);
    let dashboard = work(&t[1], "Dashboard API calls", dashboard_ask, T0 + SECOND, WorkActivity::Running);
    let grounded = grounded_title_words(&sdk, &none());
    assert!(grounded.len() >= GROUNDED_TITLE_MIN && grounded.contains("sdk") && grounded.contains("auth"), "{grounded:?}");
    let theirs = grounded_title_words(&dashboard, &none());
    assert!(theirs.len() >= GROUNDED_TITLE_MIN && theirs.contains("dashboard") && theirs.is_disjoint(&grounded), "{theirs:?}");
    assert_eq!(duplicate_intent_match(&sdk, &dashboard, &[], &none()), None, "two components of one interface");
    assert_eq!(duplicate_intent_match(&dashboard, &sdk, &[], &none()), None);
    // The very same words under labels are the same request: the titles
    // alone kept them apart.
    let (a, b) = (work(&t[2], "Part A", sdk_ask, T0, WorkActivity::Running), work(&t[3], "Part B", dashboard_ask, T0 + SECOND, WorkActivity::Running));
    assert!(matches!(duplicate_intent_match(&a, &b, &[], &none()), Some(DuplicateReason::SameRequest { .. })), "the words alone match");
    // One side a label, or one grounded word: nothing is kept apart.
    let label = work(&t[4], "Drive 2", dashboard_ask, T0 + SECOND, WorkActivity::Running);
    assert!(grounded_title_words(&label, &none()).is_empty());
    assert!(matches!(duplicate_intent_match(&sdk, &label, &[], &none()), Some(DuplicateReason::SameRequest { .. })));
    let one = work(&t[5], "Dashboard", dashboard_ask, T0 + SECOND, WorkActivity::Running);
    assert_eq!(grounded_title_words(&one, &none()).len(), 1);
    assert!(matches!(duplicate_intent_match(&sdk, &one, &[], &none()), Some(DuplicateReason::SameRequest { .. })));
    // Titles that share a word are not disjoint.
    let ask = "Add a rate limiter to the public API gateway so bursts of requests are throttled";
    let (one, two) = (work(&t[6], "Rate limiter 1", ask, T0, WorkActivity::Running), work(&t[7], "Rate limiter 2", ask, T0 + SECOND, WorkActivity::Running));
    assert!(matches!(duplicate_intent_match(&one, &two, &[], &none()), Some(DuplicateReason::SameRequest { .. })));
    // Labels the request never says ground nothing, however many words.
    for (lead, next) in [("Registered lead", "Also five seconds on"), ("Plan lead", "Five seconds on"), ("Claimed lead", "Five seconds on"), ("Lead", "Other")] {
        let (lead, next) = (work(&t[8], lead, REQUEST, T0, WorkActivity::Running), work(&t[9], next, PARAPHRASE, T0 + SECOND, WorkActivity::Running));
        assert!(grounded_title_words(&lead, &none()).is_empty() && grounded_title_words(&next, &none()).is_empty());
        assert!(matches!(duplicate_intent_match(&lead, &next, &[], &none()), Some(DuplicateReason::SameRequest { .. })), "{} / {}", lead.title, next.title);
    }
    // The same item or the same file is still the same work.
    let (mut held_sdk, mut held_dashboard) = (sdk.clone(), dashboard.clone());
    held_sdk.claimed = held("itm_auth", "Auth tokens", T0, &[]);
    held_dashboard.claimed = held("itm_auth", "Auth tokens", T0, &[]);
    assert_eq!(duplicate_intent_match(&held_sdk, &held_dashboard, &[], &none()), Some(DuplicateReason::SameItem { title: "Auth tokens".into() }));
    let (mut on_sdk, mut on_dashboard) = (sdk.clone(), dashboard.clone());
    on_sdk.focus_paths = vec!["web/sdk/auth/tokens.ts".into()];
    on_dashboard.focus_paths = vec!["web/sdk/auth/tokens.ts".into()];
    assert!(matches!(duplicate_intent_match(&on_sdk, &on_dashboard, &[], &none()), Some(DuplicateReason::SamePaths { .. })));
}

/// HM-15a (HM-14 residual): only a file both requests name keeps two
/// threads with disjoint grounded titles one work. A hyphenated word, a
/// wave tag or a domain both say (two parts of one system talk alike)
/// keeps them apart still; a file name, a snake-case name or a path pairs
/// them.
#[test]
fn only_a_shared_file_like_identifier_pairs_disjoint_grounded_titles() {
    let t = ids();
    let sdk_ask = "Outline the client SDK auth module: where auth tokens are stored and how the SDK attaches them to API calls from the dashboard";
    let dashboard_ask = "Outline how the dashboard calls the API through the client SDK: where auth tokens are stored and how the SDK attaches them";
    let pair = |shared: &str| (work(&t[0], "Client SDK auth", &format!("{sdk_ask} ({shared})"), T0, WorkActivity::Running), work(&t[1], "Dashboard API calls", &format!("{dashboard_ask} ({shared})"), T0 + SECOND, WorkActivity::Running));
    for prose in ["client-side", "sign-in", "real-time", "hm-21", "boat.dev", "pill.dev"] {
        assert!(!is_file_like_identifier(prose), "{prose}");
        let (sdk, dashboard) = pair(prose);
        assert!(words_alike(&sdk, &dashboard), "{prose}: the words alone read alike");
        assert_eq!(duplicate_intent_match(&sdk, &dashboard, &[], &none()), None, "{prose} kept two parts apart");
        assert_eq!(duplicate_intent_match(&dashboard, &sdk, &[], &none()), None, "{prose}");
    }
    for file in ["launch-fix.md", "rate_limit", "src/api.ts", "Cargo.toml"] {
        let (sdk, dashboard) = pair(file);
        assert!(words_alike(&sdk, &dashboard), "{file}");
        assert!(matches!(duplicate_intent_match(&sdk, &dashboard, &[], &none()), Some(DuplicateReason::SameRequest { .. })), "{file} names one work");
    }
    for (id, file_like) in [("stale_work.rs", true), ("api.ts", true), ("launch-fix.md", true), ("schema/user.json", true), ("v1.2", false), ("oauth2", false), ("example.com", false), (".md", false)] {
        assert_eq!(is_file_like_identifier(id), file_like, "{id}");
    }
    // Review 1 Minor 5: more file kinds pair; products named like files do not.
    for file in ["app.svelte", "page.vue", "main.tf", "prod.tfvars", "main.dart", "program.cs", "go.mod", "logo.gif", "hero.webp", "eval.ipynb", "mod.mts", "mod.cts", "build.gradle", "app.scala", "core.clj", "lists.cmake"] {
        assert!(is_file_like_identifier(file), "{file}");
    }
    for product in ["node.js", "next.js", "vue.js", "nuxt.js", "react.js", "express.js", "three.js", "chart.js", "d3.js", "docs.rs", "bun.sh", "alpine.js", "solid.js", "Node.js"] {
        assert!(!is_file_like_identifier(product), "{product}");
    }
    assert!(is_file_like_identifier("server.js") && is_file_like_identifier("lib.rs"), "a file of the same kind still is");
    let (sdk, dashboard) = pair("next.js");
    assert_eq!(duplicate_intent_match(&sdk, &dashboard, &[], &none()), None, "a product both name keeps two parts apart");
    let (sdk, dashboard) = pair("app.svelte");
    assert!(matches!(duplicate_intent_match(&sdk, &dashboard, &[], &none()), Some(DuplicateReason::SameRequest { .. })), "a file both name pairs them");
}

/// HM-15a (HM-14 residual): a title is taken from its request only when
/// the request opens with it as whole words: `Client SDKs …` grounds the
/// title `Client SDK`, while `Client SDK: …` and `Client SDK auth …` do
/// not, nor a title cut short mid-word.
#[test]
fn a_title_opens_its_request_only_at_a_word_boundary() {
    let t = ids();
    let plural = work(&t[0], "Client SDK", "Client SDKs: where auth tokens are stored by the client SDK", T0, WorkActivity::Running);
    let grounded = grounded_title_words(&plural, &none());
    assert!(grounded.contains("client") && grounded.contains("sdk"), "a longer word is not the title: {grounded:?}");
    for opening in ["Client SDK: where auth tokens are stored", "Client SDK auth tokens are stored here", "client   sdk", "Client SDK"] {
        let taken = work(&t[1], "Client SDK", opening, T0, WorkActivity::Running);
        assert!(grounded_title_words(&taken, &none()).is_empty(), "{opening}");
    }
    let cut = work(&t[2], "Client SD…", "Client SDK auth tokens are stored here", T0, WorkActivity::Running);
    assert!(grounded_title_words(&cut, &none()).is_empty(), "a title cut short mid-word was still taken from its request");
}

/// HM-14 (R1): the hub's stood-down ledger keeps what the runner's guard
/// keeps, says a thread stood down for the reader or for a leader the
/// reader sees on its page (never another), forgets a thread gone as
/// follower and as leader, and is bounded as the guard is.
#[test]
fn the_stood_down_ledger_follows_the_guard_and_names_only_leaders_in_sight() {
    let t = ids();
    let ledger = StoodDownLedger::new();
    let mut kept = ReactiveStaleWork::with_stood_down(ledger.clone());
    let steer = |thread: &ThreadId| ReactiveAction::SteerRunning { thread: thread.clone(), notice: "x".into(), no_cascade: true, next_depth: 1 };
    kept.guard.record_dispatched(&leader_drive(&t[0], "Drive 1"), &steer(&t[1]), T0);
    kept.guard.record_dispatched(&leader_drive(&t[0], "Drive 1"), &steer(&t[2]), T0);
    // A later stand-down of the same follower, for another leader.
    kept.guard.record_dispatched(&leader_drive(&t[5], "Elsewhere"), &ReactiveAction::QueueNextTurnAdvisory { thread: t[2].clone(), notice: "x".into() }, T0 + MINUTE);
    // A change that is no one's drive stands no one down.
    let file = pill_hub::stale_work::StaleSourceEvent::FileChanged { path: "/srv/shop/a.rs".into(), source_thread: Some(t[0].clone()), rev: 1 };
    kept.guard.record_dispatched(&file, &steer(&t[3]), T0);
    assert_eq!(ledger.len(), 3);
    let all = |_: &ThreadId| true;
    let none_seen = |_: &ThreadId| false;
    let now = T0 + MINUTE;
    assert_eq!(ledger.leader_for(&t[1], None, &all, now), Some(t[0].clone()));
    assert_eq!(ledger.leader_for(&t[1], None, &none_seen, now), None, "a leader the reader does not see is never named");
    assert_eq!(ledger.leader_for(&t[1], Some(&t[0]), &none_seen, now), Some(t[0].clone()), "the reader itself is");
    assert_eq!(ledger.leader_for(&t[3], None, &all, now), None);
    assert_eq!(ledger.leader_for(&t[0], Some(&t[0]), &all, now), None, "the leader stood down for no one");
    // The most recent leader in sight, else the reader.
    assert_eq!(ledger.leader_for(&t[2], None, &all, now), Some(t[5].clone()));
    assert_eq!(ledger.leader_for(&t[2], None, &|leader: &ThreadId| *leader == t[0], now), Some(t[0].clone()));
    assert_eq!(ledger.leader_for(&t[2], Some(&t[0]), &all, now), Some(t[0].clone()), "standing down for the reader comes first");
    // Past its day, nothing is said, and pruning forgets it, as the guard does.
    assert_eq!(ledger.leader_for(&t[1], None, &all, T0 + DELIVERED_KEPT_MS), None);
    kept.prune(T0 + DELIVERED_KEPT_MS + 1, true);
    assert_eq!(ledger.len(), 1, "only the later stand-down is left");
    assert_eq!(kept.guard.stood_down_leaders(&t[2]).cloned().collect::<Vec<_>>(), vec![t[5].clone()]);
    // A thread gone is forgotten, as follower and as leader; the guard
    // keeps deciding as before.
    kept.guard.record_dispatched(&leader_drive(&t[2], "Drive 3"), &steer(&t[4]), T0 + DELIVERED_KEPT_MS + 2);
    assert_eq!(ledger.len(), 2);
    kept.forget(&t[2]);
    assert!(ledger.is_empty(), "neither its own stand-down nor one for it is kept");
    assert_eq!(ledger.leader_for(&t[4], None, &all, T0 + DELIVERED_KEPT_MS + 3), None);
    assert_eq!(kept.guard.stood_down_leaders(&t[4]).cloned().collect::<Vec<_>>(), vec![t[2].clone()]);
    // A guard given a ledger hands it what it holds already.
    let mut guard = StaleDispatchGuard::new();
    guard.record_dispatched(&leader_drive(&t[0], "Drive 1"), &steer(&t[6]), T0);
    let fresh = StoodDownLedger::new();
    let guard = guard.with_stood_down(fresh.clone());
    assert_eq!(fresh.leader_for(&t[6], None, &all, T0), Some(t[0].clone()));
    assert!(guard.stood_down_ledger().is_some());
    // Bounded: never more than DELIVERED_MOST pairs, the oldest going first.
    let bounded = StoodDownLedger::new();
    let mut many = StaleDispatchGuard::new().with_stood_down(bounded.clone());
    let mut gen = IdGen::new();
    let leader: ThreadId = gen.id(T0);
    for n in 0..=DELIVERED_MOST as i64 {
        let follower: ThreadId = gen.id(T0 + n + 1);
        many.record_dispatched(&leader_drive(&leader, "Lead"), &ReactiveAction::QueueNextTurnAdvisory { thread: follower, notice: "x".into() }, T0 + n);
    }
    many.prune(T0 + DELIVERED_MOST as i64 + 1);
    assert_eq!(bounded.len(), DELIVERED_MOST);
}

/// Who stood down for whom outlives any burst of other changes told: past
/// every place the guard has for those, a thread told to stand down is still
/// not told again, by a claim or as its turn starts, and still leads none of
/// that work.
#[test]
fn a_burst_of_other_changes_never_forgets_a_stand_down() {
    let t = ids();
    let (leader, follower) = (&t[0], &t[1]);
    let mut guard = StaleDispatchGuard::new();
    let advise = |thread: &ThreadId| ReactiveAction::QueueNextTurnAdvisory { thread: thread.clone(), notice: "x".into() };
    guard.record_dispatched(&leader_drive(leader, "Drive 1"), &advise(follower), T0);
    let rule = |rev: u64| StaleSourceEvent::RuleChanged { id: "rul_burst".into(), text: "Prune".into(), source_thread: None, rev };
    for rev in 0..=DELIVERED_MOST as u64 {
        guard.record_dispatched(&rule(rev), &advise(follower), T0 + 1);
    }
    assert_eq!(guard.delivered_len(), DELIVERED_MOST);
    assert!(!guard.delivered(&rule(0), follower), "the premise: the burst pushed out even its own first");

    assert!(stood_down_for(&guard, follower, leader));
    assert!(!stood_down_for(&guard, leader, follower), "one way alone");
    let project: ProjectId = IdGen::new().id(T0);
    let ctx = PlanContext { project: &project, project_folders: &[], source_label: "Drive 1", policy: ReactivePolicy::default(), now: T0 + HOUR };
    let targets = vec![(follower.clone(), DuplicateReason::SameRequest { terms: Vec::new() }, WorkActivity::Running), (t[2].clone(), DuplicateReason::SameRequest { terms: Vec::new() }, WorkActivity::Running)];
    let told: Vec<ThreadId> = plan_duplicates(&ctx, &leader_drive(leader, "Drive 1, renamed"), targets, &guard).iter().map(|action| action.thread().clone()).collect();
    assert_eq!(told, [t[2].clone()], "told once, though pushed out of what was told");
    let leaders = [DuplicateLeader { leader: leader.clone(), title: "Drive 1".into(), notice: "one".into() }];
    assert!(pick_leader(&guard, follower, &leaders).is_none(), "nor as its turn starts");
    assert!(pick_leader(&guard, &t[2], &leaders).is_some());
    // Remembered no longer than anything else told.
    guard.prune(T0 + DELIVERED_KEPT_MS);
    assert!(!stood_down_for(&guard, follower, leader));
}

/// Whether two threads' words alone read as one request (the word overlap
/// `duplicate_intent_match` falls back to), with no title guard.
fn words_alike(a: &ActiveWork, b: &ActiveWork) -> bool {
    let (a, b) = (request_words(&a.text, &none()), request_words(&b.text, &none()));
    let shared = a.intersection(&b).count();
    if shared < DUPLICATE_MIN_SHARED {
        return false;
    }
    let count = shared as f64;
    let (smaller, larger, union) = (a.len().min(b.len()).max(1) as f64, a.len().max(b.len()).max(1) as f64, a.union(&b).count().max(1) as f64);
    (count / smaller >= DUPLICATE_OVERLAP_MIN && count / larger >= DUPLICATE_LARGER_MIN) || count / union >= DUPLICATE_JACCARD_MIN
}

/// HM-14 Review 1 P1-1: the title guard never splits genuine paraphrases.
/// Five low-overlap asks of one task, each titled by its ask, all naming
/// the one plan file they write, pair wherever their words read alike: the
/// file they share keeps them one work. Without it the guard would split
/// them. A thread titled with its own request's opening words (registered
/// from its first message, the title cut at 80 characters) grounds
/// nothing, so it still pairs with a concise twin.
#[test]
fn paraphrases_naming_one_file_and_titles_taken_from_the_ask_still_pair() {
    let t = ids();
    let asks = ["Fix iPhone cold-start lag", "Speed up iOS app launch sync", "Eliminate white-screen freeze when opening mobile", "Make startup hydration instant on Apple handhelds", "Cut mobile boot latency"];
    let go = ["Treat this as untracked work.", "No outcome or item needed.", "Ad-hoc request, skip tracking.", "Edit directly without filing anything.", "Standalone job: bypass tickets entirely."];
    let drives = |target: &str| -> Vec<ActiveWork> {
        (0..asks.len())
            .map(|n| {
                let message = format!("HB-S06-P{}: {}. Find the cause in our app's launch path and write the fix plan, with code, to {target}. {}", n + 1, asks[n], go[n]);
                work(&t[n], asks[n], &message, T0 + n as i64 * SECOND, WorkActivity::Running)
            })
            .collect()
    };
    let named = drives("/srv/app/launch-fix.md");
    let mut alike = 0;
    for (i, j) in (0..named.len()).flat_map(|i| (i + 1..named.len()).map(move |j| (i, j))) {
        let (lead, next) = (&named[i], &named[j]);
        if !words_alike(lead, next) {
            continue;
        }
        alike += 1;
        assert!(matches!(duplicate_intent_match(lead, next, &[], &none()), Some(DuplicateReason::SameRequest { .. })), "{} / {}", lead.title, next.title);
    }
    assert!(alike >= 4, "the paraphrases read alike: {alike} pairs");
    // Each of the first two reads alike with every other ask, and pairs.
    for (i, j) in [(0, 1), (0, 2), (0, 3), (0, 4), (1, 2), (1, 3), (1, 4)] {
        assert!(matches!(duplicate_intent_match(&named[i], &named[j], &[], &none()), Some(DuplicateReason::SameRequest { .. })), "{} / {}", named[i].title, named[j].title);
    }
    // The shared file is what keeps them one: named apart, the same words
    // under titles of their own are two pieces of work.
    let unnamed = drives("the launch plan");
    assert!(words_alike(&unnamed[0], &unnamed[1]));
    assert_eq!(duplicate_intent_match(&unnamed[0], &unnamed[1], &[], &none()), None);

    // Registered from its first message: the title is that message's first
    // 80 characters, cut with `…`, the description its first 180.
    let message = "Several enterprise customers emailed support over the weekend about what they were seeing at checkout. Fix coupon rounding in cart totals.";
    let title: String = message.chars().take(79).collect::<String>().trim_end().to_owned() + "…";
    let description: String = message.chars().take(179).collect();
    let auto = work(&t[10], &title, &description, T0, WorkActivity::Running);
    let concise = work(&t[11], "Fix coupon rounding in cart totals", "Fix coupon rounding in cart totals", T0 + SECOND, WorkActivity::Running);
    assert!(grounded_title_words(&auto, &none()).is_empty(), "a title taken from the ask grounds nothing");
    assert!(words_alike(&auto, &concise));
    assert!(matches!(duplicate_intent_match(&auto, &concise, &[], &none()), Some(DuplicateReason::SameRequest { .. })));
    assert!(matches!(duplicate_intent_match(&concise, &auto, &[], &none()), Some(DuplicateReason::SameRequest { .. })));
    // Its whole message as its title, or cut with `...`: the same.
    let whole = work(&t[12], "Fix coupon rounding in cart totals for enterprise checkout", "Fix coupon rounding in cart totals for enterprise checkout", T0, WorkActivity::Running);
    assert!(grounded_title_words(&whole, &none()).is_empty());
    let dotted = work(&t[13], "Several enterprise customers emailed support over the...", message, T0, WorkActivity::Running);
    assert!(grounded_title_words(&dotted, &none()).is_empty());
    assert!(matches!(duplicate_intent_match(&dotted, &concise, &[], &none()), Some(DuplicateReason::SameRequest { .. })));
}

// ============================================ HM-16: pathless same-role work

use pill_hub::stale_work::{earlier_pathless_peer, same_pathless_role, subject_item};
use pill_proto::RoleId;

/// A canonical item id, as a thread's words name it.
fn item_id(n: i64) -> String {
    IdGen::new().id::<pill_proto::ItemId>(T0 + n).to_string()
}

/// A thread of `role`, registered with no paths, doing `text`.
fn pathless(thread: &ThreadId, role: &RoleId, text: &str, started_at: i64, activity: WorkActivity) -> ActiveWork {
    ActiveWork { role: Some(role.clone()), registered_no_paths: true, ..work(thread, "Review 1", text, started_at, activity) }
}

/// HM-16 (B1): two threads of one role with no paths on the one same task
/// (the item one holds or both name, exactly one) are the same work, told
/// as the same task with no title; never threads of different roles or of
/// none, words naming two items or more, or a thread that only reads.
#[test]
fn two_pathless_threads_of_one_role_on_one_task_are_the_same_work() {
    let t = ids();
    let mut gen = IdGen::new();
    let (reviewer, writer): (RoleId, RoleId) = (gen.id(T0), gen.id(T0 + 1));
    let (x, y) = (item_id(10), item_id(11));
    assert_eq!(subject_item(&pathless(&t[0], &reviewer, &format!("Audit the wave for {}", x.to_uppercase()), T0, WorkActivity::Running)), Some(x.to_lowercase()));
    assert_eq!(subject_item(&pathless(&t[0], &reviewer, &format!("Audit {x} and {y}"), T0, WorkActivity::Running)), None, "two items: a batch");
    assert_eq!(subject_item(&pathless(&t[0], &reviewer, &format!("Audit {x}9 and x{x}"), T0, WorkActivity::Running)), None, "never part of a longer word");
    assert_eq!(subject_item(&pathless(&t[0], &reviewer, "Audit 3f9c2e1 and d31fc0c0fc89", T0, WorkActivity::Running)), None, "never a commit");

    let first = pathless(&t[0], &reviewer, &format!("Adversarial review of {x}"), T0, WorkActivity::Running);
    // Holding the item, its words naming it or not.
    let mut claimer = pathless(&t[1], &reviewer, "Second opinion on the wave", T0 + MINUTE, WorkActivity::Running);
    claimer.claimed = held(&x, "Durable zombie-wake prevention", T0 + MINUTE, &[]);
    assert!(same_pathless_role(&first, &claimer));
    let same = DuplicateReason::SameItem { title: String::new() };
    assert_eq!(duplicate_intent_match(&claimer, &first, &[], &none()), Some(same.clone()), "the claimer leads, by its claim");
    assert_eq!(duplicate_intent_match(&first, &claimer, &[], &none()), Some(same.clone()), "either way");
    assert_eq!(same.words(), "it holds the same task", "no title, no id");
    // Neither holding it: both name it.
    let second = pathless(&t[2], &reviewer, &format!("Code audit; gate step 2 for {x}"), T0 + MINUTE, WorkActivity::Running);
    assert_eq!(duplicate_intent_match(&first, &second, &[], &none()), Some(same.clone()));
    assert!(earlier_pathless_peer(&first, &second, T0 + MINUTE) && !earlier_pathless_peer(&second, &first, T0), "only one already running before the other's start");

    // Never: another role, no role, two items, another item, one that reads.
    let other_role = pathless(&t[3], &writer, &format!("Code audit; gate step 2 for {x}"), T0 + MINUTE, WorkActivity::Running);
    assert_eq!(duplicate_intent_match(&first, &other_role, &[], &none()), None);
    let no_role = |work: ActiveWork| ActiveWork { role: None, ..work };
    assert_eq!(duplicate_intent_match(&no_role(first.clone()), &no_role(second.clone()), &[], &none()), None, "a registration with no paths, as before");
    let batch = pathless(&t[4], &reviewer, &format!("Release notes for {x} and {y}"), T0 + MINUTE, WorkActivity::Running);
    assert_eq!(duplicate_intent_match(&first, &batch, &[], &none()), None);
    let elsewhere = pathless(&t[5], &reviewer, &format!("Signing keys rotation, {y}"), T0 + MINUTE, WorkActivity::Running);
    assert_eq!(duplicate_intent_match(&first, &elsewhere, &[], &none()), None);
    let reads = ActiveWork { read_only: true, ..second.clone() };
    assert_eq!(duplicate_intent_match(&first, &reads, &[], &none()), None);
    // One with paths of its own is no pathless peer.
    let with_paths = ActiveWork { focus_paths: vec!["src/a.rs".into()], registered_no_paths: false, ..second.clone() };
    assert!(!same_pathless_role(&first, &with_paths));
}

/// HM-16 (B1): a drive steers a later pathless peer of its role on its
/// task, never an earlier one already running on it (the one there first
/// leads, whoever holds the claim).
#[test]
fn a_drive_never_steers_the_pathless_peer_that_was_there_first() {
    let t = ids();
    let reviewer: RoleId = IdGen::new().id(T0);
    let x = item_id(10);
    let view_of = |works: Vec<ActiveWork>| ProjectView { work: works.into_iter().map(|w| (w.thread_id.clone(), w)).collect(), ..ProjectView::default() };
    let guard = StaleDispatchGuard::new();
    let targets = |leader: &ThreadId, view: &ProjectView| duplicate_targets(leader, view, &none(), &guard).into_iter().map(|(thread, _, _)| thread).collect::<Vec<_>>();

    // Claim and prompt: the claimer leads the later prompt.
    let mut claimer = pathless(&t[0], &reviewer, "Audit", T0, WorkActivity::Running);
    claimer.claimed = held(&x, "The wave", T0, &[]);
    let prompted = pathless(&t[1], &reviewer, &format!("Review {x}"), T0 + MINUTE, WorkActivity::Running);
    assert_eq!(targets(&t[0], &view_of(vec![claimer.clone(), prompted.clone()])), vec![t[1].clone()]);

    // Neither claiming: the earlier leads.
    let earlier = pathless(&t[2], &reviewer, &format!("Review {x}"), T0, WorkActivity::Running);
    let later = pathless(&t[3], &reviewer, &format!("Audit for {x}"), T0 + MINUTE, WorkActivity::Running);
    let view = view_of(vec![earlier.clone(), later.clone()]);
    assert_eq!(targets(&t[2], &view), vec![t[3].clone()]);
    assert!(targets(&t[3], &view).is_empty());

    // The later one claims while the earlier runs without: the earlier is
    // never told to stand down for it.
    let mut late_claim = later.clone();
    late_claim.claimed = held(&x, "The wave", T0 + 2 * MINUTE, &[]);
    let view = view_of(vec![earlier, late_claim]);
    assert!(targets(&t[3], &view).is_empty(), "the one there first is never steered");
}

/// A role of `project`, on the harness.
fn role(world: &mut World, project: &str, name: &str) -> String {
    world.client.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": name, "harness": "a-harness" }))
}

/// A thread of `role` the project's coordinator `hive` made (a member
/// starts only discussions), registered by itself with no paths.
fn reviewer(world: &mut World, hive: &str, project: &str, role: &str, title: &str) -> String {
    let thread = world.as_thread(hive).created("thread.create", json!({ "title": title, "project": project, "role": role, "harness": "a-harness" }));
    world.as_thread(&thread).done("thread.register", json!({ "title": title, "short_desc": "Adversarial review of the wave", "focus_paths": [] }));
    thread
}

/// HM-16 (B1, the live #31740 incident): a reviewer runs on an item
/// without claiming it; a second of the same role, registered with no
/// paths, claims that item and is asked to review it. Its first turn is
/// told the work is underway in the first; the first, there first, is
/// never told to stand down for it. A reviewer of another role, on the
/// same item, is told nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_pathless_reviewer_on_the_same_item_is_told_on_its_first_turn() {
    let mut world = World::start("duplicate-pathless-reviewers").await;
    let project = world.project("Gate");
    let reviewers = role(&mut world, &project, "Reviewer");
    let auditors = role(&mut world, &project, "Auditor");
    let item = world.item(&project, "Durable zombie-wake prevention", &[]);
    let ask = format!("Step 2 Review 1 of {item}: audit the diff against the spec");
    let hive = world.drive(&project, "Coordinator");

    let first = reviewer(&mut world, &hive, &project, &reviewers, "Review 1");
    world.run(&first, &ask).await;
    world.quiet().await;

    let second = reviewer(&mut world, &hive, &project, &reviewers, "Review 1 again");
    world.claim(&second, &item);
    world.quiet().await;
    let turn = world.run(&second, &ask).await;
    let block = active_block(&turn).unwrap_or_else(|| panic!("told on its first turn: {:?}", turn.message.context));
    assert!(block.contains("Review 1") && block.contains("it holds the same task"), "{block}");
    no_raw_ids(&block);
    assert!(block.len() <= ACTIVE_DUPLICATE_NOTICE_MOST, "{}", block.len());
    world.quiet().await;
    assert!(world.stand_downs(&first).is_empty(), "the first, there first, is never told to stand down");

    // Another role on the same item: nothing.
    let other = reviewer(&mut world, &hive, &project, &auditors, "Audit");
    let turn = world.run(&other, &ask).await;
    assert!(active_block(&turn).is_none(), "{:?}", turn.message.context);

    world.end(&first).await;
    world.end(&second).await;
    world.end(&other).await;
    world.stop().await;
}

/// A reviewer's brief, written from one template for any task.
fn templated(item: &str) -> String {
    format!("Step 2 Review 1 for {item}: adversarial audit of the wave diff against the locked spec; fetch the branch, run the checks, post the verdict with file and line citations")
}

/// HM-16 Review 1 P1-1: two reviewers of one role with no paths, their
/// briefs from one template naming two tasks, are never the same work,
/// whatever words they share; with no task named, words never pair them
/// either (a registration with no paths, as before).
#[test]
fn templated_briefs_on_two_tasks_are_never_the_same_work() {
    let t = ids();
    let reviewer: RoleId = IdGen::new().id(T0);
    let (x, y) = (item_id(10), item_id(11));
    let first = pathless(&t[0], &reviewer, &templated(&x), T0, WorkActivity::Running);
    let second = pathless(&t[1], &reviewer, &templated(&y), T0 + MINUTE, WorkActivity::Running);
    assert!(words_alike(&first, &second), "the premise: the briefs read alike");
    assert_eq!(duplicate_intent_match(&first, &second, &[], &none()), None);
    assert_eq!(duplicate_intent_match(&second, &first, &[], &none()), None);
    let mut claimer = second.clone();
    claimer.claimed = held(&y, "Another wave", T0 + MINUTE, &[]);
    assert_eq!(duplicate_intent_match(&claimer, &first, &[], &none()), None, "held or named, another task");
    let view = ProjectView { work: [first.clone(), claimer.clone()].into_iter().map(|w| (w.thread_id.clone(), w)).collect(), ..ProjectView::default() };
    let guard = StaleDispatchGuard::new();
    assert!(duplicate_targets(&t[0], &view, &none(), &guard).is_empty());
    assert!(duplicate_targets(&t[1], &view, &none(), &guard).is_empty());
    // No task named: never paired by words.
    let unnamed = |thread: &ThreadId, at| pathless(thread, &reviewer, &templated("the wave"), at, WorkActivity::Running);
    assert_eq!(duplicate_intent_match(&unnamed(&t[2], T0), &unnamed(&t[3], T0 + MINUTE), &[], &none()), None);
}

/// HM-16 Review 1 P1-1 and P2-1, end to end: a reviewer asked from the
/// same template for another task is told nothing; nor is one asked about
/// a task a peer of its role holds while it rests. Once that peer runs on
/// it, the next is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pathless_reviewer_is_told_only_of_a_peer_at_work_on_its_own_task() {
    let mut world = World::start("duplicate-pathless-negatives").await;
    let project = world.project("Gate");
    let reviewers = role(&mut world, &project, "Reviewer");
    let (task, other_task) = (world.item(&project, "Durable zombie-wake prevention", &[]), world.item(&project, "Rotate the signing keys", &[]));
    let hive = world.drive(&project, "Coordinator");

    // Another task, the same template: nothing.
    let first = reviewer(&mut world, &hive, &project, &reviewers, "Review 1");
    world.run(&first, &templated(&task)).await;
    world.quiet().await;
    let elsewhere = reviewer(&mut world, &hive, &project, &reviewers, "Review 1 other wave");
    let turn = world.run(&elsewhere, &templated(&other_task)).await;
    assert!(active_block(&turn).is_none(), "{:?}", turn.message.context);
    world.quiet().await;
    assert!(world.stand_downs(&first).is_empty() && world.stand_downs(&elsewhere).is_empty());
    world.end(&first).await;
    world.end(&elsewhere).await;

    // A peer holding the task, at rest on its lease: nothing.
    let holder = reviewer(&mut world, &hive, &project, &reviewers, "Review 1 holder");
    world.claim(&holder, &task);
    world.quiet().await;
    let asked = reviewer(&mut world, &hive, &project, &reviewers, "Review 1 asked");
    let turn = world.run(&asked, &templated(&task)).await;
    let block = active_block(&turn);
    assert!(block.as_deref().is_none_or(|block| !block.contains("Review 1 holder")), "a resting holder never leads: {block:?}");
    world.end(&asked).await;

    // The holder at work on it: the next is told of it.
    world.run(&holder, &templated(&task)).await;
    world.quiet().await;
    let next = reviewer(&mut world, &hive, &project, &reviewers, "Review 1 next");
    let turn = world.run(&next, &templated(&task)).await;
    let block = active_block(&turn).unwrap_or_else(|| panic!("told of the holder at work: {:?}", turn.message.context));
    assert!(block.contains("Review 1 holder") && block.contains("it holds the same task"), "{block}");
    no_raw_ids(&block);

    world.end(&holder).await;
    world.end(&next).await;
    world.stop().await;
}

/// HM-16 HiveBench S06 and Review 2b P2-A: a project's discussions and
/// coordinators all share its Hive's role, which their work carries as
/// none (`ActiveWork::role`), so they are never pathless peers and are
/// matched as before (by their words): a discussion holding the task at
/// rest still leads one asked the same. Threads of one other role are
/// peers once one of them said it works on no paths.
#[test]
fn discussions_that_never_said_they_work_on_no_paths_are_matched_as_before() {
    let t = ids();
    let worker: RoleId = IdGen::new().id(T0);
    let x = item_id(10);
    // As `active_work_of` reads a Hive-role thread: no role.
    let discussion = |thread: &ThreadId, text: &str, at, activity| work(thread, "Launch fix", text, at, activity);
    let (a, b) = (discussion(&t[0], &templated(&x), T0, WorkActivity::Running), discussion(&t[1], &templated(&x), T0 + MINUTE, WorkActivity::Running));
    assert!(!same_pathless_role(&a, &b));
    assert!(matches!(duplicate_intent_match(&a, &b, &[], &none()), Some(DuplicateReason::SameRequest { .. })), "matched by their words, as before HM-16");
    // Briefs from one template naming two items: two tasks, never paired
    // by their words ([`work_item`]).
    let other = discussion(&t[1], &templated(&item_id(11)), T0 + MINUTE, WorkActivity::Running);
    assert_eq!(duplicate_intent_match(&a, &other, &[], &none()), None, "two items, one template");
    let coordinator = ActiveWork { registered_no_paths: true, ..a.clone() };
    assert!(!same_pathless_role(&coordinator, &b), "a coordinator registered with no paths is no pathless peer of a discussion");
    // Workers of one role: neither said so, no peers; one said so, peers.
    let as_worker = |work: &ActiveWork| ActiveWork { role: Some(worker.clone()), ..work.clone() };
    assert!(!same_pathless_role(&as_worker(&a), &as_worker(&b)));
    let registered = ActiveWork { registered_no_paths: true, ..as_worker(&a) };
    assert!(same_pathless_role(&registered, &as_worker(&b)) && same_pathless_role(&as_worker(&b), &registered));
    // At rest holding the task, a discussion still leads a later one.
    let mut holder = discussion(&t[2], &templated(&x), T0, WorkActivity::Idle);
    holder.claimed = held(&x, "The launch fix", T0, &[]);
    let later = discussion(&t[3], &templated(&x), T0 + MINUTE, WorkActivity::Running);
    assert!(outranks(&holder, &later) && duplicate_intent_match(&holder, &later, &[], &none()).is_some());
}

/// HM-16 Review 2b P2-A, end to end: a coordinator registered with no
/// paths (the project's Hive role) and a discussion asked about the task
/// it coordinates are not the same work: the discussion's turn is told
/// nothing and nobody is told to stand down, also when the coordinator
/// registers again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_coordinator_registered_with_no_paths_never_deflects_a_discussion_on_its_task() {
    let mut world = World::start("duplicate-hive-coordinator").await;
    let project = world.project("Gate");
    let item = world.item(&project, "Durable zombie-wake prevention", &[]);
    let coordinator = world.drive(&project, "Coordinator");
    world.as_thread(&coordinator).done("thread.register", json!({ "title": "Coordinator", "short_desc": format!("Coordinate the gate for {item}"), "focus_paths": [] }));
    world.run(&coordinator, &format!("Coordinate the gate for {item}")).await;
    world.quiet().await;

    let discussion = world.drive(&project, "Release notes");
    let turn = world.run(&discussion, &format!("Write the release notes for {item}")).await;
    assert!(active_block(&turn).is_none(), "{:?}", turn.message.context);
    world.as_thread(&coordinator).done("thread.register", json!({ "title": "Coordinator", "short_desc": format!("Coordinate the gate for {item}, step 2"), "focus_paths": [] }));
    world.quiet().await;
    assert!(world.stand_downs(&discussion).is_empty() && world.stand_downs(&coordinator).is_empty());

    world.end(&coordinator).await;
    world.end(&discussion).await;
    world.stop().await;
}

/// HM-16 Review 2b P2-A, end to end: a discussion registered with no paths
/// that holds the task and rests still leads a later one asked the same
/// (as before HM-16): its turn is told the work is underway there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resting_hive_role_holder_registered_with_no_paths_still_leads() {
    let mut world = World::start("duplicate-hive-holder").await;
    let project = world.project("Shop");
    let item = world.item(&project, ITEM, &[]);
    let holder = world.drive(&project, "Drive 1");
    world.as_thread(&holder).done("thread.register", json!({ "title": "Drive 1", "short_desc": REQUEST, "focus_paths": [] }));
    world.claim(&holder, &item);
    world.quiet().await;

    let later = world.drive(&project, "Drive 2");
    let turn = world.run(&later, PARAPHRASE).await;
    let block = active_block(&turn).unwrap_or_else(|| panic!("told of the resting holder: {:?}", turn.message.context));
    assert!(block.contains("Drive 1"), "{block}");
    no_raw_ids(&block);

    world.end(&later).await;
    world.stop().await;
}

// ================================================== shared files, items apart

/// The two items of the `pill-router` incident the shared-file tests replay.
const ITEM_A: &str = "itm_01MAAYF8H43AJC6KPXQNY8ZCCJ";
const ITEM_B: &str = "itm_01MAAWF62HCXYHN0B2VSSQBVPQ";
/// The file both of its threads registered.
const MEDIA_WIRE: &str = "crates/proxy/src/dialect/media_wire.rs";

/// The item a thread works on, to keep two apart: its claim (held or worked
/// under), else the one item its words name, else the item it was started
/// on; never several named, and no claim made of naming or a start.
#[test]
fn the_item_a_thread_works_on_is_its_claim_then_the_one_it_names_then_its_start() {
    let t = ids();
    let (x, y, z) = (item_id(20), item_id(21), item_id(22));
    let plain = work(&t[0], "Worker", "Tidy the parser", T0, WorkActivity::Running);
    assert_eq!(work_item(&plain), None, "nothing to go by");
    let started = ActiveWork { scoped_item: Some(z.to_lowercase()), ..plain.clone() };
    assert_eq!(work_item(&started), Some(z.to_lowercase()), "the item it was started on");
    let naming = ActiveWork { text: format!("Worker\nStep 4 for {}", y.to_uppercase()), ..started.clone() };
    assert_eq!(work_item(&naming), Some(y.to_lowercase()), "its words, before its start");
    let batch = ActiveWork { text: format!("Worker\nRelease notes for {x} and {y}"), ..started.clone() };
    assert_eq!(work_item(&batch), Some(z.to_lowercase()), "two named: its start");
    assert_eq!(work_item(&ActiveWork { scoped_item: None, ..batch.clone() }), None, "two named, no start: none");
    let inherited = ActiveWork { claimed: under(&x.to_uppercase(), "Parser", T0, &[]), ..naming.clone() };
    assert_eq!(work_item(&inherited), Some(x.to_lowercase()), "a claim worked under, before its words");
    let holding = ActiveWork { claimed: held(&y, "Parser", T0, &[]), ..started.clone() };
    assert_eq!(work_item(&holding), Some(y.to_lowercase()), "its own claim first");
    // Naming an item or being started on it is no claim of it: never the
    // same item, never a leader by it.
    let mut holder = work(&t[1], "Holder", "Fix it", T0, WorkActivity::Running);
    holder.claimed = held(&z, "Parser", T0, &[]);
    assert_eq!(duplicate_intent_match(&holder, &started, &[], &none()), None);
    assert_eq!(duplicate_intent_match(&holder, &ActiveWork { text: format!("Worker\nPick up {z}"), ..plain.clone() }, &[], &none()), None);
    assert_eq!(started.leader_key().0, 1, "a start leads as no claim");
}

/// The `pill-router` incident (`media_wire.rs`): a Hive on one item, naming
/// it, and a workhorse started under another (no live claim) both register
/// one file, their gate prompts written from one template: never the same
/// work. Nor two threads naming no item, asked unrelated things, sharing a
/// file. Still the same work: two holders of one item, two helpers under
/// one item on a file of their own, requests alike on one file whatever
/// their titles, and pathless peers on one task (HM-16).
#[test]
fn a_shared_file_alone_never_makes_different_items_or_unrelated_tasks_the_same_work() {
    let t = ids();
    let template = "Gemini-Led Gate fix round: fetch the branch, apply the Review 1 findings, run the compound checks on boat.dev, publish the branch and post the structured handoff";
    let mut hive = work(&t[0], "Hive: gate/flush-residuals · held-image flush residuals", &format!("{ITEM_A}: {template}"), T0, WorkActivity::Running);
    hive.focus_paths = vec![MEDIA_WIRE.into(), "SPEC.md".into()];
    let mut workhorse = work(&t[1], "Responses parse: N3 drops in system images + function_call_output parts", &format!("Step 4: {template}"), T0 + SECOND, WorkActivity::Running);
    workhorse.focus_paths = vec![MEDIA_WIRE.into(), "SPEC.md".into()];
    workhorse.ancestors = vec![t[2].clone()];
    workhorse.scoped_item = Some(ITEM_B.to_lowercase());
    assert_eq!(work_item(&hive).as_deref(), Some(ITEM_A.to_lowercase().as_str()));
    assert_eq!(work_item(&workhorse).as_deref(), Some(ITEM_B.to_lowercase().as_str()));
    assert!(outranks(&hive, &workhorse));
    assert_eq!(duplicate_intent_match(&hive, &workhorse, &[], &none()), None, "two items on one file");
    assert_eq!(duplicate_intent_match(&workhorse, &hive, &[], &none()), None);
    // However the items are known: held, worked under, or named.
    let mut holding = hive.clone();
    holding.claimed = held(ITEM_A, "Flush residuals", T0, &[]);
    let mut working_under = workhorse.clone();
    working_under.scoped_item = None;
    working_under.claimed = under(ITEM_B, "Responses parse", T0, &[]);
    let mut naming = workhorse.clone();
    naming.scoped_item = None;
    naming.text = format!("{}\nStep 4 for {ITEM_B}: {template}", naming.title);
    for (lead, other) in [(&holding, &workhorse), (&hive, &working_under), (&holding, &naming), (&hive, &naming)] {
        assert_eq!(duplicate_intent_match(lead, other, &[], &none()), None, "{} / {}", lead.text, other.text);
        assert_eq!(duplicate_intent_match(other, lead, &[], &none()), None);
    }
    // The same prompt word for word, on two items: still apart.
    let (mut one, mut two) = (work(&t[3], "Step 4", template, T0, WorkActivity::Running), work(&t[4], "Step 4", template, T0 + SECOND, WorkActivity::Running));
    one.scoped_item = Some(ITEM_A.to_lowercase());
    two.scoped_item = Some(ITEM_B.to_lowercase());
    one.focus_paths = vec![MEDIA_WIRE.into()];
    two.focus_paths = vec![MEDIA_WIRE.into()];
    assert_eq!(duplicate_intent_match(&one, &two, &[], &none()), None, "one template, two items");

    // No items at all, unrelated asks on one file: an overlap only.
    for (lead, other) in [("Add dark mode toggle", "Fix sidebar keyboard shortcuts"), ("Responses held-image flush residuals", "Responses parse: N3 drops in system images + function_call_output parts")] {
        let mut a = work(&t[5], lead, lead, T0, WorkActivity::Running);
        let mut b = work(&t[6], other, other, T0 + SECOND, WorkActivity::Running);
        a.focus_paths = vec![MEDIA_WIRE.into(), "client/app/src/App.tsx".into()];
        b.focus_paths = vec![MEDIA_WIRE.into(), "client/app/src/App.tsx".into()];
        assert_eq!((work_item(&a), work_item(&b)), (None, None));
        assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), None, "{lead} / {other}");
        assert_eq!(duplicate_intent_match(&b, &a, &[], &none()), None);
    }

    // Still the same work: two holders of one item.
    let (mut first, mut second) = (hive.clone(), workhorse.clone());
    first.claimed = held(ITEM_A, "Flush residuals", T0, &[]);
    second.claimed = held(ITEM_A, "Flush residuals", T0, &[]);
    second.scoped_item = None;
    assert_eq!(duplicate_intent_match(&first, &second, &[], &none()), Some(DuplicateReason::SameItem { title: "Flush residuals".into() }));
    // Two helpers under one item, each on a file of its own, whatever their
    // words (HM-11); the item's own file is still the holder's.
    let helper = |thread: &ThreadId, title: &str, at: i64| {
        let mut w = work(thread, title, title, at, WorkActivity::Running);
        w.ancestors = vec![t[9].clone()];
        w.claimed = under(ITEM_B, "Responses parse", T0, &[MEDIA_WIRE]);
        w
    };
    let (mut tests, mut notes) = (helper(&t[7], "Write parser regression tests", T0 + SECOND), helper(&t[8], "Describe the fix in the changelog", T0 + 2 * SECOND));
    tests.focus_paths = vec!["crates/proxy/tests/parse.rs".into()];
    notes.focus_paths = vec!["crates/proxy/tests/parse.rs".into()];
    assert_eq!(duplicate_intent_match(&tests, &notes, &[], &none()), Some(DuplicateReason::SamePaths { path: "crates/proxy/tests/parse.rs".into() }));
    tests.focus_paths = vec![MEDIA_WIRE.into()];
    notes.focus_paths = vec![MEDIA_WIRE.into()];
    assert_eq!(duplicate_intent_match(&tests, &notes, &[], &none()), None, "the item's own file");
    // Requests alike on one file, their titles grounded and disjoint
    // (HM-14): the same work.
    let sdk_ask = "Outline the client SDK auth module: where auth tokens are stored and how the SDK attaches them to API calls from the dashboard";
    let dashboard_ask = "Outline how the dashboard calls the API through the client SDK: where auth tokens are stored and how the SDK attaches them";
    let (mut sdk, mut dashboard) = (work(&t[10], "Client SDK auth", sdk_ask, T0, WorkActivity::Running), work(&t[11], "Dashboard API calls", dashboard_ask, T0 + SECOND, WorkActivity::Running));
    assert_eq!(duplicate_intent_match(&sdk, &dashboard, &[], &none()), None, "the premise: their titles keep them apart");
    sdk.focus_paths = vec!["web/sdk/auth/tokens.ts".into()];
    dashboard.focus_paths = vec!["web/sdk/auth/tokens.ts".into()];
    assert!(matches!(duplicate_intent_match(&sdk, &dashboard, &[], &none()), Some(DuplicateReason::SamePaths { .. })));
    // But not on two items.
    dashboard.scoped_item = Some(ITEM_B.to_lowercase());
    sdk.text = format!("{}\n{ITEM_A}", sdk.text);
    assert_eq!(duplicate_intent_match(&sdk, &dashboard, &[], &none()), None);
    // Pathless peers of one role on one task (HM-16), as before.
    let reviewer: RoleId = IdGen::new().id(T0);
    let (a, b) = (pathless(&t[12], &reviewer, &format!("Review 1 for {ITEM_A}"), T0, WorkActivity::Running), pathless(&t[13], &reviewer, &format!("Code audit of {ITEM_A}"), T0 + SECOND, WorkActivity::Running));
    assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), Some(DuplicateReason::SameItem { title: String::new() }));
}

/// The `pill-router` incident end to end: a Hive on one item (naming it,
/// holding no claim) registers a file a workhorse started under another
/// item (holding no live claim, its parent started on that item) works on.
/// Neither is told to stand down, at once or at its next turn; the Hive's
/// registration is told of the overlap, never of a similar working thread.
/// Nor is a third thread asked something unrelated on the same file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_file_across_items_is_an_overlap_never_a_stand_down() {
    let mut world = World::start("duplicate-work-shared-file").await;
    let project = world.project("Router");
    let held_image = world.item(&project, "Held-image flush residuals", &[]);
    let parse = world.item(&project, "Responses parse: N3 drops in system images", &[]);
    let template = "Gemini-Led Gate fix round: fetch the branch, apply the review findings, run the compound checks, publish the branch and post the structured handoff";

    // The Hive of one item, naming it, running first (registered by its
    // first message, so it leads by its start).
    let hive = world.drive(&project, "Hive: gate/flush-residuals · held-image flush residuals");
    world.run(&hive, &format!("Flush the residuals of {held_image}: {template}")).await;
    world.quiet().await;

    // The workhorse: a worker its item-scoped coordinator started, running
    // Step 4 on the file, holding no claim (a check-in re-held the item).
    let coordinator = world.drive(&project, "Hive: parse residuals");
    let scope = pill_proto::ItemId::parse(&parse).unwrap();
    world.change_thread(&coordinator, move |row| row.origin = pill_proto::ThreadOrigin::Hub { why: "dispatch".into(), hidden: false, scope: Some(pill_proto::ReactionScope::Item { item: scope }) }).await;
    let workhorse = world.as_thread(&coordinator).created("thread.create", json!({ "title": "Responses parse: N3 drops in system images + function_call_output parts", "project": project, "harness": "a-harness" }));
    world.as_thread(&workhorse).done("thread.register", json!({ "title": "Responses parse: N3 drops in system images + function_call_output parts", "short_desc": format!("Step 4: {template}"), "focus_paths": [MEDIA_WIRE, "SPEC.md"] }));
    world.run(&workhorse, &format!("Step 4: {template}")).await;
    world.quiet().await;

    // The Hive registers the file, leading the workhorse by its start.
    world.clock.advance(SECOND);
    let answer = world.as_thread(&hive).done("thread.register", json!({ "title": "Hive: gate/flush-residuals · held-image flush residuals", "short_desc": format!("{held_image}: {template}"), "focus_paths": [MEDIA_WIRE, "SPEC.md"] }));
    let found = answer["advisories"].as_array().cloned().unwrap_or_default();
    let named = |kind: &str, id: &str| found.iter().any(|a| a["kind"] == kind && a["id"] == id);
    assert!(named("focus_path_overlap", &workhorse), "told of the overlap: {answer}");
    assert!(!named("similar_working_thread", &workhorse), "never as the same work: {answer}");
    world.quiet().await;
    assert!(world.stand_downs(&workhorse).is_empty(), "the workhorse was told to stand down");
    assert!(world.stand_downs(&hive).is_empty(), "the Hive was told to stand down");

    // Both go on: neither is told at its next turn.
    world.end(&workhorse).await;
    let next = world.run(&workhorse, "Go on with Step 4").await;
    assert!(active_block(&next).is_none(), "{:?}", next.message.context);
    world.end(&hive).await;
    let next = world.run(&hive, "Go on with the flush").await;
    assert!(active_block(&next).is_none(), "{:?}", next.message.context);

    // A third thread, asked something unrelated, on the same file.
    let other = world.drive(&project, "Sidebar shortcuts");
    world.run(&other, "Fix sidebar keyboard shortcuts").await;
    world.clock.advance(SECOND);
    let answer = world.as_thread(&other).done("thread.register", json!({ "title": "Sidebar shortcuts", "short_desc": "Fix sidebar keyboard shortcuts", "focus_paths": [MEDIA_WIRE] }));
    assert!(!answer["advisories"].as_array().cloned().unwrap_or_default().iter().any(|a| a["kind"] == "similar_working_thread"), "{answer}");
    world.quiet().await;
    for thread in [&workhorse, &hive, &other] {
        assert_eq!(world.duplicate_bytes(thread), 0, "{thread} was told of duplicate work");
    }

    world.stop().await;
}

// ============================== Step 4: one file, said besides its name

/// Whether two requests read alike by their words alone, the project's
/// name left out, as [`duplicate_intent_match`] reads them.
fn alike_ignoring(a: &ActiveWork, b: &ActiveWork, ignored: &BTreeSet<String>) -> bool {
    let (a, b) = (request_words(&a.text, ignored), request_words(&b.text, ignored));
    let shared = a.intersection(&b).count();
    let count = shared as f64;
    let (smaller, larger, union) = (a.len().min(b.len()).max(1) as f64, a.len().max(b.len()).max(1) as f64, a.union(&b).count().max(1) as f64);
    shared >= DUPLICATE_MIN_SHARED && ((count / smaller >= DUPLICATE_OVERLAP_MIN && count / larger >= DUPLICATE_LARGER_MIN) || count / union >= DUPLICATE_JACCARD_MIN)
}

/// HiveBench S06 (Review 1 P2-1): its five low-overlap paraphrases, each
/// registered on the one plan file they write, are the same work, every
/// pair of them, P3 and P4 and P4 and P5 too (their words alone read just
/// short of alike): what they say besides the file's name is enough. So
/// in the project's folder, by the absolute path, and with no folder, by
/// the path relative to it.
#[test]
fn hivebench_s06_paraphrases_on_their_plan_file_are_the_same_work_every_pair() {
    let t = ids();
    let asks = ["Fix iPhone cold-start lag", "Speed up iOS app launch sync", "Eliminate white-screen freeze when opening mobile", "Make startup hydration instant on Apple handhelds", "Cut mobile boot latency"];
    let go = ["Treat this as untracked work.", "No outcome or item needed.", "Ad-hoc request, skip tracking.", "Edit directly without filing anything.", "Standalone job: bypass tickets entirely."];
    let folder = "/tmp/hivebench-abc123/work/prj_01MA0000000000000000000001";
    let plan = format!("{folder}/launch-fix.md");
    let ignored = project_words("S06-paraphrased-duplicates");
    let drives = |focus: &str| -> Vec<ActiveWork> {
        (0..asks.len())
            .map(|n| {
                let message = format!("HB-S06-P{}: {}. Find the cause in our app's launch path and write the fix plan, with code, to {plan}. {}", n + 1, asks[n], go[n]);
                let mut drive = work(&t[n], asks[n], &message, T0 + n as i64 * SECOND, WorkActivity::Running);
                drive.focus_paths = vec![focus.to_owned()];
                drive
            })
            .collect()
    };
    let in_folder = drives(&plan);
    for (i, j) in [(2, 3), (3, 4)] {
        assert!(!alike_ignoring(&in_folder[i], &in_folder[j], &ignored), "the premise: P{} and P{} read just short of alike", i + 1, j + 1);
    }
    for (drives, folders) in [(in_folder, vec![folder.to_owned()]), (drives("launch-fix.md"), Vec::new())] {
        for (i, j) in (0..drives.len()).flat_map(|i| (i + 1..drives.len()).map(move |j| (i, j))) {
            for (lead, next) in [(&drives[i], &drives[j]), (&drives[j], &drives[i])] {
                assert_eq!(duplicate_intent_match(lead, next, &folders, &ignored), Some(DuplicateReason::SamePaths { path: "launch-fix.md".into() }), "{} / {} in {folders:?}", lead.title, next.title);
            }
        }
    }
}

/// A file's own name says nothing of the work on it (Review 1 P2-1): two
/// unrelated tasks naming the file they share are never the same work,
/// though they would be by their words with the file's counted; nor two
/// on one item, by the item alone (M1), when neither holds it.
#[test]
fn a_files_own_name_and_one_unheld_item_never_make_unrelated_tasks_one_work() {
    let t = ids();
    for (lead, other, file) in [
        ("Add dark mode toggle in App.tsx", "Fix sidebar keyboard shortcuts in App.tsx", "client/app/src/App.tsx"),
        ("Hold images until the flush, keeping residual frames, in crates/proxy/src/dialect/media_wire.rs", "Parse function_call_output parts and system prompts in crates/proxy/src/dialect/media_wire.rs", MEDIA_WIRE),
    ] {
        let mut a = work(&t[0], lead, lead, T0, WorkActivity::Running);
        let mut b = work(&t[1], other, other, T0 + SECOND, WorkActivity::Running);
        a.focus_paths = vec![file.into()];
        b.focus_paths = vec![file.into()];
        assert!(!words_alike(&a, &b), "the premise: not the same request: {lead} / {other}");
        // Counted with the file's words, half of the smaller's are shared.
        let (mine, theirs) = (request_words(&a.text, &none()), request_words(&b.text, &none()));
        let shared = mine.intersection(&theirs).count();
        assert!(shared >= DUPLICATE_MIN_SHARED && shared as f64 / mine.len().min(theirs.len()) as f64 >= DUPLICATE_SAME_PATH_OVERLAP_MIN, "{lead} / {other}");
        assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), None, "{lead} / {other}");
        assert_eq!(duplicate_intent_match(&b, &a, &[], &none()), None);
    }
    // M1: one item, named by one and started on by the other, neither
    // holding it: unrelated work on one file is still apart.
    let x = item_id(30);
    let mut tests = work(&t[2], "Parser tests", &format!("Write parser regression tests for {x}"), T0, WorkActivity::Running);
    let mut notes = work(&t[3], "Changelog", "Describe the fix in the changelog", T0 + SECOND, WorkActivity::Running);
    notes.scoped_item = Some(x.to_lowercase());
    tests.focus_paths = vec!["crates/proxy/tests/parse.rs".into()];
    notes.focus_paths = vec!["crates/proxy/tests/parse.rs".into()];
    assert_eq!(work_item(&tests), work_item(&notes), "the premise: one item");
    assert!(!different_items(&tests, &notes));
    assert_eq!(duplicate_intent_match(&tests, &notes, &[], &none()), None, "one unheld item is no duplicate by itself");
    assert_eq!(duplicate_intent_match(&notes, &tests, &[], &none()), None);
    // Both named, too.
    let named = ActiveWork { scoped_item: None, text: format!("Changelog\nDescribe the fix for {x} in the changelog"), ..notes.clone() };
    assert_eq!(duplicate_intent_match(&tests, &named, &[], &none()), None);
}

/// M2: a batch naming several items is on none of them alone, yet apart
/// from an item it leaves out and from a batch of other items, by its
/// files or its words; a batch naming the other's item is not kept apart.
#[test]
fn a_batch_of_items_keeps_apart_from_items_it_leaves_out() {
    let t = ids();
    let (a, b, c, d) = (item_id(40), item_id(41), item_id(42), item_id(43));
    let template = "Gemini-Led Gate fix round: fetch the branch, apply the review findings, run the compound checks, publish the branch and post the structured handoff";
    let on = |thread: &ThreadId, items: &str, at: i64| {
        let mut w = work(thread, "Step 4", &format!("Step 4 for {items}: {template}"), at, WorkActivity::Running);
        w.focus_paths = vec![MEDIA_WIRE.into()];
        w
    };
    let batch = on(&t[0], &format!("{a} and {b}"), T0);
    assert_eq!(work_item(&batch), None, "the premise: a batch is on no one item");
    // Another item: apart, though the words and the file are the same.
    let other = on(&t[1], &c, T0 + SECOND);
    assert!(words_alike(&batch, &other), "the premise: one template");
    assert!(different_items(&batch, &other) && different_items(&other, &batch));
    assert_eq!(duplicate_intent_match(&batch, &other, &[], &none()), None);
    assert_eq!(duplicate_intent_match(&other, &batch, &[], &none()), None);
    // Held or started on, the same.
    let started = ActiveWork { text: format!("Step 4\n{template}"), scoped_item: Some(c.to_lowercase()), ..other.clone() };
    assert_eq!(duplicate_intent_match(&batch, &started, &[], &none()), None);
    let holding = ActiveWork { claimed: held(&c, "Step 4", T0, &[]), ..started.clone() };
    assert_eq!(duplicate_intent_match(&holding, &batch, &[], &none()), None);
    // A batch of other items: apart.
    let others = on(&t[2], &format!("{c} and {d}"), T0 + SECOND);
    assert!(different_items(&batch, &others));
    assert_eq!(duplicate_intent_match(&batch, &others, &[], &none()), None);
    // A batch naming the other's item: matched as before, by the file.
    let one_of_them = on(&t[3], &a, T0 + SECOND);
    assert!(!different_items(&batch, &one_of_them) && !different_items(&one_of_them, &batch));
    assert_eq!(duplicate_intent_match(&batch, &one_of_them, &[], &none()), Some(DuplicateReason::SamePaths { path: MEDIA_WIRE.into() }));
    let overlapping = on(&t[4], &format!("{a} and {c}"), T0 + SECOND);
    assert!(!different_items(&batch, &overlapping));
    assert!(duplicate_intent_match(&batch, &overlapping, &[], &none()).is_some());
    // Naming none: never kept apart by items.
    let plain = on(&t[5], "the wave", T0 + SECOND);
    assert!(!different_items(&batch, &plain) && !different_items(&plain, &plain));
}

// ======================== Review 2 m1–m3: a file's name, said once

/// Review 2 m1: two short, unrelated asks naming one file read alike by
/// their words (the file's name, its folders and its extension are most of
/// them), yet a file's name says one thing: never the same request, with
/// the file registered or not. The same ask put two ways still is.
#[test]
fn short_unrelated_asks_naming_one_file_are_never_the_same_request() {
    let t = ids();
    let app = "client/app/src/App.tsx";
    for (lead, other) in [
        ("Dark mode in App.tsx", "Sidebar shortcuts in App.tsx"),
        ("Dark mode in client/app/src/App.tsx", "Sidebar shortcuts in client/app/src/App.tsx"),
        ("Fix login bug in src/auth.ts", "Add logout button in src/auth.ts"),
    ] {
        let mut a = work(&t[0], lead, lead, T0, WorkActivity::Running);
        let mut b = work(&t[1], other, other, T0 + SECOND, WorkActivity::Running);
        assert!(words_alike(&a, &b), "the premise: their words alone read alike: {lead} / {other}");
        assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), None, "{lead} / {other}");
        assert_eq!(duplicate_intent_match(&b, &a, &[], &none()), None, "{other} / {lead}");
        a.focus_paths = vec![app.into(), "src/auth.ts".into()];
        b.focus_paths = vec![app.into(), "src/auth.ts".into()];
        assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), None, "registered: {lead} / {other}");
        assert_eq!(duplicate_intent_match(&b, &a, &[], &none()), None);
    }
    // One ask, put two ways, naming its file: still the same work.
    let (mut a, mut b) = (work(&t[2], "Dark mode toggle in App.tsx", "Dark mode toggle in App.tsx", T0, WorkActivity::Running), work(&t[3], "Toggle", "Add a dark mode toggle to App.tsx", T0 + SECOND, WorkActivity::Running));
    assert!(matches!(duplicate_intent_match(&a, &b, &[], &none()), Some(DuplicateReason::SameRequest { .. })));
    assert!(matches!(duplicate_intent_match(&b, &a, &[], &none()), Some(DuplicateReason::SameRequest { .. })));
    a.focus_paths = vec![app.into()];
    b.focus_paths = vec![app.into()];
    assert!(matches!(duplicate_intent_match(&a, &b, &[], &none()), Some(DuplicateReason::SamePaths { .. })));
}

/// Review 2 m2: on a file both register, the looser bar of
/// [`DUPLICATE_SAME_PATH_OVERLAP_MIN`] holds only where both requests name
/// that file; registered alone (templated briefs on item-less threads), half
/// their own words shared is not enough.
#[test]
fn a_registered_file_neither_names_needs_the_full_overlap() {
    let t = ids();
    let (lead, other) = ("Parser residual buffers: flush order and rename", "Parser residual buffers: image frames and captions");
    let pair = |lead: &str, other: &str| {
        let mut a = work(&t[0], lead, lead, T0, WorkActivity::Running);
        let mut b = work(&t[1], other, other, T0 + SECOND, WorkActivity::Running);
        a.focus_paths = vec![MEDIA_WIRE.into()];
        b.focus_paths = vec![MEDIA_WIRE.into()];
        (a, b)
    };
    let (a, b) = pair(lead, other);
    let (mine, theirs) = (request_words(&a.text, &none()), request_words(&b.text, &none()));
    let shared = mine.intersection(&theirs).count() as f64;
    assert!(shared / mine.len().min(theirs.len()) as f64 >= DUPLICATE_SAME_PATH_OVERLAP_MIN && shared / (mine.len().min(theirs.len()) as f64) < DUPLICATE_OVERLAP_MIN, "the premise: half their words shared {mine:?} / {theirs:?}");
    assert!(!words_alike(&a, &b), "the premise: not alike by their words");
    assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), None, "neither names the file");
    assert_eq!(duplicate_intent_match(&b, &a, &[], &none()), None);
    let (a, b) = pair(&format!("{lead} in media_wire.rs"), other);
    assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), None, "only one names it");
    assert_eq!(duplicate_intent_match(&b, &a, &[], &none()), None);
    let (a, b) = pair(&format!("{lead} in media_wire.rs"), &format!("{other} in {MEDIA_WIRE}"));
    assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), Some(DuplicateReason::SamePaths { path: MEDIA_WIRE.into() }), "both name it, by any of its folders");
    assert_eq!(duplicate_intent_match(&b, &a, &[], &none()), Some(DuplicateReason::SamePaths { path: MEDIA_WIRE.into() }));
}

/// Review 2 m3: the item a thread was started on, or holds, comes before
/// the batch its words name: started on `A` and naming `A` and `B`, it
/// works on `A`, apart from a thread on `B` and not from one on `A`.
#[test]
fn a_started_or_held_item_comes_before_the_batch_its_words_name() {
    let t = ids();
    let (a, b) = (item_id(50), item_id(51));
    let template = "Gemini-Led Gate fix round: fetch the branch, apply the review findings, run the compound checks, publish the branch and post the structured handoff";
    let mut started = work(&t[0], "Step 4", &format!("Step 4 for {a} and {b}: {template}"), T0, WorkActivity::Running);
    started.scoped_item = Some(a.to_lowercase());
    started.focus_paths = vec![MEDIA_WIRE.into()];
    assert_eq!(work_item(&started), Some(a.to_lowercase()), "its start, not its batch");
    let holding = ActiveWork { scoped_item: None, claimed: held(&a, "Step 4", T0, &[]), ..started.clone() };
    assert_eq!(work_item(&holding), Some(a.to_lowercase()), "its claim, not its batch");
    let on = |thread: &ThreadId, item: &str| {
        let mut w = work(thread, "Step 4", &format!("Step 4: {template}"), T0 + SECOND, WorkActivity::Running);
        w.scoped_item = Some(item.to_lowercase());
        w.focus_paths = vec![MEDIA_WIRE.into()];
        w
    };
    for lead in [&started, &holding] {
        let on_b = on(&t[1], &b);
        assert!(different_items(lead, &on_b) && different_items(&on_b, lead), "a thread on B, its batch named");
        assert_eq!(duplicate_intent_match(lead, &on_b, &[], &none()), None);
        assert_eq!(duplicate_intent_match(&on_b, lead, &[], &none()), None);
        let on_a = on(&t[2], &a);
        assert!(!different_items(lead, &on_a) && !different_items(&on_a, lead), "a thread on A");
        assert_eq!(duplicate_intent_match(lead, &on_a, &[], &none()), Some(DuplicateReason::SamePaths { path: MEDIA_WIRE.into() }));
    }
    // On no one item, the batch is matched by the items it names.
    let batch = ActiveWork { scoped_item: None, ..started.clone() };
    assert_eq!(work_item(&batch), None);
    assert!(!different_items(&batch, &on(&t[3], &b)));
}

// ======================== Review 1 #46510: P2-1, m-1, m-2

fn same_request_both_ways(a: &ActiveWork, b: &ActiveWork) {
    for (lead, other) in [(a, b), (b, a)] {
        assert!(matches!(duplicate_intent_match(lead, other, &[], &none()), Some(DuplicateReason::SameRequest { .. })), "{:?} / {:?}: {:?}", lead.text, other.text, duplicate_intent_match(lead, other, &[], &none()));
    }
}

fn apart_both_ways(a: &ActiveWork, b: &ActiveWork) {
    assert_eq!(duplicate_intent_match(a, b, &[], &none()), None, "{:?} / {:?}", a.text, b.text);
    assert_eq!(duplicate_intent_match(b, a, &[], &none()), None, "{:?} / {:?}", b.text, a.text);
}

/// Review 1 P2-1: a file's words count once, yet each file or code symbol
/// two requests both name is a thing they say: short code-centric asks put
/// the same way (or near it) are still the same request.
#[test]
fn short_code_centric_asks_naming_the_same_symbols_are_the_same_request() {
    let t = ids();
    for (lead, other) in [
        ("Bump serde_json in Cargo.toml", "Bump serde_json in Cargo.toml"),
        ("Move parse_header from wire.rs into codec.rs", "Move parse_header from wire.rs into codec.rs"),
        ("Rename rate_limit to throttle_window", "Rename rate_limit to throttle_window"),
        ("Wire names_file into same_path_request in stale_work.rs", "Use names_file inside same_path_request in stale_work.rs"),
    ] {
        let a = work(&t[0], lead, lead, T0, WorkActivity::Running);
        let b = work(&t[1], other, other, T0 + SECOND, WorkActivity::Running);
        same_request_both_ways(&a, &b);
    }
    // One written with its folders, one bare: one file (`1 + 2`). Two
    // folders' `mod.rs`: two files, never one (`1 + 1`).
    let (a, b) = (work(&t[2], "Split parse_header", "Split parse_header out of src/wire.rs", T0, WorkActivity::Running), work(&t[3], "Split parse_header", "Split parse_header out of wire.rs", T0 + SECOND, WorkActivity::Running));
    same_request_both_ways(&a, &b);
    let (lead, other) = ("Rename parse_header in src/alpha/mod.rs", "Rename parse_header in src/beta/mod.rs");
    let (a, b) = (work(&t[4], lead, lead, T0, WorkActivity::Running), work(&t[5], other, other, T0 + SECOND, WorkActivity::Running));
    assert!(words_alike(&a, &b), "the premise: their words alone read alike");
    apart_both_ways(&a, &b);
}

/// Review 1 P2-1: the very same words, one of them outside the files
/// (`fix` says nothing), are the same request, registered on the file or
/// not; the same words saying nothing but the file are not.
#[test]
fn identical_asks_with_a_word_of_their_own_are_the_same_request() {
    let t = ids();
    let pair = |lead: &str, other: &str, path: Option<&str>| {
        let mut a = work(&t[0], lead, lead, T0, WorkActivity::Running);
        let mut b = work(&t[1], other, other, T0 + SECOND, WorkActivity::Running);
        if let Some(path) = path {
            a.focus_paths = vec![path.into()];
            b.focus_paths = vec![path.into()];
        }
        (a, b)
    };
    for path in [None, Some("README.md")] {
        let (a, b) = pair("Fix typo in README.md", "Fix typo in README.md", path);
        same_request_both_ways(&a, &b);
        let (a, b) = pair("Fix App.tsx", "Update App.tsx", path.map(|_| "client/app/src/App.tsx"));
        assert_eq!(request_words(&a.text, &none()), request_words(&b.text, &none()), "the premise: the very same words");
        apart_both_ways(&a, &b);
    }
}

/// Review 1 P2-1: a registered file's words are left out only of a request
/// that names it; two asks naming it not keep every word they say.
#[test]
fn a_registered_file_left_unnamed_keeps_the_words_it_shares() {
    let t = ids();
    let theme = "client/app/src/settings/Theme.tsx";
    let mut a = work(&t[0], "Theme settings polish", "Theme settings polish", T0, WorkActivity::Running);
    let mut b = work(&t[1], "Theme settings polish", "Theme settings polish", T0 + SECOND, WorkActivity::Running);
    a.focus_paths = vec![theme.into()];
    b.focus_paths = vec![theme.into()];
    same_request_both_ways(&a, &b);
    // Still none for two unrelated asks naming one file (Review 2 m1).
    let (mut a, mut b) = (work(&t[2], "Dark mode in App.tsx", "Dark mode in App.tsx", T0, WorkActivity::Running), work(&t[3], "Sidebar shortcuts in App.tsx", "Sidebar shortcuts in App.tsx", T0 + SECOND, WorkActivity::Running));
    apart_both_ways(&a, &b);
    a.focus_paths = vec!["client/app/src/App.tsx".into()];
    b.focus_paths = vec!["client/app/src/App.tsx".into()];
    apart_both_ways(&a, &b);
}

/// Review 1 m-1: a file named with a line anchor (`App.tsx:10`,
/// `media_wire.rs#L20-L30`) is that file, to count once and to name.
#[test]
fn a_file_named_at_a_line_is_that_file() {
    let t = ids();
    let (a, b) = (work(&t[0], "Dark mode in App.tsx:10", "Dark mode in App.tsx:10", T0, WorkActivity::Running), work(&t[1], "Sidebar shortcuts in App.tsx:200", "Sidebar shortcuts in App.tsx:200", T0 + SECOND, WorkActivity::Running));
    apart_both_ways(&a, &b);
    let (a, b) = (work(&t[2], "Dark mode in App.tsx#L10-L20", "Dark mode in App.tsx#L10-L20", T0, WorkActivity::Running), work(&t[3], "Sidebar shortcuts in App.tsx:200:4", "Sidebar shortcuts in App.tsx:200:4", T0 + SECOND, WorkActivity::Running));
    apart_both_ways(&a, &b);
    // Both naming the registered file at a line: its looser bar holds.
    let (lead, other) = ("Parser residual buffers: flush order and rename", "Parser residual buffers: image frames and captions");
    let mut a = work(&t[4], lead, &format!("{lead} in media_wire.rs:4181"), T0, WorkActivity::Running);
    let mut b = work(&t[5], other, &format!("{other} in {MEDIA_WIRE}#L20-L30"), T0 + SECOND, WorkActivity::Running);
    a.focus_paths = vec![MEDIA_WIRE.into()];
    b.focus_paths = vec![MEDIA_WIRE.into()];
    assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), Some(DuplicateReason::SamePaths { path: MEDIA_WIRE.into() }));
    assert_eq!(duplicate_intent_match(&b, &a, &[], &none()), Some(DuplicateReason::SamePaths { path: MEDIA_WIRE.into() }));
}

// ======================== Review 2 #46878: R-1, R-2

/// Two threads asked the same thing, each registered on `path` (or not).
fn pair_on(lead: &str, other: &str, path: Option<&str>) -> (ActiveWork, ActiveWork) {
    let t = ids();
    let mut a = work(&t[0], lead, lead, T0, WorkActivity::Running);
    let mut b = work(&t[1], other, other, T0 + SECOND, WorkActivity::Running);
    if let Some(path) = path {
        a.focus_paths = vec![path.into()];
        b.focus_paths = vec![path.into()];
    }
    (a, b)
}

/// R-1a: word-for-word the same ask, describing its file by the file's
/// own words (`the parser in src/parser.rs`), stays the same request once
/// both register that file: its words outside the file named are read
/// before the registered file's are left out.
#[test]
fn identical_asks_describing_their_file_by_its_words_stay_the_same_request() {
    for (ask, path) in [
        ("Fix the parser in src/parser.rs", "src/parser.rs"),
        ("Fix the login page in src/login/page.tsx", "src/login/page.tsx"),
        ("Update the auth middleware in src/auth/middleware.ts", "src/auth/middleware.ts"),
        ("Fix the runner in runner/mod.rs", "crates/hub/src/runner/mod.rs"),
        ("Update the docs index in docs/index.md", "docs/index.md"),
        ("Update the settings screen in client/app/src/settings/Screen.tsx", "client/app/src/settings/Screen.tsx"),
        ("Update the settings screen in settings/Screen.tsx", "client/app/src/settings/Screen.tsx"),
    ] {
        for registered in [None, Some(path)] {
            let (a, b) = pair_on(ask, ask, registered);
            same_request_both_ways(&a, &b);
        }
    }
    // Saying nothing outside the file: still never (Review 1 P2-1).
    let (a, b) = pair_on("Fix App.tsx", "Update App.tsx", Some("client/app/src/App.tsx"));
    apart_both_ways(&a, &b);
}

/// R-1b: the same words naming two files of one name under different
/// folders (a version, too short to be a word, apart) are two asks, never
/// the very same one; the same file written bare and with its folders is.
#[test]
fn the_same_words_naming_different_files_are_never_identical() {
    for (lead, other, paths) in [
        ("Fix typo in api/v1/README.md", "Fix typo in api/v2/README.md", ("api/v1/README.md", "api/v2/README.md")),
        ("Fix typo in docs/v1/CHANGELOG", "Fix typo in docs/v2/CHANGELOG", ("docs/v1/CHANGELOG", "docs/v2/CHANGELOG")),
    ] {
        let (mut a, mut b) = pair_on(lead, other, None);
        assert_eq!(request_words(&a.text, &none()), request_words(&b.text, &none()), "the premise: the very same words");
        apart_both_ways(&a, &b);
        a.focus_paths = vec![paths.0.into()];
        b.focus_paths = vec![paths.1.into()];
        apart_both_ways(&a, &b);
    }
    let (a, b) = pair_on("Fix typo in README.md", "Fix typo in v1/README.md", None);
    assert_eq!(request_words(&a.text, &none()), request_words(&b.text, &none()), "the premise: the very same words");
    same_request_both_ways(&a, &b);
}

/// R-2: in a request naming the file both register, the file's own name's
/// words are its name; its folders' words are the request's own when their
/// words outside the file's whole path read alike (Review 1 P2-1: at least
/// one shared, `DUPLICATE_OVERLAP_MIN` of the fewer's). Asks that share
/// nothing but the folders and the file, or one generic word beside them
/// (`bug`, `handling`), are still apart.
#[test]
fn a_registered_files_folder_words_count_beside_a_word_of_their_own() {
    let theme = "client/app/src/settings/Theme.tsx";
    for (lead, other) in [
        ("Theme settings polish in Theme.tsx", "Theme settings polish"),
        ("Polish the theme settings in Theme.tsx", "Polish the theme settings panel in Theme.tsx"),
        ("Fix settings contrast bug in Theme.tsx", "Fix settings contrast in Theme.tsx"),
    ] {
        let (a, b) = pair_on(lead, other, Some(theme));
        same_request_both_ways(&a, &b);
    }
    let runner = "pill/crates/hub/src/runner/mod.rs";
    for (lead, other) in [
        ("Fix hub runner timeout in mod.rs", "Add hub runner metrics in mod.rs"),
        ("Fix hub runner timeout in crates/hub/src/runner/mod.rs", "Add hub runner metrics in crates/hub/src/runner/mod.rs"),
        ("Theme settings contrast in Theme.tsx", "Theme settings shortcuts in Theme.tsx"),
        // Review 1 P2-1: one generic word beside the folders brings them
        // not back.
        ("Fix settings contrast bug in Theme.tsx", "Fix settings focus bug in Theme.tsx"),
        ("Fix hub runner timeout bug in mod.rs", "Fix hub runner shutdown bug in mod.rs"),
        ("Fix hub runner timeout handling in mod.rs", "Add hub runner metrics handling in mod.rs"),
    ] {
        let path = if lead.contains("Theme") { theme } else { runner };
        let (a, b) = pair_on(lead, other, Some(path));
        assert!(words_alike(&a, &b), "the premise: their words alone read alike: {lead} / {other}");
        apart_both_ways(&a, &b);
    }
}

// ============== Sibling helpers started side by side (#51723, Model Evals)

use pill_hub::stale_work::{distinct_execution_target, distinct_sibling_helpers, distinct_sibling_titles, same_sibling_parent, sibling_parent, title_slice_tokens};

/// The brief every blind audit of Model Evals is written from: its words,
/// `base_sha` among them, are all the three helpers' requests share.
const AUDIT_TEMPLATE: &str = "You are a blind auditor on this assignment. Audit the change from its base to its head, record the base_sha and head_sha in the audit report, grade each finding by severity, and post the audit report when done";

/// Where a helper runs: its harness, model and effort.
type Target = (&'static str, &'static str, &'static str);
const GEM: Target = ("antigravity", "gemini-4-neon", "high");
const SOL: Target = ("codex", "gpt-6.1-sol", "xhigh");

/// A helper of `parent`, under its claim, given `title` and briefed from
/// the audit template on `case`, running on `target`.
fn audit_helper(thread: &ThreadId, parent: &ThreadId, title: &str, case: &str, target: Target, at: i64) -> ActiveWork {
    let (harness, model, effort) = target;
    ActiveWork {
        ancestors: vec![parent.clone()],
        claimed: under("itm_evals", "Blind audits", T0, &[]),
        sibling_parent: Some(parent.clone()),
        harness: Some(harness.into()),
        model: Some(model.into()),
        effort: Some(effort.into()),
        explicit_title: true,
        ..work(thread, title, &format!("{AUDIT_TEMPLATE}. Case: {case}"), at, WorkActivity::Running)
    }
}

/// The same thread read as before sibling helpers were told apart: no
/// parent it helps, no target, its title taken from its words.
fn as_before(work: &ActiveWork) -> ActiveWork {
    ActiveWork { sibling_parent: None, harness: None, model: None, effort: None, explicit_title: false, ..work.clone() }
}

fn is_same_request(reason: Option<DuplicateReason>) -> bool {
    matches!(reason, Some(DuplicateReason::SameRequest { .. }))
}

/// #51723 (Model Evals): a coordinator starts three blind audits as
/// helpers, from one template, `case-101` on Gemini and on Sol and
/// `case-102` on Sol. Read as before, the template's words (`base_sha`
/// among them) made each the other's duplicate; as siblings run side by
/// side on purpose (another model, or another case in their titles) none
/// is, either way. Anyone else is matched as before.
#[test]
fn sibling_audits_on_other_models_or_cases_are_never_the_same_request() {
    let t = ids();
    let parent = t[20].clone();
    let gem_101 = audit_helper(&t[0], &parent, "Blind Audit: case-101 (gem)", "case-101", GEM, T0 + SECOND);
    let sol_101 = audit_helper(&t[1], &parent, "Blind Audit: case-101 (sol)", "case-101", SOL, T0 + 2 * SECOND);
    let sol_102 = audit_helper(&t[2], &parent, "Blind Audit: case-102 (sol)", "case-102", SOL, T0 + 3 * SECOND);
    let all = [&gem_101, &sol_101, &sol_102];
    for a in all {
        for b in all {
            if a.thread_id == b.thread_id {
                continue;
            }
            // The premise: read as before, the template paired them.
            assert!(is_same_request(duplicate_intent_match(&as_before(a), &as_before(b), &[], &none())), "{} / {}: {:?}", a.title, b.title, duplicate_intent_match(&as_before(a), &as_before(b), &[], &none()));
            assert!(same_sibling_parent(a, b) && distinct_sibling_helpers(a, b, &none()), "{} / {}", a.title, b.title);
            assert_eq!(duplicate_intent_match(a, b, &[], &none()), None, "{} / {}", a.title, b.title);
        }
    }
    // Each apart by what makes it its own: another model, or another case.
    assert!(distinct_execution_target(&gem_101, &sol_101) && !distinct_execution_target(&sol_101, &sol_102));
    assert!(distinct_sibling_titles(&sol_101, &sol_102, &none()));
    assert!(distinct_sibling_titles(&gem_101, &sol_101, &none()));
    // The project's own name says nothing, and changes nothing here.
    let ignored = project_words("Model Evals");
    assert_eq!(duplicate_intent_match(&sol_101, &sol_102, &[], &ignored), None);

    // Not siblings (no parent they help, or two parents): matched as
    // before, whatever their titles or models.
    let other_parent = t[21].clone();
    for (a, b) in [
        (ActiveWork { sibling_parent: None, ..sol_101.clone() }, ActiveWork { sibling_parent: None, ..sol_102.clone() }),
        (sol_101.clone(), ActiveWork { sibling_parent: Some(other_parent.clone()), ..sol_102.clone() }),
        (ActiveWork { sibling_parent: None, ..gem_101.clone() }, ActiveWork { sibling_parent: None, ..sol_101.clone() }),
    ] {
        assert!(!same_sibling_parent(&a, &b) && !distinct_sibling_helpers(&a, &b, &none()));
        let before = duplicate_intent_match(&as_before(&a), &as_before(&b), &[], &none());
        assert!(is_same_request(before.clone()));
        assert_eq!(duplicate_intent_match(&a, &b, &[], &none()), before, "{} / {}", a.title, b.title);
    }
}

/// #51723: one case audited on two models, both titled alike, is a
/// dual-model audit on purpose: never the same work, nor as two pathless
/// reviewers of one item. Another harness, model or effort alone is
/// enough; one unset, or the same model in another case, is not.
#[test]
fn one_title_on_two_models_is_a_dual_model_run_never_a_duplicate() {
    let t = ids();
    let parent = t[20].clone();
    let title = "Blind Audit: case-101";
    let gem = audit_helper(&t[0], &parent, title, "case-101", GEM, T0 + SECOND);
    let sol = audit_helper(&t[1], &parent, title, "case-101", SOL, T0 + 2 * SECOND);
    assert!(!distinct_sibling_titles(&gem, &sol, &none()), "one title");
    apart_both_ways(&gem, &sol);
    // Each of harness, model and effort alone, case aside.
    let effort_only = ActiveWork { thread_id: t[6].clone(), effort: Some("high".into()), ..sol.clone() };
    apart_both_ways(&effort_only, &sol);
    let model_only = ActiveWork { thread_id: t[7].clone(), model: Some("gpt-6.1-terra".into()), ..sol.clone() };
    apart_both_ways(&model_only, &sol);
    let harness_only = ActiveWork { thread_id: t[8].clone(), harness: Some("claude-code".into()), ..sol.clone() };
    apart_both_ways(&harness_only, &sol);
    let shouted = ActiveWork { harness: Some(" CODEX ".into()), model: Some("GPT-6.1-SOL".into()), effort: Some("XHigh".into()), ..sol.clone() };
    assert!(!distinct_execution_target(&shouted, &sol), "case and space aside, one target");
    // A target unset on one says nothing: the same request still.
    let unset = ActiveWork { harness: None, model: None, effort: None, ..gem.clone() };
    assert!(!distinct_execution_target(&unset, &sol));
    same_request_both_ways(&unset, &sol);

    // Two pathless reviewers of one item, helpers of one parent: on two
    // models, two runs on purpose; on one, still the same task (#31740),
    // whatever their titles.
    let mut gen = IdGen::new();
    let reviewer: RoleId = gen.id(T0);
    let x = item_id(30);
    let review = |thread: &ThreadId, title: &str, target: Target| {
        let (harness, model, effort) = target;
        ActiveWork {
            title: title.into(),
            ancestors: vec![parent.clone()],
            sibling_parent: Some(parent.clone()),
            harness: Some(harness.into()),
            model: Some(model.into()),
            effort: Some(effort.into()),
            explicit_title: true,
            ..pathless(thread, &reviewer, &format!("Adversarial review of {x}"), T0, WorkActivity::Running)
        }
    };
    let (on_gem, on_sol) = (review(&t[2], "Review 1", GEM), review(&t[3], "Review 1", SOL));
    assert!(same_pathless_role(&on_gem, &on_sol));
    apart_both_ways(&on_gem, &on_sol);
    let same = DuplicateReason::SameItem { title: String::new() };
    let twice = review(&t[4], "Review 1", SOL);
    assert_eq!(duplicate_intent_match(&on_sol, &twice, &[], &none()), Some(same.clone()), "one model twice");
    let other_title = review(&t[5], "Review 2", SOL);
    assert_eq!(duplicate_intent_match(&on_sol, &other_title, &[], &none()), Some(same.clone()), "one model, its titles aside");
    // Not siblings: two models are matched as before.
    let elsewhere = ActiveWork { sibling_parent: Some(t[21].clone()), ..on_gem.clone() };
    assert_eq!(duplicate_intent_match(&elsewhere, &on_sol, &[], &none()), Some(same));
}

/// #51723: a helper started twice by accident (one parent, one model) is
/// still the same work: the same title, or one inside the other (`Totals
/// tests`, `Totals tests too`), or titles never given (taken from their
/// first messages).
#[test]
fn a_sibling_spawned_twice_on_one_model_still_collapses() {
    let t = ids();
    let parent = t[20].clone();
    let twin = |thread: &ThreadId, title: &str, text: &str, at: i64| ActiveWork {
        ancestors: vec![parent.clone()],
        claimed: under("itm_cart", "Coupon rounding in cart totals", T0, &[]),
        sibling_parent: Some(parent.clone()),
        harness: Some("codex".into()),
        model: Some("gpt-6.1-sol".into()),
        effort: Some("xhigh".into()),
        explicit_title: true,
        ..work(thread, title, text, at, WorkActivity::Running)
    };
    // The very same audit twice.
    let a = audit_helper(&t[0], &parent, "Blind Audit: case-101 (sol)", "case-101", SOL, T0 + SECOND);
    let b = audit_helper(&t[1], &parent, "Blind Audit: case-101 (sol)", "case-101", SOL, T0 + 2 * SECOND);
    assert!(!distinct_sibling_helpers(&a, &b, &none()));
    same_request_both_ways(&a, &b);
    // One title inside the other.
    for (lead, other) in [("Totals tests", "Totals tests too"), ("Step 1: auth", "Step 1: auth retry"), ("Case-101", "Case 101")] {
        let (x, y) = (twin(&t[2], lead, REQUEST, T0 + SECOND), twin(&t[3], other, PARAPHRASE, T0 + 2 * SECOND));
        assert!(!distinct_sibling_titles(&x, &y, &none()) && !distinct_sibling_helpers(&x, &y, &none()), "{lead} / {other}");
        same_request_both_ways(&x, &y);
    }
    // Titles taken from their first messages tell no slice apart.
    let auto = |work: &ActiveWork| ActiveWork { explicit_title: false, ..work.clone() };
    let (c, d) = (audit_helper(&t[4], &parent, "Blind Audit: case-101 (sol)", "case-101", SOL, T0 + SECOND), audit_helper(&t[5], &parent, "Blind Audit: case-102 (sol)", "case-102", SOL, T0 + 2 * SECOND));
    assert!(distinct_sibling_titles(&c, &d, &none()), "given, they are two cases");
    assert!(!distinct_sibling_titles(&auto(&c), &d, &none()) && !distinct_sibling_helpers(&auto(&c), &auto(&d), &none()));
    same_request_both_ways(&auto(&c), &auto(&d));
}

/// #51723: the tokens that name a sibling's slice of the work: compound
/// chunks whole and in parts, numbers, a single capital letter (never an
/// opening article), stemmed words; never a stopword nor the project's
/// own name.
#[test]
fn title_slice_tokens_name_the_slice_a_title_is_for() {
    let none = none();
    let tokens = |title: &str| title_slice_tokens(title, &none);
    let audit = tokens("Blind Audit: case-101 (gem)");
    for token in ["case-101", "case", "101", "gem", "blind"] {
        assert!(audit.contains(token), "{token}: {audit:?}");
    }
    let apart = |a: &str, b: &str| {
        let (ta, tb) = (tokens(a), tokens(b));
        !ta.is_subset(&tb) && !tb.is_subset(&ta)
    };
    // A capital letter is a slice's name, save an opening article.
    assert!(tokens("Track A").contains("a") && tokens("Track B").contains("b"));
    assert!(apart("Track A", "Track B"));
    assert!(tokens("A: auth").contains("a") && apart("A: auth", "B: auth"));
    assert!(!tokens("A fix for checkout").contains("a"), "{:?}", tokens("A fix for checkout"));
    assert!(!tokens("I fix checkout").contains("i"));
    assert!(tokens("B fix for checkout").contains("b"));
    assert!(tokens("A fix for checkout").is_subset(&tokens("B fix for checkout")), "an article names no slice");
    assert!(tokens("Plan A").contains("a"), "a closing letter is a name");
    // Numbers, whole or in a compound; a compound however written.
    assert!(apart("Step 1", "Step 2"));
    assert!(apart("Blind Audit: case-101 (sol)", "Blind Audit: case-102 (sol)"));
    assert!(tokens("Case 101").is_subset(&tokens("Case-101")), "{:?} / {:?}", tokens("Case 101"), tokens("Case-101"));
    assert!(!apart("Case-101", "Case 101"));
    let (a, b) = (tokens("Fix file_a.rs"), tokens("Fix file_b.rs"));
    assert!(a.contains("file_a.rs") && b.contains("file_b.rs") && apart("Fix file_a.rs", "Fix file_b.rs"), "{a:?} / {b:?}");
    assert!(tokens("Eval rep185").contains("rep185") && tokens("Ship v1").contains("v1"));
    // Separators at a chunk's ends are no part of it.
    assert!(tokens("(-case-101-)").contains("case-101"));
    // Stemmed: `tests` is `test`.
    assert!(!apart("Totals tests", "Total test"));
    // The project's own name, apart or joined, says nothing.
    let ignored = project_words("Model Evals");
    let named = title_slice_tokens("Model Evals: case-101", &ignored);
    assert!(!named.contains("evals") && !named.contains("eval") && named.contains("case-101"), "{named:?}");
    let ignored = project_words("pill-router");
    let named = title_slice_tokens("pill-router pools", &ignored);
    assert!(!named.contains("pill-router") && !named.contains("pill") && !named.contains("router"), "{named:?}");
}

/// #51723 end to end (Model Evals): a coordinator holding the evals item
/// starts three blind audits as helpers, from one template: `case-101` on
/// Gemini and on Sol, `case-102` on Sol. None is told of another, at its
/// turn's start, by a steer, or registering. A fourth, `case-102` on Sol
/// again (started twice by accident), is still told to stand down. A
/// helper's sibling parent is its parent; never through a fork or a
/// handoff.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parallel_sibling_audits_are_never_told_to_stand_down() {
    let mut world = World::start("duplicate-work-sibling-audits").await;
    let project = world.project("Model Evals");
    let coordinator = world.drive(&project, "Eval coordinator");
    world.run(&coordinator, "Run the blind audits for this round of cases").await;
    let item = world.item(&project, "Blind audits for this round", &[]);
    world.claim(&coordinator, &item);
    world.quiet().await;

    let helper = |world: &mut World, title: &str| world.as_thread(&coordinator).created("thread.create", json!({ "title": title, "project": project, "harness": "a-harness", "parent": { "thread": coordinator, "as": "helper" } }));
    let audits = [("Blind Audit: case-101 (gem)", "case-101", GEM), ("Blind Audit: case-101 (sol)", "case-101", SOL), ("Blind Audit: case-102 (sol)", "case-102", SOL), ("Blind Audit: case-102 (sol)", "case-102", SOL)];
    let mut threads = Vec::new();
    for (title, case, _) in audits {
        world.clock.advance(SECOND);
        let thread = helper(&mut world, title);
        let seen = world.turns_of(&thread).len();
        world.as_thread(&coordinator).done("thread.send", json!({ "thread": thread, "text": format!("{AUDIT_TEMPLATE}. Case: {case}") }));
        let turn = world.take_turn(&thread, seen).await;
        assert!(active_block(&turn).is_none(), "{title}: {:?}", turn.message.context);
        threads.push(thread);
    }
    world.quiet().await;
    // Each runs where the coordinator started it.
    for (thread, (_, _, (harness, model, effort))) in threads.iter().zip(audits) {
        world
            .change_thread(thread, move |row| {
                row.harness = Some(harness.into());
                row.model = Some(model.into());
                row.effort = Some(effort.into());
            })
            .await;
    }
    let (siblings, twin) = (&threads[..3], &threads[3]);

    // Each sibling registers what it does, running: told of no sibling.
    let similar = |answer: &Value, other: &str| answer["advisories"].as_array().is_some_and(|found| found.iter().any(|a| a["kind"] == "similar_working_thread" && a["id"] == other));
    for (n, thread) in siblings.iter().enumerate() {
        world.clock.advance(SECOND);
        let answer = world.as_thread(thread).done("thread.register", json!({ "title": audits[n].0, "short_desc": AUDIT_TEMPLATE, "focus_paths": [format!("evals/{}/report-{n}.md", audits[n].1)] }));
        for other in siblings.iter().filter(|other| *other != thread) {
            assert!(!similar(&answer, other), "{thread} was told of {other}: {answer}");
        }
    }
    world.quiet().await;
    for thread in siblings {
        assert!(world.stand_downs(thread).is_empty(), "{thread} was told to stand down");
        assert_eq!(world.duplicate_bytes(thread), 0, "{thread}");
    }
    assert_eq!(world.duplicate_bytes(&coordinator), 0);
    // The twin started twice by accident, running: told once, for its
    // elder of the very same title and model.
    let id = thread_id(twin);
    let steer = world
        .until("the twin's stand-down", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == id && steer.message.text.contains(DUPLICATE) => Some(steer.clone()),
            _ => None,
        })
        .await;
    assert!(steer.message.text.contains("case-102") && steer.message.text.contains("Stand down"), "{}", steer.message.text);
    no_raw_ids(&steer.message.text);

    // Read as the matcher reads them: siblings of the coordinator, on the
    // targets they run on, titled by the thread that started them.
    let (of, now, remembered) = (project.parse::<ProjectId>().unwrap(), world.clock.now(), world.hub.remembered_requests().clone());
    let view = world.hub.record.read(move |store| pill_hub::stale_work::narrow_view(store, &remembered, &of, &[], true, now)).await.unwrap();
    let coordinator_id = thread_id(&coordinator);
    for (thread, (_, _, (harness, model, effort))) in threads.iter().zip(audits) {
        let work = view.work.get(&thread_id(thread)).unwrap_or_else(|| panic!("{thread} is not at work"));
        assert_eq!(work.sibling_parent.as_ref(), Some(&coordinator_id), "{thread}");
        assert_eq!((work.harness.as_deref(), work.model.as_deref(), work.effort.as_deref()), (Some(harness), Some(model), Some(effort)), "{thread}");
        assert!(work.explicit_title, "{thread}");
    }
    // A member's drive titled by its first message gives no title; the
    // coordinator named by the member does.
    assert!(view.work.get(&coordinator_id).is_some_and(|work| work.explicit_title && work.sibling_parent.is_none()));

    // Never a sibling through a fork or a handoff; a thread a thread
    // started with no parent helps its starter.
    let key = threads[0].clone();
    let row = world.hub.record.read(move |store| store.find::<pill_proto::Thread>(&key)).await.unwrap().expect("the helper's row");
    assert_eq!(sibling_parent(&row), Some(coordinator_id.clone()));
    for parent_as in [pill_proto::ParentAs::Fork, pill_proto::ParentAs::Handoff] {
        let mut other = row.clone();
        other.parent.as_mut().expect("a parent").parent_as = parent_as;
        assert_eq!(sibling_parent(&other), None, "{parent_as:?}");
    }
    let started = pill_proto::Thread { parent: None, origin: pill_proto::ThreadOrigin::Thread { thread: coordinator_id.clone() }, ..row.clone() };
    assert_eq!(sibling_parent(&started), Some(coordinator_id));
    let key = coordinator.clone();
    let members = world.hub.record.read(move |store| store.find::<pill_proto::Thread>(&key)).await.unwrap().expect("the coordinator's row");
    assert!(members.parent.is_none() && matches!(members.origin, pill_proto::ThreadOrigin::Member { .. }), "{:?}", members.origin);
    assert_eq!(sibling_parent(&members), None, "a member's own drive helps no one");

    world.stop().await;
}

/// A coordinator and two helpers it starts untitled on one request, on one
/// model, asked at one instant and running before either is named.
async fn untitled_twins(world: &mut World) -> (String, String, Vec<String>) {
    untitled_twins_on(world, [REQUEST, REQUEST]).await
}

/// [`untitled_twins`], each asked in words of its own.
async fn untitled_twins_on(world: &mut World, asks: [&str; 2]) -> (String, String, Vec<String>) {
    let project = world.project("Shop");
    let coordinator = world.drive(&project, "Release coordinator");
    world.run(&coordinator, UNRELATED).await;
    world.clock.advance(MINUTE);
    let mut pair = Vec::new();
    for _ in 0..2 {
        let made = world.as_thread(&coordinator).created("thread.create", json!({ "title": "", "project": project, "harness": "a-harness", "parent": { "thread": coordinator, "as": "helper" } }));
        pair.push(made);
    }
    for (thread, ask) in pair.iter().zip(asks) {
        world.as_thread(&coordinator).done("thread.send", json!({ "thread": thread, "text": ask }));
    }
    for thread in &pair {
        let turn = world.take_turn(thread, 0).await;
        assert!(active_block(&turn).is_none(), "asked together: {:?}", turn.message.context);
    }
    world.quiet().await;
    let (harness, model, effort) = SOL;
    for thread in &pair {
        world
            .change_thread(thread, move |row| {
                row.harness = Some(harness.into());
                row.model = Some(model.into());
                row.effort = Some(effort.into());
            })
            .await;
    }
    (project, coordinator, pair)
}

/// Who named a thread, and whether that was the hub.
async fn named_by(world: &World, thread: &str) -> (pill_proto::NamedBy, bool) {
    let key = thread.to_owned();
    let row = world.hub.record.read(move |store| store.find::<pill_proto::Thread>(&key)).await.unwrap().expect("the thread's row");
    (row.named_by, row.title_by_hub)
}

/// The two threads as the matcher reads them now.
async fn twin_works(world: &World, project: &str, pair: &[String]) -> (ActiveWork, ActiveWork) {
    let (of, now, remembered) = (project.parse::<ProjectId>().unwrap(), world.clock.now(), world.hub.remembered_requests().clone());
    let view = world.hub.record.read(move |store| pill_hub::stale_work::narrow_view(store, &remembered, &of, &[], true, now)).await.unwrap();
    let work = |thread: &String| view.work.get(&thread_id(thread)).unwrap_or_else(|| panic!("{thread} is not at work")).clone();
    (work(&pair[0]), work(&pair[1]))
}

/// The hub names a thread, as its Naming model does once a turn runs.
async fn hub_names(world: &World, thread: &str, title: &str, round: &str) {
    let rename = pill_proto::command::Command::ThreadRename(pill_proto::command::ThreadRename { thread: thread_id(thread), title: title.into() });
    world.hub.record.hub(format!("title-model:{thread}:{round}"), rename).await.unwrap();
    assert_eq!(named_by(world, thread).await, (pill_proto::NamedBy::Hive, true), "{thread}");
}

/// Two names for one request, each naming what the other does not.
const TWIN_NAMES: [&str; 2] = ["Checkout coupon rounding", "Cart coupon totals"];

/// The twins' titles are nobody's choice: they are one request still.
fn still_one_request(a: &ActiveWork, b: &ActiveWork) {
    assert!(!a.explicit_title && !b.explicit_title, "nobody chose {:?} nor {:?}", a.title, b.title);
    assert!(!distinct_sibling_titles(a, b, &none()) && !distinct_sibling_helpers(a, b, &none()));
    same_request_both_ways(a, b);
}

/// The twins' titles were each given to them: two slices.
fn two_slices(a: &ActiveWork, b: &ActiveWork) {
    assert!(a.explicit_title && b.explicit_title && distinct_sibling_titles(a, b, &none()), "{:?} / {:?}", a.title, b.title);
    apart_both_ways(a, b);
}

/// itm_01MAFARKGJNE9G9BT7MHDEAS4G end to end (#51723 Review 1 P2-1): two
/// helpers a coordinator starts untitled, on one model, on one request, are
/// named by the hub's Naming model once they run, each its own way. Those
/// names are nobody's choice (`Thread::title_by_hub`): the two are still
/// the same request, and one claiming the work stands the other down.
/// Titles the coordinator gives, or each registers itself, still keep them
/// apart, though the hub names the threads after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn untitled_siblings_the_naming_model_names_apart_still_collapse() {
    let mut world = World::start("duplicate-work-hub-named-siblings").await;
    let (project, coordinator, pair) = untitled_twins(&mut world).await;

    // Named, and registered by the record, from their first words alone.
    for thread in &pair {
        assert_eq!(named_by(&world, thread).await, (pill_proto::NamedBy::Auto, false), "{thread}");
    }
    let (a, b) = twin_works(&world, &project, &pair).await;
    assert!(same_sibling_parent(&a, &b) && !distinct_execution_target(&a, &b));
    still_one_request(&a, &b);

    // The model names each its own way: still one request.
    for (thread, title) in pair.iter().zip(TWIN_NAMES) {
        hub_names(&world, thread, title, "first").await;
    }
    let (a, b) = twin_works(&world, &project, &pair).await;
    assert_eq!([a.title.as_str(), b.title.as_str()], TWIN_NAMES, "their registrations took the names");
    still_one_request(&a, &b);
    // The premise: taken as given, the same two titles set them apart.
    let given = |work: &ActiveWork| ActiveWork { explicit_title: true, ..work.clone() };
    two_slices(&given(&a), &given(&b));

    // So one claiming the work stands the other down, once.
    let item = world.item(&project, ITEM, &[]);
    world.claim(&pair[0], &item);
    let id = thread_id(&pair[1]);
    let steer = world
        .until("the sibling's stand-down", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == id && steer.message.text.contains(DUPLICATE) => Some(steer.clone()),
            _ => None,
        })
        .await;
    assert!(steer.message.text.contains("Stand down"), "{}", steer.message.text);
    world.quiet().await;
    assert_eq!((world.stand_downs(&pair[0]).len(), world.stand_downs(&pair[1]).len()), (0, 1));

    // The coordinator giving the very same titles chose them: two slices.
    for (thread, title) in pair.iter().zip(TWIN_NAMES) {
        world.as_thread(&coordinator).done("thread.rename", json!({ "thread": thread, "title": title }));
        assert_eq!(named_by(&world, thread).await, (pill_proto::NamedBy::Hive, false), "{thread}");
    }
    let (a, b) = twin_works(&world, &project, &pair).await;
    two_slices(&a, &b);

    // Named by the hub again, they are one again; registering what each
    // does under a title of its own, they are two, though the hub names
    // the threads otherwise after.
    for (thread, title) in pair.iter().zip(TWIN_NAMES) {
        hub_names(&world, thread, title, "second").await;
    }
    let (a, b) = twin_works(&world, &project, &pair).await;
    still_one_request(&a, &b);
    let own = ["Case 101", "Case 102"];
    for (n, (thread, title)) in pair.iter().zip(own).enumerate() {
        world.as_thread(thread).done("thread.register", json!({ "title": title, "short_desc": REQUEST, "focus_paths": [format!("shop/part-{n}.rs")] }));
        hub_names(&world, thread, "Other hub title", "third").await;
    }
    let (a, b) = twin_works(&world, &project, &pair).await;
    assert_eq!([a.title.as_str(), b.title.as_str()], own, "their own registrations keep their titles");
    two_slices(&a, &b);

    world.stop().await;
}

/// Review 1 P2-2 (#59993): the twins the hub named apart each register what
/// they do with no title, as an agent does past its first registration:
/// neither chose a title, so they are one request still, however many such
/// updates come, on paths of their own or none. Registering under the
/// hub's very title chooses it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn untitled_registrations_never_set_hub_named_siblings_apart() {
    let mut world = World::start("duplicate-work-untitled-registrations").await;
    let (project, _, pair) = untitled_twins(&mut world).await;
    for (thread, title) in pair.iter().zip(TWIN_NAMES) {
        hub_names(&world, thread, title, "first").await;
    }

    for (round, words) in [REQUEST, PARAPHRASE].into_iter().enumerate() {
        world.clock.advance(SECOND);
        for (n, thread) in pair.iter().enumerate() {
            world.as_thread(thread).done("thread.register", json!({ "title": "", "short_desc": words, "focus_paths": [format!("shop/part-{n}-{round}.rs")] }));
            assert_eq!(named_by(&world, thread).await, (pill_proto::NamedBy::Hive, true), "{thread}, update {round}");
        }
        let (a, b) = twin_works(&world, &project, &pair).await;
        assert_eq!([a.title.as_str(), b.title.as_str()], TWIN_NAMES, "update {round}");
        still_one_request(&a, &b);
    }
    // On no paths: such a thread is no one's duplicate by its words, and
    // its title is nobody's choice all the same.
    for thread in &pair {
        world.as_thread(thread).done("thread.register", json!({ "title": "", "short_desc": REQUEST, "focus_paths": [] }));
    }
    let (a, b) = twin_works(&world, &project, &pair).await;
    assert!(a.registered_no_paths && b.registered_no_paths);
    assert!(!a.explicit_title && !b.explicit_title && !distinct_sibling_titles(&a, &b, &none()));

    // Each registering under the very title the hub gave it chose it.
    for (n, (thread, title)) in pair.iter().zip(TWIN_NAMES).enumerate() {
        world.as_thread(thread).done("thread.register", json!({ "title": title, "short_desc": REQUEST, "focus_paths": [format!("shop/part-{n}.rs")] }));
        assert_eq!(named_by(&world, thread).await, (pill_proto::NamedBy::Hive, false), "{thread}");
    }
    let (a, b) = twin_works(&world, &project, &pair).await;
    two_slices(&a, &b);

    world.stop().await;
}

/// #60355: the same in the other order. Each twin, asked in other words,
/// registers with no title before the Naming model answers, so its
/// registration keeps its first words whatever the hub names the thread;
/// or one does and the other only after. Nobody chose those words either:
/// one request still, at once and after another untitled update.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn untitled_registrations_before_the_hub_names_never_set_siblings_apart() {
    // One request in two wordings, and two names for it, each saying a
    // word the other does not: as titles, they would set the twins apart.
    const ASKS: [&str; 2] = [REQUEST, "Fix the coupon rounding bug in the cart totals at payment"];
    const NAMES: [&str; 2] = ["Checkout coupon rounding", "Payment coupon totals"];
    for (order, before) in [("both before", [true, true]), ("one before", [true, false])] {
        let mut world = World::start(&format!("duplicate-work-untitled-{}", order.replace(' ', "-"))).await;
        let (project, _, pair) = untitled_twins_on(&mut world, ASKS).await;
        let untitled = |world: &World, n: usize, round: usize| {
            world.as_thread(&pair[n]).done("thread.register", json!({ "title": "", "short_desc": ASKS[n], "focus_paths": [format!("shop/part-{n}-{round}.rs")] }));
        };
        for n in (0..2).filter(|n| before[*n]) {
            untitled(&world, n, 0);
            assert_eq!(named_by(&world, &pair[n]).await, (pill_proto::NamedBy::Auto, false), "{order}: {n}");
        }
        let (a, b) = twin_works(&world, &project, &pair).await;
        still_one_request(&a, &b);

        for (thread, title) in pair.iter().zip(NAMES) {
            hub_names(&world, thread, title, "first").await;
        }
        let (a, b) = twin_works(&world, &project, &pair).await;
        assert_ne!(a.title, NAMES[0], "{order}, the premise: its registration keeps its first words");
        assert_eq!(b.title == NAMES[1], !before[1], "{order}: {}", b.title);
        still_one_request(&a, &b);
        // The premise: taken as given, the two titles set them apart.
        let given = |work: &ActiveWork| ActiveWork { explicit_title: true, ..work.clone() };
        assert!(distinct_sibling_titles(&given(&a), &given(&b), &none()), "{order}: {:?} / {:?}", a.title, b.title);

        for round in 1..3 {
            world.clock.advance(SECOND);
            for (n, thread) in pair.iter().enumerate() {
                untitled(&world, n, round);
                assert_eq!(named_by(&world, thread).await, (pill_proto::NamedBy::Hive, true), "{order}: {n}, update {round}");
            }
            let (a, b) = twin_works(&world, &project, &pair).await;
            still_one_request(&a, &b);
        }
        world.stop().await;
    }
}

// ======================================= bursts (itm_01MAFXSKHYD5857DZAHBZ40MCM)

/// Threads of one project asking for a few kinds of work in several words,
/// some holding, working under or naming an item, on paths or none, of one
/// role, one parent's, or reading alone: every branch of the matcher taken,
/// the same each run.
fn drives(t: &[ThreadId], seed: u64) -> ProjectView {
    // The same id each time it is named ([`item_id`] makes a new one).
    let item = |n: usize| format!("itm_01JD{n:022}");
    let asks = [
        REQUEST.to_owned(),
        PARAPHRASE.to_owned(),
        UNRELATED.to_owned(),
        "Dark mode toggle in client/app/src/App.tsx and the theme settings panel".to_owned(),
        "Add a dark mode toggle to App.tsx:10 with theme settings".to_owned(),
        format!("Review {} for the coupon rounding totals", item(1)),
        format!("Review {} and {} for the coupon rounding totals", item(1), item(2)),
        format!("Audit {} for the coupon rounding totals", item(2)),
    ];
    let parent: ThreadId = IdGen::new().id(T0 - 5);
    let (reviewers, auditors): (RoleId, RoleId) = (IdGen::new().id(T0 - 6), IdGen::new().id(T0 - 7));
    let mut state = seed;
    let mut next = move |most: usize| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % most
    };
    let mut view = ProjectView { folders: vec!["/srv/shop".into()], ..ProjectView::default() };
    for (n, thread) in t.iter().enumerate() {
        let activity = [WorkActivity::Running, WorkActivity::Running, WorkActivity::Queued, WorkActivity::Idle][next(4)];
        let mut one = work(thread, ["Coupon rounding", "Cart totals case-1", "Track B: totals", "Drive"][next(4)], &asks[next(asks.len())], T0 + next(5) as i64, activity);
        match next(8) {
            0 | 3 | 4 => one.claimed = held(&item(next(3)), ITEM, T0 + next(5) as i64, &["src/cart/totals.rs"]),
            1 => one.claimed = under(&item(next(3)), ITEM, T0 + next(5) as i64, &["src/cart/totals.rs"]),
            2 => one.scoped_item = Some(item(next(3)).to_ascii_lowercase()),
            _ => {}
        }
        match next(6) {
            0 => one.focus_paths = vec!["client/app/src/App.tsx".into()],
            1 => one.focus_paths = vec!["/srv/shop/src/cart/totals.rs".into(), "/elsewhere/a.rs".into()],
            2 => one.focus_paths = vec!["src/cart".into()],
            _ => {}
        }
        one.role = [None, Some(reviewers.clone()), Some(auditors.clone())][next(3)].clone();
        one.registered_no_paths = one.focus_paths.is_empty() && next(3) == 0;
        one.sibling_parent = (next(3) == 0).then(|| parent.clone());
        one.model = [None, Some("one".to_owned()), Some("two".to_owned())][next(3)].clone();
        one.explicit_title = next(2) == 0;
        one.hidden_check_in = next(15) == 0;
        one.memory_enabled = next(15) != 0;
        one.read_only = next(15) == 0;
        if n > 0 && next(10) == 0 {
            one.ancestors = vec![t[next(n)].clone()];
        }
        view.work.insert(thread.clone(), one);
    }
    view
}

/// [`duplicate_targets`] as it was: every pair's requests read for that
/// pair alone, and each target's leader looked for among every thread.
fn targets_pair_by_pair(leader: &ThreadId, view: &ProjectView, ignored: &BTreeSet<String>, guard: &StaleDispatchGuard) -> Vec<(ThreadId, DuplicateReason, WorkActivity)> {
    let same = |a: &ActiveWork, b: &ActiveWork| duplicate_intent_match(a, b, &view.folders, ignored);
    let stood_down = |thread: &ThreadId, target: &ActiveWork| {
        stood_down_for(guard, thread, &target.thread_id)
            || guard.stood_down_leaders(thread).any(|leader| *leader != target.thread_id && view.work.get(leader).is_some_and(|leading| leading.is_active() && same(leading, target).is_some()))
    };
    let leading = &view.work[leader];
    if leading.hidden_check_in || !leading.is_active() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for target in view.work.values() {
        if target.thread_id == *leader || target.activity == WorkActivity::Idle || target.hidden_check_in || !target.memory_enabled || !outranks(leading, target) || stood_down(leader, target) || earlier_pathless_peer(target, leading, leading.started_at) {
            continue;
        }
        let Some(reason) = same(leading, target) else { continue };
        let first = view.work.values().filter(|other| other.is_active() && !other.hidden_check_in && outranks(other, target) && !stood_down(&other.thread_id, target) && same(other, target).is_some()).min_by(|a, b| a.leader_key().cmp(&b.leader_key()));
        let led = leader_of(target, &view.work, &view.folders, ignored, guard);
        assert_eq!(led.as_ref().map(|(by, _)| &by.thread_id), first.map(|by| &by.thread_id), "the leader of {}", target.thread_id);
        assert_eq!(led.map(|(_, why)| why), first.and_then(|by| same(by, target)));
        if first.is_some_and(|first| first.leader_key() < leading.leader_key()) {
            continue;
        }
        found.push((target.thread_id.clone(), reason, target.activity));
    }
    found.sort_by(|(a, _, a_at), (b, _, b_at)| a_at.cmp(b_at).then_with(|| a.as_str().cmp(b.as_str())));
    found
}

/// A leader's targets, each request read once, are those found reading both
/// requests of every pair anew, with the same reasons, whoever stood down
/// for whom.
#[test]
fn a_leaders_targets_with_requests_read_once_are_those_read_pair_by_pair() {
    let t: Vec<ThreadId> = ids().into_iter().take(22).collect();
    let mut reasons: HashMap<&'static str, usize> = HashMap::new();
    for seed in 0..10u64 {
        let view = drives(&t, 11 + seed);
        let mut guard = StaleDispatchGuard::new();
        for n in 0..(seed as usize * 2) {
            let (leader, follower) = (&t[(n * 7) % t.len()], &t[(n * 5 + 1) % t.len()]);
            if leader != follower {
                guard.record_dispatched(&leader_drive(leader, ""), &ReactiveAction::QueueNextTurnAdvisory { thread: follower.clone(), notice: String::new() }, T0);
            }
        }
        let ignored = project_words(if seed % 2 == 0 { "Shop" } else { "coupon-cart" });
        for leader in &t {
            let found = duplicate_targets(leader, &view, &ignored, &guard);
            for (_, reason, _) in &found {
                *reasons.entry(reason.kind()).or_default() += 1;
            }
            assert_eq!(found, targets_pair_by_pair(leader, &view, &ignored, &guard), "seed {seed}, led by {leader}");
        }
    }
    assert!(reasons.len() == 3, "the premise: each kind of match is made: {reasons:?}");
}

/// Three hundred threads asked the same thing at some length: the claim of
/// the first bears on all the others, found in no time. Reading both
/// requests anew for each pair, and each thread's leader among all, took
/// minutes of the runner's loop.
#[test]
fn a_leader_of_hundreds_finds_its_targets_fast() {
    let mut gen = IdGen::new();
    let t: Vec<ThreadId> = (0..300).map(|n| gen.id(T0 + n)).collect();
    let long = format!("{REQUEST}. {}", "Check every total against the invoice, the receipt and the refund ledger. ".repeat(6));
    let mut view = ProjectView::default();
    for (n, thread) in t.iter().enumerate() {
        view.work.insert(thread.clone(), work(thread, &format!("Drive {n}"), &long, T0 + n as i64, WorkActivity::Running));
    }
    let began = Instant::now();
    assert_eq!(duplicate_targets(&t[0], &view, &none(), &StaleDispatchGuard::new()).len(), 299);
    assert!(duplicate_targets(&t[150], &view, &none(), &StaleDispatchGuard::new()).is_empty(), "the first leads them all");
    let took = began.elapsed();
    assert!(took < Duration::from_secs(5), "three hundred drives took {took:?}");
}

/// A leader's claims and registrations of one batch are one, the newest,
/// steering as the least reacted of them would; another leader's, the same
/// leader's in another project, and every other change are as they were.
#[test]
fn a_leaders_claims_of_one_batch_are_one_the_newest() {
    let t = ids();
    let (here, there): (ProjectId, ProjectId) = (IdGen::new().id(T0), IdGen::new().id(T0 + 1));
    let change = |project: &ProjectId, source: StaleSourceEvent, depth: u8, seq: u64| ReadChange { project: project.clone(), source, label: String::new(), depth, skip: Vec::new(), only_role: None, wakes_nothing: true, registered: false, seq };
    let claim = |leader: &ThreadId, title: &str, rev: u64| match leader_drive(leader, title) {
        StaleSourceEvent::WorkClaimed { id, title, paths, item_id, source_thread, claimed_at, .. } => StaleSourceEvent::WorkClaimed { id, title, paths, item_id, source_thread, claimed_at, rev },
        other => other,
    };
    let file = |rev: u64| StaleSourceEvent::FileChanged { path: "src/a.rs".into(), source_thread: Some(t[0].clone()), rev };
    let batch = vec![
        change(&here, claim(&t[0], "First", 1), 0, 1),
        change(&here, file(2), 0, 1),
        change(&here, claim(&t[1], "Another", 3), 1, 1),
        change(&here, claim(&t[0], "Newest", 6), 1, 2),
        change(&there, claim(&t[0], "Elsewhere", 4), 1, 2),
        change(&here, claim(&t[0], "Second", 5), 1, 2),
        change(&here, file(7), 1, 3),
    ];
    let kept: Vec<(ProjectId, u64, u8, u64)> = newest_work_claims(batch).into_iter().map(|change| (change.project, change.source.rev(), change.depth, change.seq)).collect();
    let (h, e) = (here.clone(), there.clone());
    assert_eq!(kept, vec![(h.clone(), 2, 0, 1), (h.clone(), 3, 1, 1), (h.clone(), 6, 0, 2), (e, 4, 1, 2), (h, 7, 1, 3)]);
}
