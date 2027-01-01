//! Stale work reacting by itself (Hive Mind v2, Wave HM-9b), end to end
//! through the hub and a stand-in node: a change one thread commits (a
//! wiki page said out of date, a rule, a decision) is read against the
//! project's open threads; a running thread it bears on is told in its turn
//! (a `[System message — Stale work detected]` steer, at most 600 bytes),
//! an idle one it bears on surely is woken once, an unrelated one is told
//! nothing, and the changes a woken turn makes wake and steer no one
//! (`no_cascade`). The walls and limits hold end to end: a project whose
//! memory is off, or that opted out, reacts to nothing; at most eight
//! threads are steered or woken per change, the rest told once on their
//! next turn; a thread that may not see where a change came from
//! (`Viewer::of`: a customer's conversation, a sealed compartment) is never
//! told of it, nor is a customer's conversation told the owner's internal
//! changes. No cascade holds by construction: a routine's doing, a woken
//! turn's helpers, its late watch-path checks, a steer that missed its turn
//! and a thread waiting in the queue all steer and wake no one. A project's
//! own setting (`check_in_policy.reactive_stale_work`) turns its reactions
//! off and on again on a running hub, its sibling reacting all the while.
//!
//! Run with `cargo test -p pill-hub --test stale_work reactive_stale_work::`.

use crate::common;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use pill_hub::clock::Clock;
use pill_hub::git_handoff::{policy_of, PushPolicy};
use pill_hub::stale_work::{
    contact_owned, decision_topic_key, format_advisory, format_turn_end_wake, opt_out, opted_out_in, project_view, rank, reactive_enabled, sees_source, turn_end_wake_target, walled_batch, walled_targets, DecidedBy, PendingAdvisory, PlanContext, hold_batch, hold_change, BatchChange, ProjectRanking, ReactiveAction, ReactivePolicy, ReactiveStaleWork, RememberedRequests, StaleCandidateThread, StaleDispatchGuard,
    StaleSourceEvent, StaleSourceKind, StaleWorkPlanner, Standing, TurnEndTarget, WallAsk, ADVISORY_MOST, ADVISORY_THREADS_MOST, DELIVERED_KEPT_MS, DELIVERED_MOST, MAX_PROJECT_IDLE_WAKES_PER_WINDOW, MAX_REACTIVE_TARGETS, MAX_OTHER_THREADS_PER_BATCH, MAX_PREPARED_MATCHES_PER_CHANGE, STALE_STEERS_MOST, REACTIVE_GRACE_MS, STALE_NOTICE_MOST, WAKE_NOTICE_TAIL,
};
use pill_hub::recall::RELEVANCE_HEAD;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::transcript::MessageFrom;
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, Steer, TurnEnd, TurnMark, TurnOutcome, SYSTEM_MESSAGE_FEATURE};
use pill_proto::{Actor, IdGen, NodeId, Project, ProjectId, ProjectState, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const MINUTE: i64 = 60_000;
const WITHIN: Duration = Duration::from_secs(20);
/// How long nothing more is looked for, once what should come came.
const QUIET: Duration = Duration::from_millis(1_500);
const STALE: &str = "[System message — Stale work detected]";
const DELTA_HEAD: &str = "[Project pulse delta]";
const KEY: &str = "the-key-this-node-was-given";

/// The change: the Pro tier's price, from $29 to $39.
const REPRICED: &str = "The Pro tier price is now $39 per month, up from $29";
/// The same change in the page's own words: what the owner says with no
/// thread, where the pricing thread's words are no rarer than the rest.
const LANDING: &str = "The landing page table quotes the Pro tier at $39 per month";

struct World {
    _scratch: Scratch,
    hub: Hub,
    owner: String,
    node_id: String,
    /// The node answers the hub's steers as not taken (their turn gone),
    /// so the hub folds them.
    refuse_steers: bool,
    clock: Arc<ManualClock>,
    client: Client,
    node: StandIn,
    seq: std::collections::HashMap<ThreadId, u64>,
    /// Every frame read from the hub, in order: nothing is lost to a wait
    /// for another.
    frames: Vec<HubFrame>,
}

impl World {
    async fn start(name: &str) -> World {
        World::start_with(name, 32, false).await
    }

    /// A world whose machine runs `at_once` threads at once, whose node
    /// takes no steer when `refuse_steers`.
    async fn start_with(name: &str, at_once: u32, refuse_steers: bool) -> World {
        World::start_config(name, at_once, refuse_steers, |_| {}).await
    }

    /// [`World::start_with`], its hub's config changed by `tweak` first.
    async fn start_config(name: &str, at_once: u32, refuse_steers: bool, tweak: impl FnOnce(&mut Config)) -> World {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        config.node_away_ms = 600_000;
        // Most of these stories are the HM-9..16 planner's, where a high
        // topic match wakes a thread at rest; the overlap-only default is
        // told apart in its own (`overlap_only_*`, wave A).
        config.stale_wake_idle_topic = true;
        tweak(&mut config);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let node_id: NodeId = IdGen::new().id(1);
        let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(KEY) }));
        client.harness("a-harness");
        // A node of this build: it takes the hub's own steers and reads its
        // messages as the hub's (`MessageFrom::System`).
        let node = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), node_id.as_str(), KEY, None, false, &["durable_steer", SYSTEM_MESSAGE_FEATURE]).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        let mut world = World { _scratch: scratch, hub, owner, node_id: node_id.to_string(), refuse_steers, clock, client, node, seq: Default::default(), frames: Vec::new() };
        // Room for the threads each test runs at once.
        let places = world.client.get("rows", json!({ "kind": "place" }));
        if let Some(place) = places.as_array().unwrap().iter().map(|place| &place["row"]).find(|place| place["node"].as_str() == Some(node_id.as_str())) {
            let place = place["id"].as_str().unwrap().to_owned();
            world.client.done("place.update", json!({ "place": place, "at_once": at_once }));
        }
        world
    }

    /// A project of the member's, remembering, its Hive on the harness.
    fn project(&mut self, name: &str) -> String {
        self.client.project_with(name, json!({ "harness": "a-harness" })).0
    }

    /// A thread of `project`, registered as itself with its title, what it
    /// does and the paths it works on. Never run.
    fn thread(&mut self, project: &str, title: &str, desc: &str, paths: &[&str]) -> String {
        let thread = self.client.created("thread.create", json!({ "title": title, "project": project, "harness": "a-harness" }));
        self.as_thread(&thread).done("thread.register", json!({ "title": title, "short_desc": desc, "focus_paths": paths }));
        thread
    }

    fn as_thread(&self, thread: &str) -> Client {
        connect_thread(&self.hub, &thread_id(thread), self.clock.now())
    }

    fn next_seq(&mut self, thread: &ThreadId) -> u64 {
        let seq = self.seq.entry(thread.clone()).or_insert(0);
        *seq += 1;
        *seq
    }

    /// Reads frames into `frames` until one `wanted` picks is there (one
    /// read before counts), answering what asks to be applied.
    async fn until<T>(&mut self, what: &str, wanted: impl Fn(&HubFrame) -> Option<T>) -> T {
        self.until_from(0, what, wanted).await
    }

    /// As [`World::until`], counting only frames from `from` on.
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

    /// Reads every frame that comes until none has for [`QUIET`].
    async fn quiet(&mut self) {
        while let Ok(frame) = self.node.next(QUIET).await {
            self.answer(&frame).await;
            self.frames.push(frame);
        }
    }

    async fn answer(&mut self, frame: &HubFrame) {
        if let (true, HubFrame::Steer(steer)) = (self.refuse_steers, frame) {
            let refused = pill_proto::wire::Applied { id: steer.id.clone(), ok: false, error: Some("its turn was gone".into()), stopped: false, rotated: false };
            self.node.send(&NodeFrame::Applied(refused)).await;
            return;
        }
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
        self.frames.iter().filter_map(|frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.clone()),
            _ => None,
        }).collect()
    }

    fn steers_of(&self, thread: &str) -> Vec<Steer> {
        let id = thread_id(thread);
        self.frames.iter().filter_map(|frame| match frame {
            HubFrame::Steer(steer) if steer.thread == id => Some(steer.clone()),
            _ => None,
        }).collect()
    }

    /// Every byte a thread was handed that tells of stale work: its turns'
    /// words and contexts, and its steers'.
    fn stale_bytes(&self, thread: &str) -> usize {
        let turns = self.turns_of(thread).into_iter().map(|turn| told(&turn.message.text) + told(turn.message.context.as_deref().unwrap_or_default()));
        let steers = self.steers_of(thread).into_iter().map(|steer| told(&steer.message.text) + told(steer.message.context.as_deref().unwrap_or_default()));
        turns.chain(steers).sum()
    }

    /// The turn of `thread` the node is handed next (after the `seen`
    /// already), neither taken nor begun yet.
    async fn next_turn(&mut self, thread: &str, seen: usize) -> StartTurn {
        let id = thread_id(thread);
        loop {
            let turns = self.turns_of(thread);
            if turns.len() > seen {
                return turns[seen].clone();
            }
            let from = self.frames.len();
            self.until_from(from, &format!("turn {} of {thread}", seen + 1), |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == id => Some(()),
                _ => None,
            })
            .await;
        }
    }

    /// The turn of `thread` the node is handed next (after the `seen`
    /// already), taken and begun: it runs.
    async fn take_turn(&mut self, thread: &str, seen: usize) -> StartTurn {
        let id = thread_id(thread);
        let turn = self.next_turn(thread, seen).await;
        self.node.applied(&turn.id).await;
        let seq = self.next_seq(&id);
        self.node.send(&NodeFrame::Entry(mark_piece(&id, seq, started()))).await;
        self.until("the start, acknowledged", |frame| acked(frame, &id, seq)).await;
        turn
    }

    /// Sends a thread a message a minute on and runs the turn it starts.
    async fn run(&mut self, thread: &str, text: &str) -> StartTurn {
        self.clock.advance(MINUTE);
        let seen = self.turns_of(thread).len();
        self.client.done("thread.send", json!({ "thread": thread, "text": text }));
        self.take_turn(thread, seen).await
    }

    /// Ends the running turn of `thread`, completed: at rest.
    async fn end(&mut self, thread: &str) {
        let id = thread_id(thread);
        let seq = self.next_seq(&id);
        self.node.send(&NodeFrame::Entry(text_piece(&id, seq, seq, false, "Done for now"))).await;
        let seq = self.next_seq(&id);
        self.node.send(&NodeFrame::Entry(mark_piece(&id, seq, ended(TurnOutcome::Completed)))).await;
        self.until("the end, acknowledged", |frame| acked(frame, &id, seq)).await;
        self.client.at_rest(thread, 0, WITHIN);
    }

    fn row(&mut self, thread: &str) -> Value {
        self.client.get("row", json!({ "kind": "thread", "id": thread }))["row"].clone()
    }

    fn state(&mut self, thread: &str) -> String {
        self.row(thread)["state"].as_str().unwrap_or_default().to_owned()
    }

    /// A wiki page of `project`, written by the member before any thread
    /// is there to react to it.
    fn page(&mut self, project: &str, slug: &str, title: &str, watch: &[&str]) {
        self.client.done("wiki.write", json!({ "project": project, "slug": slug, "title": title, "summary": format!("About {title}"), "body": "Prices of the plans.", "watch_paths": watch, "change_summary": "Written" }));
    }

    /// A thread's row changed in the record's file, as the record would
    /// have it from what is not driven here (a channel's conversation, a
    /// routine's turn).
    async fn change_thread(&self, thread: &str, change: impl FnOnce(&mut pill_proto::Thread) + Send + 'static) {
        let key = thread.to_owned();
        let mut row = self.hub.record.read(move |store| store.find::<pill_proto::Thread>(&key)).await.unwrap().expect("the thread's row");
        change(&mut row);
        let raw = rusqlite::Connection::open(self.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        raw.execute("UPDATE r_thread SET body = ?2 WHERE id = ?1", rusqlite::params![thread, serde_json::to_string(&row).unwrap()]).unwrap();
    }

    /// The routine whose run `thread`'s turn is, and what it may push on it.
    async fn provenance(&self, thread: &str) -> (Option<pill_proto::RoutineId>, PushPolicy) {
        let key = thread.to_owned();
        self.hub
            .record
            .read(move |store| {
                let row = store.find::<pill_proto::Thread>(&key)?.expect("the thread's row");
                let policy = policy_of(store, &row)?;
                Ok((row.turn_routine, policy))
            })
            .await
            .unwrap()
    }

    /// What the member says, as a rule's origin.
    fn said(&self, words: &str) -> Value {
        json!({ "member": self.owner, "words": words, "at": self.clock.now() })
    }

    /// The node's line drops and it comes back before it took what it was
    /// handed: the hub hands it again.
    async fn reconnect(&mut self) {
        let node = match StandIn::hello_full(&format!("ws://{}", self.hub.node_address()), &self.node_id, KEY, None, false, &["durable_steer", SYSTEM_MESSAGE_FEATURE]).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed again: {why}"),
        };
        let old = std::mem::replace(&mut self.node, node);
        old.close().await;
    }

    async fn stop(self) {
        drop(self.client);
        self.node.close().await;
        self.hub.stop().await;
    }
}

/// How many bytes of `text` tell of stale work: from the notice's head on,
/// or none.
fn told(text: &str) -> usize {
    text.find(STALE).map_or(0, |at| text[at..].len())
}

fn has_notice(text: &str) -> bool {
    text.contains(STALE)
}

/// Turns a project's memory off, through the ask it raises.
fn memory_off(member: &mut Client, project: &str) {
    let asked = member.done("project.set_memory", json!({ "project": project, "on": false }));
    let ask = asked["output"]["ask"]["id"].as_str().expect("turning memory off is asked").to_owned();
    member.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "the app" }));
}

/// The pricing project: the owner's decision of the Pro tier's price, a
/// page of the prices watching the pricing page's folder, and four threads.
struct Pricing {
    project: String,
    decision: String,
    pricing: String,
    deck: String,
    page: String,
    auth: String,
}

fn pricing(world: &mut World, name: &str) -> Pricing {
    let project = world.project(name);
    // Made before any thread is there to react to them.
    let decision = world.client.done("decision.record", json!({ "project": project, "title": "Pro tier price", "statement": "The Pro tier is $29 per month" }))["output"]["id"].as_str().expect("the decision's id").to_owned();
    world.page(&project, "pricing", "Pricing", &["site/pricing"]);
    let pricing = world.thread(&project, "Pricing", "Decide the plans and the Pro tier price per month", &[]);
    let deck = world.thread(&project, "Sales deck", "Sales slides quoting the Pro tier price at $29 per month", &["decks/sales/slides.md"]);
    let page = world.thread(&project, "Pricing page", "Landing page table: Free, Pro tier price $29 per month, Team $99", &["site/pricing/table.tsx"]);
    let auth = world.thread(&project, "Auth token refresh", "OAuth session refresh; tokens expire after 30d", &["crates/auth/session.rs"]);
    Pricing { project, decision, pricing, deck, page, auth }
}

/// The owner decides the new price in the pricing thread, in place of his
/// old one: the change ("Pro $29 -> $39"), from that thread.
fn reprice(world: &mut World, p: &Pricing) {
    world.client.done("decision.record", json!({ "project": p.project, "title": "Pro tier price", "statement": REPRICED, "supersedes": p.decision, "thread": p.pricing }));
}


/// Reprices with the deck running and the page at rest: the deck is
/// steered, and the page's woken turn is taken and runs.
async fn woken_page(world: &mut World, p: &Pricing) -> StartTurn {
    world.run(&p.deck, "Build the sales deck").await;
    world.quiet().await;
    reprice(world, p);
    let deck = thread_id(&p.deck);
    world
        .until("the deck's stale-work steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == deck && has_notice(&steer.message.text) => Some(()),
            _ => None,
        })
        .await;
    let woken = world.take_turn(&p.page, 0).await;
    assert!(has_notice(&woken.message.text), "{}", woken.message.text);
    woken
}

/// The deck's stale-work steers, and every thread's turns, as counted now.
fn reactions(world: &World, p: &Pricing) -> (usize, usize, usize, usize) {
    let steers = world.steers_of(&p.deck).iter().filter(|s| has_notice(&s.message.text)).count();
    (steers, world.turns_of(&p.page).len(), world.turns_of(&p.pricing).len(), world.turns_of(&p.auth).len())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_repricing_steers_the_deck_wakes_the_page_once_and_tells_auth_nothing() {
    let mut world = World::start("reactive-stale-work-e2e").await;
    let p = pricing(&mut world, "Launch");
    // The deck and the auth work run; the pricing page rests.
    world.run(&p.deck, "Build the sales deck").await;
    world.run(&p.auth, "Refresh the OAuth sessions").await;
    world.quiet().await;
    assert!(world.turns_of(&p.page).is_empty(), "the page never ran yet");

    reprice(&mut world, &p);

    // The deck, running, is told in its turn, as the hub's own words.
    let deck = thread_id(&p.deck);
    let steer = world
        .until("the deck's stale-work steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == deck && has_notice(&steer.message.text) => Some(steer.clone()),
            _ => None,
        })
        .await;
    assert!(steer.message.text.len() <= STALE_NOTICE_MOST, "{}", steer.message.text.len());
    assert!(steer.message.text.contains("$39") && steer.message.text.contains("the owner, in Pricing"), "{}", steer.message.text);
    assert!(!steer.message.text.contains(&p.pricing) && !steer.message.text.contains(&p.project), "no raw ids: {}", steer.message.text);
    assert!(matches!(steer.message.from, MessageFrom::System { .. }), "told as the hub's own: {:?}", steer.message.from);

    // The page, idle, is woken: a turn of its own, told the change.
    let woken = world.take_turn(&p.page, 0).await;
    assert!(has_notice(&woken.message.text), "{}", woken.message.text);
    assert!(woken.message.text.len() <= STALE_NOTICE_MOST);
    assert!(matches!(woken.message.from, MessageFrom::System { .. }), "{:?}", woken.message.from);
    // HM-14: it updates its own work alone and wakes no one in turn; the
    // deck's steer is told as it always was.
    assert!(woken.message.text.ends_with(WAKE_NOTICE_TAIL), "{}", woken.message.text);
    assert!(steer.message.text.ends_with("needs an update.") && !steer.message.text.contains("do not message"), "{}", steer.message.text);

    // Its woken turn edits the page's copy and says the prices page is out
    // of date again: that wakes and steers no one (no cascade).
    world.as_thread(&p.page).done("wiki.write", json!({ "project": p.project, "slug": "pricing-page-copy", "title": "Pricing page copy", "summary": "The page's words", "body": "Pro tier: $39 per month.", "watch_paths": ["site/pricing"], "change_summary": "Repriced" }));
    world.as_thread(&p.page).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": "The pricing page now shows the Pro tier at $39 per month" }));
    world.quiet().await;
    world.end(&p.page).await;
    world.quiet().await;

    assert_eq!(reactions(&world, &p), (1, 1, 0, 1), "deck steered once, page woken once, pricing not woken, auth only its own turn");
    assert_eq!(world.stale_bytes(&p.auth), 0, "auth was told nothing");

    // Invariant 9: the woken turn ended and settled like any other; its
    // queue is empty, and it is at rest.
    let page = world.row(&p.page);
    assert_ne!(page["state"], "running", "{page}");
    assert!(page["queued"].as_array().is_none_or(|q| q.is_empty()), "{page}");

    // Auth's next turn is told nothing either: 0 bytes, ever.
    world.end(&p.auth).await;
    world.run(&p.auth, "Next: rotate the signing keys").await;
    world.quiet().await;
    assert_eq!(world.stale_bytes(&p.auth), 0, "auth was told nothing on its next turn");

    // What the woken turn changed is told to the pricing thread once, on
    // its next turn, waking nothing: an advisory.
    let first = world.run(&p.pricing, "Where are we?").await;
    let context = first.message.context.clone().unwrap_or_default();
    assert!(has_notice(&context), "{context}");
    assert!(told(&context) <= ADVISORY_MOST, "{}", told(&context));
    world.end(&p.pricing).await;
    let second = world.run(&p.pricing, "And now?").await;
    assert!(!has_notice(second.message.context.as_deref().unwrap_or_default()), "told once: {:?}", second.message.context);
    world.end(&p.pricing).await;

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_off_and_an_opted_out_project_react_to_nothing() {
    let mut world = World::start("reactive-stale-work-off").await;
    let forgets = pricing(&mut world, "Off the record");
    memory_off(&mut world.client, &forgets.project);
    let quiet = pricing(&mut world, "Opted out");
    // The hub's switch, from inside the process: never its environment.
    opt_out(&quiet.project.parse().unwrap());
    for p in [&forgets, &quiet] {
        world.run(&p.deck, "Build the sales deck").await;
    }
    world.quiet().await;

    // Each change bears on the deck (running) and the page (idle): the
    // owner's decision by topic, the page said out of date by its watched
    // folder.
    for p in [&forgets, &quiet] {
        reprice(&mut world, p);
        world.as_thread(&p.pricing).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": REPRICED }));
    }
    world.quiet().await;
    for p in [&forgets, &quiet] {
        assert_eq!(world.stale_bytes(&p.deck), 0, "{}: the deck is not steered", p.project);
        assert!(world.turns_of(&p.page).is_empty(), "{}: the page is not woken", p.project);
        assert_ne!(world.state(&p.page), "running");
        // Nor told on its next turn.
        world.end(&p.deck).await;
        let next = world.run(&p.deck, "Go on").await;
        assert!(!has_notice(next.message.context.as_deref().unwrap_or_default()), "{:?}", next.message.context);
        world.end(&p.deck).await;
    }

    world.stop().await;
}

/// Its own setting, through `project.set_check_in_policy`, on a running
/// hub: turned off, a project reacts to nothing while its sibling reacts as
/// ever; turned on again, with no restart and no switch of the hub's, it
/// reacts to the next change at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_s_own_setting_turns_its_reactions_off_and_on_without_a_restart() {
    let mut world = World::start("reactive-stale-work-setting").await;
    let off = pricing(&mut world, "Switched off");
    let sibling = pricing(&mut world, "Sibling");
    world.client.done("project.set_check_in_policy", json!({ "project": off.project, "reactive_stale_work": false }));
    let project: ProjectId = off.project.parse().unwrap();
    let row = world.hub.record.read(move |store| Ok(store.find::<Project>(project.as_str())?.unwrap())).await.unwrap();
    assert!(!row.check_in_policy.reactive_stale_work && !reactive_enabled(&row), "{:?}", row.check_in_policy);
    for p in [&off, &sibling] {
        world.run(&p.deck, "Build the sales deck").await;
    }
    world.quiet().await;

    for p in [&off, &sibling] {
        reprice(&mut world, p);
        world.as_thread(&p.pricing).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": REPRICED }));
    }
    // The sibling reacts: its deck steered, its page woken.
    let deck = thread_id(&sibling.deck);
    world
        .until("the sibling deck's stale-work steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == deck && has_notice(&steer.message.text) => Some(()),
            _ => None,
        })
        .await;
    let woken = world.take_turn(&sibling.page, 0).await;
    assert!(has_notice(&woken.message.text), "{}", woken.message.text);
    world.end(&sibling.page).await;
    world.quiet().await;
    // The switched-off project reacts to nothing, nor tells its deck on
    // its next turn.
    assert_eq!(world.stale_bytes(&off.deck), 0, "the deck is not steered");
    assert!(world.turns_of(&off.page).is_empty(), "the page is not woken");
    world.end(&off.deck).await;
    let next = world.run(&off.deck, "Go on").await;
    assert!(!has_notice(next.message.context.as_deref().unwrap_or_default()), "{:?}", next.message.context);
    world.quiet().await;

    // On again, as the project's own Hive would: the next change reacts.
    world.client.done("project.set_check_in_policy", json!({ "project": off.project, "reactive_stale_work": true }));
    world.clock.advance(10 * MINUTE);
    let seen = world.frames.len();
    let text = "Sales slides and the landing page table quote the Pro tier at $39 per month";
    world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": off.project }, "text": text, "origin": world.said(text) }));
    let deck = thread_id(&off.deck);
    world
        .until_from(seen, "the deck's stale-work steer once on again", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == deck && has_notice(&steer.message.text) => Some(()),
            _ => None,
        })
        .await;
    let woken = world.take_turn(&off.page, 0).await;
    assert!(has_notice(&woken.message.text) && woken.message.text.contains("A project rule changed"), "{}", woken.message.text);
    world.end(&off.page).await;
    world.end(&off.deck).await;
    world.quiet().await;

    world.stop().await;
}

/// At most [`MAX_PROJECT_IDLE_WAKES_PER_WINDOW`] threads at rest of one
/// project are woken by a burst of change (HM-15a: each wake may resume a
/// cold sandbox; HM-15b: one project leaves the rest of the workspace's
/// [`MAX_IDLE_WAKES_PER_WINDOW`] to its siblings), fewer than the
/// [`MAX_REACTIVE_TARGETS`] one change may reach; the rest are told once
/// on their next turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn at_most_four_at_rest_of_a_project_are_woken_and_the_rest_are_told_once_on_their_next_turn() {
    let mut world = World::start("reactive-stale-work-cap").await;
    let project = world.project("Many pages");
    world.page(&project, "pricing", "Pricing", &["site/pricing"]);
    let source = world.thread(&project, "Pricing", "Decide the plans and what each costs", &[]);
    let pages: Vec<String> = (0..MAX_REACTIVE_TARGETS + 3).map(|i| world.thread(&project, &format!("Page part {i}"), "One part of the landing page", &[&format!("site/pricing/part{i}.tsx")])).collect();

    world.as_thread(&source).done("wiki.flag_stale", json!({ "project": project, "slug": "pricing", "reason": REPRICED }));
    // Exactly four wake.
    let deadline = Instant::now() + WITHIN;
    loop {
        world.quiet().await;
        let woken = pages.iter().filter(|page| !world.turns_of(page).is_empty()).count();
        if woken >= MAX_PROJECT_IDLE_WAKES_PER_WINDOW || Instant::now() > deadline {
            break;
        }
    }
    world.quiet().await;
    let woken: Vec<&String> = pages.iter().filter(|page| !world.turns_of(page).is_empty()).collect();
    assert_eq!(woken.len(), MAX_PROJECT_IDLE_WAKES_PER_WINDOW, "woken: {woken:?}");
    for page in &woken {
        assert!(has_notice(&world.turns_of(page)[0].message.text));
    }
    let rest: Vec<String> = pages.iter().filter(|page| world.turns_of(page).is_empty()).cloned().collect();
    assert_eq!(rest.len(), MAX_REACTIVE_TARGETS + 3 - MAX_PROJECT_IDLE_WAKES_PER_WINDOW);
    for page in &rest {
        let state = world.state(page);
        assert_ne!(state, "running", "{page} was not woken");
        assert_ne!(state, "queued", "{page} was not woken");
    }
    // The rest are told on their next turn, once.
    for page in &rest {
        let first = world.run(page, "Work on your part").await;
        let context = first.message.context.clone().unwrap_or_default();
        assert!(has_notice(&context), "{page}: {context}");
        assert!(told(&context) <= ADVISORY_MOST);
        world.end(page).await;
        let second = world.run(page, "And the next bit").await;
        assert!(!has_notice(second.message.context.as_deref().unwrap_or_default()), "{page}: told once");
        world.end(page).await;
    }

    world.stop().await;
}

// ============================================================== no cascade

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_doing_steers_and_wakes_no_one() {
    let mut world = World::start("reactive-stale-work-routine").await;
    let p = pricing(&mut world, "Routine launch");
    world.run(&p.deck, "Build the sales deck").await;
    world.quiet().await;
    // The pricing thread runs a routine's turn (a routine posted in it).
    let routine: pill_proto::RoutineId = IdGen::new().id(T0);
    world.change_thread(&p.pricing, move |row| row.turn_routine = Some(routine)).await;

    // What that turn changes is told on next turns alone: a reaction to it
    // would be a message of the hub's, carrying no routine's mark.
    world.as_thread(&p.pricing).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": REPRICED }));
    world.quiet().await;
    assert_eq!(reactions(&world, &p), (0, 0, 0, 0), "a routine's doing steers and wakes no one");
    world.end(&p.deck).await;
    let next = world.run(&p.deck, "Go on").await;
    assert!(has_notice(next.message.context.as_deref().unwrap_or_default()), "told on its next turn: {:?}", next.message.context);
    world.end(&p.deck).await;

    world.stop().await;
}

/// A routine's doing told as an advisory is context alone: the turn a
/// clean board wake starts stays nobody's run, and the Hive on it pushes
/// any branch. A wake is a routine's only when the post it is for is: then
/// the Hive is capped for that turn (invariant 9), and clean again on the
/// next one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routines_advisory_never_caps_the_hive_turn_a_clean_board_wake_starts() {
    let mut world = World::start("reactive-stale-work-board-wake").await;
    let p = pricing(&mut world, "Merge launch");
    // The deck, in the Hive's role, watches the merge queue, and rests.
    world.as_thread(&p.deck).done("board.watch", json!({ "scope": "waves/merges", "on": ["post"] }));
    world.run(&p.deck, "Build the sales deck").await;
    world.end(&p.deck).await;
    world.quiet().await;
    // The pricing thread was begun on a routine's turn.
    let routine: pill_proto::RoutineId = IdGen::new().id(T0);
    let begun_on = routine.clone();
    world.change_thread(&p.pricing, move |row| row.from_routine_turn = Some(begun_on)).await;

    // What it says out of date waits for the deck's next turn...
    world.as_thread(&p.pricing).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": REPRICED }));
    world.quiet().await;
    assert_eq!(world.turns_of(&p.deck).len(), 1, "the routine's doing woke the deck");
    // ...which a post of no routine's starts: told the change, and clean.
    world.clock.advance(MINUTE);
    world.as_thread(&p.auth).done("board.post", json!({ "channel": "waves/merges", "body": "Ready: the OAuth refresh" }));
    let turn = world.take_turn(&p.deck, 1).await;
    assert!(turn.message.text.contains("waves/merges") && !has_notice(&turn.message.text), "the board wake's words: {}", turn.message.text);
    assert!(has_notice(turn.message.context.as_deref().unwrap_or_default()), "the advisory, in its context: {:?}", turn.message.context);
    assert_eq!(world.provenance(&p.deck).await, (None, PushPolicy::AnyBranch), "an advisory marks no turn");
    world.end(&p.deck).await;
    world.quiet().await;

    // The routine's own thread posts: the wake, and its turn, are that
    // run's, with no advisory told at all.
    world.clock.advance(MINUTE);
    world.as_thread(&p.pricing).done("board.post", json!({ "channel": "waves/merges", "body": "Ready: the new prices" }));
    let turn = world.take_turn(&p.deck, 2).await;
    assert!(!has_notice(&turn.message.text) && !has_notice(turn.message.context.as_deref().unwrap_or_default()), "{:?}", turn.message);
    assert_eq!(world.provenance(&p.deck).await, (Some(routine), PushPolicy::WipOnly), "a routine's post never leads to a push of main");
    world.end(&p.deck).await;
    world.quiet().await;

    // The cap was that turn's alone.
    world.clock.advance(MINUTE);
    world.as_thread(&p.auth).done("board.post", json!({ "channel": "waves/merges", "body": "Ready: the session store" }));
    world.take_turn(&p.deck, 3).await;
    assert_eq!(world.provenance(&p.deck).await, (None, PushPolicy::AnyBranch));
    world.end(&p.deck).await;

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_woken_turns_helper_and_its_late_checks_react_no_further() {
    let mut world = World::start("reactive-stale-work-helper").await;
    let p = pricing(&mut world, "Helper launch");
    let faq = world.thread(&p.project, "Help centre", "Frequently asked questions for the site", &["site/pricing/faq.md"]);
    woken_page(&mut world, &p).await;
    // Past every cooldown: anything told now is told for what follows.
    world.clock.advance(10 * MINUTE);

    // (a) A helper the woken turn starts flags the page: no one is told
    // now.
    let helper = world.as_thread(&p.page).created("thread.create", json!({ "title": "Check the table", "project": p.project, "harness": "a-harness", "parent": { "thread": p.page, "as": "helper" } }));
    world.as_thread(&helper).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": "The table's Pro tier price is $39 per month now" }));
    world.quiet().await;
    assert!(world.turns_of(&faq).is_empty(), "the helper's change woke the FAQ");
    assert_eq!(world.steers_of(&p.deck).iter().filter(|s| has_notice(&s.message.text)).count(), 1, "the helper's change steered the deck");
    assert!(world.turns_of(&helper).is_empty(), "the helper was woken");

    // (b) The woken turn ends; a watch-path check of what it wrote comes
    // just after, as HM-9a's debounced one does (as the thread, or as the
    // hub in its place): still its doing.
    world.end(&p.page).await;
    world.as_thread(&p.page).done("wiki.check_watch_paths", json!({ "project": p.project, "paths": ["site/pricing/table.tsx"] }));
    let by_hub = format!("stale-watch:{}:test:1:by:{}:hub", p.project, p.page);
    world.hub.record.hub(by_hub, pill_proto::Command::WikiCheckWatchPaths(pill_proto::WikiCheckWatchPaths { project: Some(p.project.parse().unwrap()), paths: vec!["site/pricing/faq.md".into()], repo: None, commit: None })).await.unwrap();
    world.quiet().await;
    assert!(world.turns_of(&faq).is_empty(), "a late check of the woken turn's write woke the FAQ");
    assert_eq!(world.turns_of(&p.page).len(), 1, "the page woke once");

    // Past its grace, the page's own work reacts again: the FAQ is woken.
    world.clock.advance(MINUTE);
    world.as_thread(&p.page).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": "The FAQ must say the Pro tier is $39 per month" }));
    world.take_turn(&faq, 0).await;

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stale_steer_that_misses_its_turn_wakes_nothing_and_is_told_next_turn() {
    let mut world = World::start_with("reactive-stale-work-fold", 32, true).await;
    let p = pricing(&mut world, "Fold launch");
    world.run(&p.deck, "Build the sales deck").await;
    world.quiet().await;
    reprice(&mut world, &p);
    // Sent, and handed back: its turn was gone.
    let deck = thread_id(&p.deck);
    world
        .until("the deck's stale-work steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == deck && has_notice(&steer.message.text) => Some(()),
            _ => None,
        })
        .await;
    world.quiet().await;
    world.end(&p.deck).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&p.deck).len(), 1, "the steer that missed woke the deck");
    // Told on its next turn instead, once: by its pulse delta, which names
    // the decision, so its advisory is left out (told once, not twice).
    let next = world.run(&p.deck, "Carry on with the deck").await;
    let context = next.message.context.clone().unwrap_or_default();
    assert!(context.contains(DELTA_HEAD) && context.contains(REPRICED), "{context}");
    assert!(!has_notice(&context), "told once, by the delta: {context}");
    assert!(!has_notice(&next.message.text), "never folded into a message: {}", next.message.text);
    world.end(&p.deck).await;

    // A change no delta tells (the pricing page said out of date), its
    // steer missing its turn again: the advisory it folded into is what
    // the next turn is told. Past every cooldown first.
    world.clock.advance(10 * MINUTE);
    world.run(&p.deck, "Next slide").await;
    world.quiet().await;
    let reason = "The Pro tier price on the pricing page is $39 per month now";
    world.as_thread(&p.pricing).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": reason }));
    world
        .until("the deck's needs-review steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == deck && steer.message.text.contains("needs review") => Some(()),
            _ => None,
        })
        .await;
    world.quiet().await;
    world.end(&p.deck).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&p.deck).len(), 3, "the steer that missed woke the deck");
    let next = world.run(&p.deck, "Carry on with the deck").await;
    let context = next.message.context.clone().unwrap_or_default();
    assert!(has_notice(&context) && context.contains(&format!("needs review: {reason}")), "the folded advisory, told next turn: {context}");
    assert!(!has_notice(&next.message.text), "never folded into a message: {}", next.message.text);

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_waiting_in_the_queue_is_told_on_its_turn_never_woken_behind_it() {
    // One thread runs at once.
    let mut world = World::start_with("reactive-stale-work-queued", 1, false).await;
    let p = pricing(&mut world, "Queued launch");
    world.run(&p.auth, "Refresh the OAuth sessions").await;
    // The page waits for the room with the member's message.
    world.clock.advance(MINUTE);
    world.client.done("thread.send", json!({ "thread": p.page, "text": "Update the table" }));
    wait("the page, queued", WITHIN, || (world.state(&p.page) == "queued").then_some(()));

    reprice(&mut world, &p);
    world.quiet().await;
    // Its turn, when the room is free, is the member's message, told the
    // change; and it is the only turn the page runs.
    world.end(&p.auth).await;
    let turn = world.take_turn(&p.page, 0).await;
    assert_eq!(turn.message.text, "Update the table");
    assert!(has_notice(turn.message.context.as_deref().unwrap_or_default()), "{:?}", turn.message.context);
    world.end(&p.page).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), 1, "a wake queued behind the member's message");

    world.stop().await;
}

// =================================================================== walls

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contact_conversation_is_never_told_the_owners_internal_changes() {
    let mut world = World::start("reactive-stale-work-contacts").await;
    let p = pricing(&mut world, "Contacts launch");
    // A customer's conversation, routed into the project by a line's rule,
    // that quotes the old price.
    let customer = world.client.created("contact.add", json!({ "name": "A customer" }));
    let chat = world.thread(&p.project, "Customer chat", "Answering a customer about the landing page table: Pro tier price is $29 per month", &["site/pricing/quote.md"]);
    let contact: pill_proto::ContactId = customer.parse().unwrap();
    world.change_thread(&chat, move |row| row.origin = pill_proto::ThreadOrigin::Channel { channel: "WhatsApp".into(), contact }).await;

    // The owner's decision with no thread, and a rule of his added and
    // edited: each wakes the page, never the customer's conversation. A
    // member's turn of the page's between keeps it wakeable (HM-15a: a
    // thread the hub woke last is not woken again).
    world.client.done("decision.record", json!({ "project": p.project, "title": "Landing page table", "statement": LANDING, "supersedes": p.decision }));
    world.take_turn(&p.page, 0).await;
    world.end(&p.page).await;
    world.run(&p.page, "Carry on with the table").await;
    world.end(&p.page).await;
    world.clock.advance(10 * MINUTE);
    let text = LANDING;
    let rule = world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": p.project }, "text": text, "origin": world.said(text) }));
    world.take_turn(&p.page, 2).await;
    world.end(&p.page).await;
    world.run(&p.page, "Carry on with the table").await;
    world.end(&p.page).await;
    world.clock.advance(10 * MINUTE);
    let edited = "The landing page table quotes the Pro tier at $45 per month, billed yearly";
    world.client.done("rule.edit", json!({ "rule": rule, "text": edited, "origin": world.said(edited) }));
    world.take_turn(&p.page, 4).await;
    world.end(&p.page).await;
    world.quiet().await;
    assert!(world.turns_of(&chat).is_empty(), "the customer's conversation was woken");
    assert_eq!(world.stale_bytes(&chat), 0);

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_from_where_a_thread_may_not_see_is_never_told_to_it() {
    let mut world = World::start("reactive-stale-work-walls").await;
    let p = pricing(&mut world, "Walled launch");
    world.run(&p.deck, "Build the sales deck").await;
    world.quiet().await;
    // A customer's conversation in the project: its siblings may not see
    // it, so a decision the owner records in it is told to none of them.
    let customer = world.client.created("contact.add", json!({ "name": "A buyer" }));
    let chat = world.thread(&p.project, "Buyer chat", "A buyer's questions", &[]);
    let contact: pill_proto::ContactId = customer.parse().unwrap();
    world.change_thread(&chat, move |row| row.origin = pill_proto::ThreadOrigin::Channel { channel: "WhatsApp".into(), contact }).await;
    world.client.done("decision.record", json!({ "project": p.project, "title": "Pro tier price", "statement": REPRICED, "supersedes": p.decision, "thread": chat }));
    world.quiet().await;
    assert_eq!(reactions(&world, &p), (0, 0, 0, 0), "told from where they may not see");
    world.end(&p.deck).await;
    let next = world.run(&p.deck, "Go on").await;
    assert!(!has_notice(next.message.context.as_deref().unwrap_or_default()), "{:?}", next.message.context);
    world.end(&p.deck).await;

    // A sealed project's thread reads neither the open project's wiki page
    // nor its deliverable, nor sees its threads: the record's walls, read
    // for the threads a change matches.
    let vault = world.project("Vault");
    let sealed = world.client.created("compartment.create", json!({ "name": "Sealed", "sealed": true }));
    world.client.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let audit = world.thread(&vault, "Audit", "The vault's own prices", &[]);
    let deliverable = world.client.done("deliverable.register", json!({ "project": p.project, "name": "Price sheet", "media_type": "application/pdf", "source": { "kind": "node", "node": world.node_id, "path": "/srv/launch/site/pricing/sheet.pdf" } }))["output"]["deliverable"]["deliverable"].as_str().expect("the deliverable's id").to_owned();
    let project: ProjectId = p.project.parse().unwrap();
    let (inside, outside) = (thread_id(&p.page), thread_id(&audit));
    let now = world.clock.now();
    let checks = world
        .hub
        .record
        .read(move |store| {
            let wiki = StaleSourceEvent::WikiChanged { slug: "pricing".into(), title: "Pricing".into(), stale_reason: None, watch_triggered: false, watch_paths: Vec::new(), source_thread: None, rev: 1 };
            let sheet = StaleSourceEvent::DeliverableChanged { id: deliverable.clone(), path: None, title: "Price sheet".into(), source_thread: None, rev: 1 };
            let from_vault = StaleSourceEvent::RuleChanged { id: "rul_x".into(), text: "Prices".into(), source_thread: Some(outside.clone()), rev: 1 };
            Ok((
                sees_source(store, &inside, &project, &wiki, now),
                sees_source(store, &outside, &project, &wiki, now),
                sees_source(store, &inside, &project, &sheet, now),
                sees_source(store, &outside, &project, &sheet, now),
                walled_targets(store, &project, &from_vault, std::slice::from_ref(&inside), now),
            ))
        })
        .await
        .unwrap();
    assert_eq!((checks.0, checks.1, checks.2, checks.3), (true, false, true, false), "wiki and deliverable walls");
    assert!(checks.4.contains(&thread_id(&p.page)), "a sealed thread's change is walled from the open project");

    world.stop().await;
}

/// A thread of `project` the member opens under `parent` (`as`: "helper"
/// or "handoff"), registered as itself. Never run.
fn child(world: &mut World, project: &str, parent: &str, as_: &str, title: &str, desc: &str, paths: &[&str]) -> String {
    let thread = world.client.created("thread.create", json!({ "title": title, "project": project, "harness": "a-harness", "parent": { "thread": parent, "as": as_ } }));
    world.as_thread(&thread).done("thread.register", json!({ "title": title, "short_desc": desc, "focus_paths": paths }));
    thread
}

/// HM-9b × straddler quarantine (Review 2 #21798 N2): a thread that
/// straddles a sealed wall sees no project's work, its own included, so a
/// member's rule added or edited, a decision or a file with no thread is
/// never told to it — steered, woken, or kept for its next turn — either
/// way across the wall: an open thread under a sealed root (helper or
/// handoff), and a sealed one under an open root. A root and a helper on
/// one side are told as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_straddler_is_never_told_its_own_projects_changes() {
    let mut world = World::start("reactive-stale-work-straddlers").await;
    let p = pricing(&mut world, "Straddled launch");
    let vault = world.project("Vault");
    let wall = world.client.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
    world.client.done("project.set_compartment", json!({ "project": vault, "compartment": wall }));
    // The machine reaches both sides of the wall, so a straddler (and the
    // vault's root) may run there: a place reaching every project reaches
    // none sealed, and a turn it does not reach waits, queued, for one.
    let places = world.client.get("rows", json!({ "kind": "place" }));
    let place = places.as_array().unwrap().iter().map(|place| &place["row"]).find(|place| place["node"].as_str() == Some(world.node_id.as_str())).and_then(|place| place["id"].as_str()).expect("the machine's place").to_owned();
    world.client.done("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": { "projects": { "kind": "only", "projects": [p.project, vault] }, "threads": { "kind": "none" } } }));
    let clauses = world.thread(&vault, "Clause review", "Contract clauses: the escrow holdback is 14 days", &["contracts/escrow.md"]);
    // (a) A sealed helper under an open root.
    let sealed_under_open = child(&mut world, &vault, &p.pricing, "helper", "Escrow, from pricing", "Contract clauses: the escrow holdback is 14 days", &["contracts/escrow.md"]);
    // (b) Two open helpers and (c) an open handoff, all under the sealed
    // root, on the very work the open page does. (A handoff's first turn
    // may wait on its distilled brief, which no model writes here: it is
    // checked against the walls directly, the helpers end to end.)
    let open_under_sealed = child(&mut world, &p.project, &clauses, "helper", "Table, from the clauses", "Landing page table: Free, Pro tier price $29 per month, Team $99", &["site/pricing/table.tsx"]);
    let copy = child(&mut world, &p.project, &clauses, "helper", "Table copy, from the clauses", "Landing page table copy quoting the Pro tier at $29 per month", &["site/pricing/copy.md"]);
    let handed = child(&mut world, &p.project, &clauses, "handoff", "Table notes, handed off", "Landing page table notes quoting the Pro tier at $29 per month", &["site/pricing/notes.md"]);
    // (d) An open helper under an open root: a control.
    let open_under_open = child(&mut world, &p.project, &p.pricing, "helper", "Proofs, from pricing", "Landing page table: Free, Pro tier price $29 per month, Team $99", &["site/pricing/proof.md"]);

    // The premise: each straddles, each control does not, and the rule's
    // words match the straddlers as surely as the page.
    let (open, sealed): (ProjectId, ProjectId) = (p.project.parse().unwrap(), vault.parse().unwrap());
    let straddlers = [thread_id(&sealed_under_open), thread_id(&open_under_sealed), thread_id(&copy), thread_id(&handed)];
    let controls = [(thread_id(&p.page), open.clone()), (thread_id(&open_under_open), open.clone()), (thread_id(&clauses), sealed.clone())];
    let now = world.clock.now();
    let (ss, cc) = (straddlers.clone(), controls.clone());
    let (straddling, controlled) = world
        .hub
        .record
        .read(move |store| {
            let straddles = |id: &ThreadId| store.straddles(&store.find::<pill_proto::Thread>(id.as_str()).unwrap().unwrap()).unwrap();
            Ok((ss.iter().map(straddles).collect::<Vec<_>>(), cc.iter().map(|(id, _)| straddles(id)).collect::<Vec<_>>()))
        })
        .await
        .unwrap();
    assert_eq!((straddling, controlled), (vec![true; 4], vec![false; 3]), "the premise: who straddles");
    let (of, said) = (open.clone(), StaleSourceEvent::RuleChanged { id: "rul_landing".into(), text: LANDING.into(), source_thread: None, rev: 1 });
    let view = world.hub.record.read(move |store| project_view(store, &of, now)).await.unwrap();
    let ctx = PlanContext { project: &open, project_folders: &view.folders, source_label: "the owner", policy: ReactivePolicy::default(), now };
    let ranked: Vec<ThreadId> = rank(&ctx, &said, &view.candidates).into_iter().map(|(m, _)| m.thread_id).collect();
    for thread in [&p.page, &open_under_sealed, &copy, &handed, &open_under_open] {
        assert!(ranked.contains(&thread_id(thread)), "the premise: the rule matches {thread}: {ranked:?}");
    }

    // The walls, kind by kind, of a member's change with no thread.
    let ghost: ThreadId = IdGen::new().id(9);
    let (ss, cc) = (straddlers.clone(), controls.clone());
    let (o, s) = (open.clone(), sealed.clone());
    let walls = world
        .hub
        .record
        .read(move |store| {
            let sources = [
                StaleSourceEvent::RuleChanged { id: "rul_x".into(), text: LANDING.into(), source_thread: None, rev: 1 },
                StaleSourceEvent::DecisionChanged { id: "dec_x".into(), title: "Landing page table".into(), statement: LANDING.into(), supersedes: None, decided_by: DecidedBy::Owner, source_thread: None, rev: 1 },
                StaleSourceEvent::FileChanged { path: "site/pricing/table.tsx".into(), source_thread: None, rev: 1 },
            ];
            let mut leaks = Vec::new();
            for source in &sources {
                for (target, project) in ss.iter().map(|t| (t, &o)).chain(ss.iter().map(|t| (t, &s))) {
                    if sees_source(store, target, project, source, now) {
                        leaks.push(format!("{target} sees {:?}", source.kind()));
                    }
                }
                for (target, project) in &cc {
                    if !sees_source(store, target, project, source, now) {
                        leaks.push(format!("control {target} is walled from {:?}", source.kind()));
                    }
                }
                if sees_source(store, &ghost, &o, source, now) {
                    leaks.push(format!("an unknown thread sees {:?}", source.kind()));
                }
            }
            let targets: Vec<ThreadId> = ss.iter().cloned().chain(cc.iter().map(|(t, _)| t.clone())).collect();
            let walled = walled_targets(store, &o, &sources[0], &targets, now);
            Ok((leaks, walled))
        })
        .await
        .unwrap();
    assert!(walls.0.is_empty(), "{:?}", walls.0);
    assert_eq!(walls.1, straddlers.iter().cloned().collect::<HashSet<_>>(), "walled: the straddlers alone");

    // End to end: one open helper under the sealed root runs (a leak would
    // steer it), the other rests (a leak would wake it). The owner's rule, added then
    // edited, and a decision with no thread: the page is woken each time
    // (a member's turn between keeps it wakeable, HM-15a), the open helper
    // under the open root on the first; the straddlers never.
    world.run(&copy, "Carry on with the copy").await;
    world.quiet().await;
    world.clock.advance(10 * MINUTE);
    let rule = world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": p.project }, "text": LANDING, "origin": world.said(LANDING) }));
    let turn = world.take_turn(&p.page, 0).await;
    assert!(turn.message.text.contains("A project rule changed"), "{}", turn.message.text);
    world.take_turn(&open_under_open, 0).await;
    world.end(&p.page).await;
    world.end(&open_under_open).await;
    member_turn(&mut world, &p.page).await;
    world.clock.advance(10 * MINUTE);
    let edited = "The landing page table quotes the Pro tier at $45 per month, billed yearly";
    world.client.done("rule.edit", json!({ "rule": rule, "text": edited, "origin": world.said(edited) }));
    world.take_turn(&p.page, 2).await;
    world.end(&p.page).await;
    member_turn(&mut world, &p.page).await;
    world.clock.advance(10 * MINUTE);
    world.client.done("decision.record", json!({ "project": p.project, "title": "Landing page table", "statement": LANDING, "supersedes": p.decision }));
    world.take_turn(&p.page, 4).await;
    world.end(&p.page).await;
    world.quiet().await;
    assert!(world.turns_of(&open_under_sealed).is_empty(), "the open helper under the sealed root was woken");
    assert_eq!(world.turns_of(&copy).len(), 1, "the running helper under the sealed root was woken");
    let steered = world.steers_of(&copy).iter().filter(|s| has_notice(&s.message.text)).count();
    assert_eq!(steered, 0, "the running helper under the sealed root was steered");
    for thread in [&open_under_sealed, &copy] {
        assert_eq!(world.stale_bytes(thread), 0, "{thread} was told");
    }
    // Nor kept for their next turns.
    world.end(&copy).await;
    for thread in [&open_under_sealed, &copy] {
        let next = member_turn(&mut world, thread).await;
        assert!(!has_notice(next.message.context.as_deref().unwrap_or_default()), "{thread}: {:?}", next.message.context);
    }

    // The sealed side: the owner's rule in the vault wakes its root, never
    // the sealed helper under the open root.
    world.clock.advance(10 * MINUTE);
    let text = "Contract clauses: the escrow holdback is now 30 days";
    // The premise: the vault rule's words match the sealed helper as surely
    // as the vault's root.
    let (of, said) = (sealed.clone(), StaleSourceEvent::RuleChanged { id: "rul_escrow".into(), text: text.into(), source_thread: None, rev: 1 });
    let now = world.clock.now();
    let view = world.hub.record.read(move |store| project_view(store, &of, now)).await.unwrap();
    let ctx = PlanContext { project: &sealed, project_folders: &view.folders, source_label: "the owner", policy: ReactivePolicy::default(), now };
    let ranked: Vec<ThreadId> = rank(&ctx, &said, &view.candidates).into_iter().map(|(m, _)| m.thread_id).collect();
    for thread in [&clauses, &sealed_under_open] {
        assert!(ranked.contains(&thread_id(thread)), "the premise: the vault rule matches {thread}: {ranked:?}");
    }
    world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": vault }, "text": text, "origin": world.said(text) }));
    let turn = world.take_turn(&clauses, 0).await;
    assert!(turn.message.text.contains("A project rule changed"), "{}", turn.message.text);
    world.end(&clauses).await;
    world.quiet().await;
    assert!(world.turns_of(&sealed_under_open).is_empty(), "the sealed helper under the open root was woken");
    assert_eq!(world.stale_bytes(&sealed_under_open), 0);
    let next = member_turn(&mut world, &sealed_under_open).await;
    assert!(!has_notice(next.message.context.as_deref().unwrap_or_default()), "{:?}", next.message.context);

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn walled_matches_leave_the_plan_without_making_a_match_of_anyone_else() {
    let mut world = World::start("reactive-stale-work-rerank").await;
    let project = world.project("Orchard");
    // Two threads the change matches on rare words, both walled from where
    // it came from; a third shares a word with them that is common while
    // they count (four of the five threads say it: more than three
    // quarters), and would match only were they left out of the weights.
    // The fourth says that word alone and matches either way never.
    let a = world.thread(&project, "Kiwifruit zebrafish", "Kiwifruit and zebrafish yakitori notes", &[]);
    let b = world.thread(&project, "Zebrafish yakitori", "Kiwifruit zebrafish yakitori plans", &[]);
    let c = world.thread(&project, "Quokka kiwifruit", "Kiwifruit quokka survey", &[]);
    let d = world.thread(&project, "Alpha", "Unrelated alpha kiwifruit work", &[]);
    let e = world.thread(&project, "Beta", "Unrelated beta work", &[]);
    let customer = world.client.created("contact.add", json!({ "name": "A grower" }));
    let chat = world.thread(&project, "Grower chat", "A grower's questions", &[]);
    let contact: pill_proto::ContactId = customer.parse().unwrap();
    world.change_thread(&chat, move |row| row.origin = pill_proto::ThreadOrigin::Channel { channel: "WhatsApp".into(), contact }).await;

    // The scenario is real: ranked again without the walled two, the third
    // is a match; ranked with them, it is not.
    let statement = "Kiwifruit zebrafish yakitori quokka is now $39";
    let source = StaleSourceEvent::DecisionChanged { id: "dec_orchard".into(), title: "Kiwifruit zebrafish yakitori quokka".into(), statement: statement.into(), supersedes: None, decided_by: DecidedBy::Owner, source_thread: Some(thread_id(&chat)), rev: 1 };
    let (of, now, said) = (project.parse::<ProjectId>().unwrap(), world.clock.now(), source.clone());
    let view = world.hub.record.read(move |store| project_view(store, &of, now)).await.unwrap();
    let of: ProjectId = project.parse().unwrap();
    let ctx = PlanContext { project: &of, project_folders: &view.folders, source_label: "the owner", policy: ReactivePolicy::default(), now };
    let first: Vec<ThreadId> = rank(&ctx, &said, &view.candidates).into_iter().map(|(m, _)| m.thread_id).collect();
    assert!(first.contains(&thread_id(&a)) && first.contains(&thread_id(&b)) && !first.contains(&thread_id(&c)) && !first.contains(&thread_id(&d)), "{first:?}");
    let without: Vec<_> = view.candidates.iter().filter(|t| t.thread_id != thread_id(&a) && t.thread_id != thread_id(&b)).cloned().collect();
    let second: Vec<ThreadId> = rank(&ctx, &said, &without).into_iter().map(|(m, _)| m.thread_id).collect();
    assert!(second.contains(&thread_id(&c)) && !second.contains(&thread_id(&d)), "re-ranked, the third would match: {second:?}");

    // The owner records it in the grower's conversation: no work thread may
    // see that, and none is told, the third included.
    world.client.done("decision.record", json!({ "project": project, "title": "Kiwifruit zebrafish yakitori quokka", "statement": statement, "thread": chat }));
    world.quiet().await;
    for thread in [&a, &b, &c, &d, &e] {
        assert!(world.turns_of(thread).is_empty(), "{thread} was woken");
    }

    world.stop().await;
}

// ========================================================= finished work

/// HM-11 (#21999, #22001): a thread that registered itself finished, at
/// rest, is never woken by a change bearing on its work: it is told once on
/// its next turn instead, while a thread still open is woken as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_thread_is_told_on_its_next_turn_never_woken() {
    let mut world = World::start("reactive-stale-work-finished").await;
    let p = pricing(&mut world, "Finished launch");
    let faq = world.thread(&p.project, "Help centre", "Frequently asked questions quoting the Pro tier price per month", &["site/pricing/faq.md"]);
    // The page's work is done: it says so, in its own words (a finish
    // with nothing changed writes no revision of its own).
    world.as_thread(&p.page).done("thread.register", json!({ "title": "Pricing page", "short_desc": "Done: landing page table shipped with Free, Pro tier price $29 per month, Team $99", "focus_paths": ["site/pricing/table.tsx"], "reason": "finish" }));
    let page = thread_id(&p.page);
    let history = world.hub.record.read(move |store| store.registration_history(&page)).await.unwrap();
    assert_eq!(history.last().map(|revision| revision.reason), Some(pill_proto::RegReason::Finish), "{history:?}");
    world.quiet().await;

    // Its own file is checked (an exact path of its) and the price changes
    // (its topic): the FAQ, open, is woken; the finished page by neither.
    world.clock.advance(10 * MINUTE);
    world.client.done("wiki.check_watch_paths", json!({ "project": p.project, "paths": ["site/pricing/table.tsx"] }));
    reprice(&mut world, &p);
    world.take_turn(&faq, 0).await;
    world.quiet().await;
    world.end(&faq).await;
    world.quiet().await;
    assert!(world.turns_of(&p.page).is_empty(), "the finished page was woken");
    assert_eq!(world.stale_bytes(&p.page), 0);

    // Its next turn is told.
    let next = world.run(&p.page, "One more change to the table").await;
    let context = next.message.context.clone().unwrap_or_default();
    assert!(has_notice(&context), "{context}");
    assert!(told(&context) <= ADVISORY_MOST, "{}", told(&context));
    world.end(&p.page).await;

    world.stop().await;
}

/// HM-11b (HM-11 Review 1 R1): a thread that says it finished with nothing
/// else changed (the same title, words and paths) is finished all the
/// same: its finish is a revision of its own, and a change bearing on its
/// work never wakes it, while an open thread is woken as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finish_with_nothing_changed_still_keeps_the_thread_from_being_woken() {
    let mut world = World::start("reactive-stale-work-finished-same").await;
    let p = pricing(&mut world, "Finished as it was");
    let page = thread_id(&p.page);
    let read = page.clone();
    let before = world.hub.record.read(move |store| store.registration(&read)).await.unwrap().expect("registered");
    let said = world.as_thread(&p.page).done("thread.register", json!({ "title": "Pricing page", "short_desc": "Landing page table: Free, Pro tier price $29 per month, Team $99", "focus_paths": ["site/pricing/table.tsx"], "reason": "finish" }));
    assert_eq!(said["output"]["changed"], json!(true), "{said}");
    let read = page.clone();
    let after = world.hub.record.read(move |store| store.registration(&read)).await.unwrap().expect("registered");
    assert_eq!(after.revision_count, before.revision_count + 1);
    let read = page.clone();
    let summary = world.hub.record.read(move |store| store.registration_summary(&read)).await.unwrap();
    assert_eq!(summary.latest_reason, Some(pill_proto::RegReason::Finish));
    world.quiet().await;

    // The price changes: the deck, open and at rest, is woken; the page,
    // finished, is not.
    world.clock.advance(10 * MINUTE);
    reprice(&mut world, &p);
    world.take_turn(&p.deck, 0).await;
    world.quiet().await;
    world.end(&p.deck).await;
    world.quiet().await;
    assert!(world.turns_of(&p.page).is_empty(), "the finished page was woken");
    assert_eq!(world.stale_bytes(&p.page), 0);

    // Its next turn is told.
    let next = world.run(&p.page, "One more change to the table").await;
    let context = next.message.context.clone().unwrap_or_default();
    assert!(has_notice(&context), "{context}");
    world.end(&p.page).await;

    world.stop().await;
}

// ============================================================== long idle

const DAY: i64 = 24 * 60 * MINUTE;

/// Sets `thread`'s last turn as ended at `at`: its own last turn, moved,
/// or one of its own that completed, for a thread that never had one.
async fn last_turn_at(world: &World, thread: &str, at: i64) {
    world
        .change_thread(thread, move |row| {
            row.last_turn = Some(match row.last_turn.take() {
                Some(own) => pill_proto::TurnOver { at, ..own },
                None => pill_proto::TurnOver { turn: IdGen::new().id(at), how: pill_proto::HowEnded::Completed, reason: None, at, tried: Vec::new() },
            });
        })
        .await;
}

/// A turn of `thread` taken and ended, as its node ends it.
async fn ended_turn(world: &mut World, thread: &str) -> pill_proto::TurnOver {
    world.run(thread, "Get on with it").await;
    world.end(thread).await;
    let key = thread.to_owned();
    let row = world.hub.record.read(move |store| store.find::<pill_proto::Thread>(&key)).await.unwrap().expect("the thread's row");
    row.last_turn.expect("its turn ended")
}

/// HM-11b (#22421): a thread at rest for over a day since its last turn,
/// holding no claim, is not woken by a change bearing on its work: it is
/// told once on its next turn, while an open thread is woken as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_resting_over_a_day_is_told_on_its_next_turn_never_woken() {
    let mut world = World::start("reactive-stale-work-long-idle").await;
    let p = pricing(&mut world, "Long rest");
    ended_turn(&mut world, &p.page).await;
    last_turn_at(&world, &p.page, world.clock.now() - DAY - MINUTE).await;
    world.quiet().await;
    let (of, now) = (p.project.parse::<ProjectId>().unwrap(), world.clock.now());
    let view = world.hub.record.read(move |store| project_view(store, &of, now)).await.unwrap();
    let rested = |id: &str| view.candidates.iter().find(|c| c.thread_id == thread_id(id)).map(|c| c.is_long_idle);
    assert_eq!((rested(&p.page), rested(&p.deck)), (Some(true), Some(false)), "never had a turn, never long idle");

    world.clock.advance(MINUTE);
    reprice(&mut world, &p);
    world.take_turn(&p.deck, 0).await;
    world.quiet().await;
    world.end(&p.deck).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), 1, "the long-idle page was woken");
    assert_eq!(world.stale_bytes(&p.page), 0);

    // Told once on its next turn: by its pulse delta naming the decision,
    // else by the advisory.
    let next = world.run(&p.page, "Back on the table").await;
    let context = next.message.context.clone().unwrap_or_default();
    let by_delta = context.find(DELTA_HEAD).is_some_and(|at| context[at..].contains(REPRICED));
    assert!(by_delta != has_notice(&context), "told once, by the delta or the advisory: {context}");
    world.end(&p.page).await;

    world.stop().await;
}

/// HM-11b (#22421): what keeps a long rest wakeable, as `project_view`
/// reads it: a live claim of its own or its parent's (a helper works under
/// it), or a last turn within the day. And a thread that registered itself
/// with no paths keeps none: the task paths it was dispatched with never
/// match a file again, while one that never said so still matches by them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_or_a_recent_turn_keeps_a_long_rest_wakeable_and_no_paths_said_is_kept() {
    let mut world = World::start("reactive-stale-work-long-idle-view").await;
    let project = world.project("Orchard");
    let rested = world.thread(&project, "Rested", "Pruning the pear rows", &[]);
    let holder = world.thread(&project, "Holder", "Grafting the apple rows", &[]);
    let recent = world.thread(&project, "Recent", "Mulching the plum rows", &[]);
    let never = world.thread(&project, "Never", "Netting the cherry rows", &[]);
    ended_turn(&mut world, &rested).await;
    let helper = world.as_thread(&holder).created("thread.create", json!({ "title": "Graft tests", "project": project, "harness": "a-harness", "parent": { "thread": holder, "as": "helper" } }));
    world.quiet().await;
    let now = world.clock.now();
    // Rested over a day: `expired` once held a claim whose lease has run
    // out, which keeps nothing.
    let expired = world.thread(&project, "Expired", "Thinning the fig rows", &[]);
    for thread in [&rested, &holder, &helper, &expired] {
        last_turn_at(&world, thread, now - DAY - MINUTE).await;
    }
    last_turn_at(&world, &recent, now - DAY + 10 * MINUTE).await;
    let item = world.client.done("item.file", json!({ "project": project, "title": "Graft the apple rows", "auto_dispatch": false, "claim": { "thread": holder, "lease": 3_600_000 } }));
    assert!(item["output"]["item"].is_string(), "{item}");
    let lapsed = world.client.done("item.file", json!({ "project": project, "title": "Thin the fig rows", "auto_dispatch": false, "claim": { "thread": expired, "lease": MINUTE } }));
    assert!(lapsed["output"]["item"].is_string(), "{lapsed}");
    world.clock.advance(2 * MINUTE);

    // Dispatched with a task's paths: one says itself it works on none, one
    // never registered, one the hub alone registered (with none, from its
    // first message), one registered its own.
    let reviewer = world.thread(&project, "Reviewer", "Reading the graft diff only", &[]);
    let unregistered = world.client.created("thread.create", json!({ "title": "Dispatched", "project": project, "harness": "a-harness" }));
    let by_hub = world.client.created("thread.create", json!({ "title": "Started", "project": project, "harness": "a-harness" }));
    world.run(&by_hub, "Label the medlar saplings").await;
    world.end(&by_hub).await;
    let id = thread_id(&by_hub);
    let summary = world.hub.record.read(move |store| store.registration_summary(&id)).await.unwrap();
    assert_eq!((summary.has_non_hub_revision, summary.latest_reason), (false, Some(pill_proto::RegReason::Initial)), "registered by the hub alone");
    let worker = world.thread(&project, "Worker", "Grafting the quince rows", &["orchard/quince.md"]);
    for thread in [&reviewer, &unregistered, &by_hub, &worker] {
        world.change_thread(thread, |row| row.paths = vec!["orchard/apple/grafts.md".into()]).await;
    }

    let (of, now) = (project.parse::<ProjectId>().unwrap(), world.clock.now());
    let view = world.hub.record.read(move |store| project_view(store, &of, now)).await.unwrap();
    let of_thread = |id: &str| view.candidates.iter().find(|c| c.thread_id == thread_id(id)).unwrap_or_else(|| panic!("{id} is not a candidate")).clone();
    assert!(of_thread(&rested).is_long_idle, "over a day, no claim");
    assert!(!of_thread(&holder).is_long_idle, "its own live claim");
    assert!(!of_thread(&helper).is_long_idle, "its parent's live claim");
    assert!(!of_thread(&recent).is_long_idle, "within the day");
    assert!(!of_thread(&never).is_long_idle, "never had a turn");
    assert!(of_thread(&expired).is_long_idle, "a claim whose lease ran out keeps nothing");

    assert!(of_thread(&reviewer).focus_paths.is_empty(), "{:?}", of_thread(&reviewer).focus_paths);
    assert_eq!(of_thread(&unregistered).focus_paths, ["orchard/apple/grafts.md"]);
    assert_eq!(of_thread(&by_hub).focus_paths, ["orchard/apple/grafts.md"], "the hub's registration with none says nothing of its paths");
    assert_eq!(of_thread(&worker).focus_paths, ["orchard/quince.md", "orchard/apple/grafts.md"]);
    let source = StaleSourceEvent::FileChanged { path: "orchard/apple/grafts.md".into(), source_thread: Some(thread_id(&rested)), rev: 1 };
    let of: ProjectId = project.parse().unwrap();
    let ctx = PlanContext { project: &of, project_folders: &view.folders, source_label: "Rested", policy: ReactivePolicy::default(), now };
    let matched: Vec<ThreadId> = rank(&ctx, &source, &view.candidates).into_iter().map(|(m, _)| m.thread_id).collect();
    assert!(matched.contains(&thread_id(&unregistered)) && matched.contains(&thread_id(&by_hub)) && matched.contains(&thread_id(&worker)), "{matched:?}");
    assert!(!matched.contains(&thread_id(&reviewer)), "the reviewer said it works on no paths: {matched:?}");

    world.stop().await;
}

// ============================================ failed before it ever began

/// Sets `thread`'s only turn as failed at `at` before its harness began
/// one: nothing of it written (no piece, no last piece's time), as a start
/// that found no node, sandbox or worktree leaves it.
async fn failed_before_it_began(world: &World, thread: &str, at: i64) {
    world
        .change_thread(thread, move |row| {
            row.last_seq = 0;
            row.last_at = None;
            row.last_turn = Some(pill_proto::TurnOver { turn: IdGen::new().id(at), how: pill_proto::HowEnded::Failed, reason: Some("its sandbox could not be made ready".into()), at, tried: Vec::new() });
        })
        .await;
}

/// A message of the hub's put in `thread`'s queue, as one refused there
/// (its start failed) stays.
async fn queued_still(world: &World, thread: &str, id: &str, at: i64) {
    let message: pill_proto::QueuedMessage = serde_json::from_value(json!({ "id": id, "text": "Carry on", "by": Actor::Hub, "at": at })).expect("a queued message");
    world.change_thread(thread, move |row| row.queued.push(message)).await;
}

/// Stuck-queued (itm_01MA6ZX512G687509TRC4M9AV2) P2, as `project_view`
/// and `turn_end_wake_target` read it: a thread at rest whose only turn
/// failed before its harness began one is never woken, however recent its
/// failure and whatever claim it holds, while one that ran before its turn
/// failed still is; a thread that never had a turn ages from when it was
/// made, kept wakeable by a live claim or by being made within the day; and
/// one at rest with a message queued still is never woken behind it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_whose_only_turn_failed_before_it_began_is_never_woken_and_one_that_ran_still_is() {
    let mut world = World::start("reactive-stale-work-failed-never-started").await;
    let project = world.project("Greenhouse");
    // Made over a day before the rest, never turned.
    let old = world.thread(&project, "Old", "Potting the basil trays", &[]);
    let old_claimed = world.thread(&project, "Old claimed", "Potting the thyme trays", &[]);
    world.clock.advance(DAY + MINUTE);
    let fresh = world.thread(&project, "Fresh", "Potting the mint trays", &[]);
    let failed = world.thread(&project, "Failed", "Potting the sage trays", &[]);
    let ran = world.thread(&project, "Ran", "Potting the dill trays", &[]);
    let waiting = world.thread(&project, "Waiting", "Potting the chive trays", &[]);
    let parked = world.thread(&project, "Parked", "Potting the parsley trays", &[]);
    world.quiet().await;
    let now = world.clock.now();
    failed_before_it_began(&world, &failed, now - MINUTE).await;
    // Cut before its harness began it, parked to be tried again (its
    // sandbox not reached): as one that failed so.
    world
        .change_thread(&parked, move |row| {
            row.last_seq = 0;
            row.last_at = None;
            row.last_turn = Some(pill_proto::TurnOver { turn: IdGen::new().id(now - MINUTE), how: pill_proto::HowEnded::Interrupted, reason: Some("the sandbox said no hello in time".into()), at: now - MINUTE, tried: Vec::new() });
        })
        .await;
    world
        .change_thread(&ran, move |row| {
            row.last_seq = 4;
            row.last_at = Some(now - 2 * MINUTE);
            row.last_turn = Some(pill_proto::TurnOver { turn: IdGen::new().id(now - 3 * MINUTE), how: pill_proto::HowEnded::Failed, reason: Some("the harness crashed".into()), at: now - MINUTE, tried: Vec::new() });
        })
        .await;
    queued_still(&world, &waiting, "refused-1", now - MINUTE).await;
    for (thread, title) in [(&failed, "Pot the sage"), (&old_claimed, "Pot the thyme")] {
        let item = world.client.done("item.file", json!({ "project": project, "title": title, "auto_dispatch": false, "claim": { "thread": thread, "lease": 3_600_000 } }));
        assert!(item["output"]["item"].is_string(), "{item}");
    }

    let view = view_of(&world, &project).await;
    let of = |id: &str| candidate_of(&view, id);
    let failed_now = of(&failed);
    assert!(failed_now.is_failed_never_started, "failed before it began, recent and claimed: {failed_now:?}");
    assert!(!failed_now.is_long_idle && !failed_now.is_finished && !failed_now.is_running, "{failed_now:?}");
    assert!(of(&parked).is_failed_never_started, "cut before it began, parked to be tried again: {:?}", of(&parked));
    let ran_now = of(&ran);
    assert!(!ran_now.is_failed_never_started && !ran_now.is_long_idle, "it ran before its turn failed: {ran_now:?}");
    assert!(of(&old).is_long_idle, "made over a day ago, never turned, no claim");
    assert!(!of(&old_claimed).is_long_idle, "never turned, holding a live claim");
    assert!(!of(&fresh).is_long_idle, "never turned, made within the day");
    for id in [&old, &old_claimed, &fresh, &waiting] {
        assert!(!of(id).is_failed_never_started, "{id}: never had a turn, or none failed");
    }
    assert!(view.queued.contains(&thread_id(&waiting)), "at rest with a message queued still: {:?}", view.queued);
    for id in [&failed, &ran, &fresh, &old] {
        assert!(!view.queued.contains(&thread_id(id)), "{id}: nothing queued");
    }

    // A turn-end wake: never the one that failed before it began.
    let target = |thread: &str| {
        let (record, thread) = (world.hub.record.clone(), thread_id(thread));
        let source = StaleSourceEvent::RuleChanged { id: "rul_x".into(), text: "Pot in peat-free compost".into(), source_thread: None, rev: 1 };
        async move { record.read(move |store| turn_end_wake_target(store, &thread, &[source], now)).await.unwrap() }
    };
    assert_eq!(target(&failed).await, None, "failed before it began");
    assert!(target(&ran).await.is_some(), "it ran: still wakeable");
    assert_eq!(target(&waiting).await, None, "a message queued still");

    world.stop().await;
}

/// Stuck-queued P2, end to end: a change that would wake a page at rest
/// whose only turn failed before it began tells it on its next turn
/// instead: no stale-work message is queued behind its failed start, while
/// the deck it also bears on is woken as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_never_queues_a_stale_work_wake_onto_a_thread_that_failed_before_it_began() {
    let mut world = World::start("reactive-stale-work-failed-never-woken").await;
    let p = pricing(&mut world, "Dead start");
    world.quiet().await;
    failed_before_it_began(&world, &p.page, world.clock.now()).await;
    world.clock.advance(MINUTE);
    reprice(&mut world, &p);
    let woken = world.take_turn(&p.deck, 0).await;
    assert!(has_notice(&woken.message.text), "the deck is woken as before: {}", woken.message.text);
    world.quiet().await;
    world.end(&p.deck).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), 0, "the page that failed before it began was woken");
    let queued = world.row(&p.page)["queued"].to_string();
    assert!(!queued.contains(STALE), "a stale-work message queued behind its failed start: {queued}");

    world.stop().await;
}

/// Stuck-queued P2, end to end: a change that would wake a page at rest
/// with a message queued still (one refused there, its start failed)
/// tells it on its next turn instead: no stale-work message is queued
/// behind the one waiting, its queue keeps that one alone, and its next
/// turn is told the change, while the deck it also bears on is woken as
/// before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_tells_a_thread_at_rest_with_a_message_queued_still_on_its_next_turn_never_waking_it() {
    let mut world = World::start("reactive-stale-work-queued-still").await;
    let p = pricing(&mut world, "Queued still");
    world.quiet().await;
    let page_state = world.state(&p.page);
    assert_ne!(page_state, "running", "the page rests");
    assert_ne!(page_state, "queued", "the page rests, not waiting its turn");
    queued_still(&world, &p.page, "refused-1", world.clock.now()).await;
    world.clock.advance(MINUTE);
    reprice(&mut world, &p);
    let woken = world.take_turn(&p.deck, 0).await;
    assert!(has_notice(&woken.message.text), "the deck is woken as before: {}", woken.message.text);
    world.quiet().await;
    world.end(&p.deck).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), 0, "the page with a message queued still was woken");
    let page = world.row(&p.page);
    let queued = page["queued"].as_array().cloned().unwrap_or_default();
    assert_eq!(queued.len(), 1, "its queue keeps the one waiting alone: {queued:?}");
    assert_eq!(queued[0]["id"], "refused-1", "{queued:?}");
    assert!(!page["queued"].to_string().contains(STALE), "a stale-work message queued behind the one waiting: {}", page["queued"]);

    // The one waiting let go, its next turn is told the change once: by
    // its pulse delta naming the decision, else by the advisory; never as
    // a wake's message.
    world.change_thread(&p.page, |row| row.queued.clear()).await;
    let next = world.run(&p.page, "Where are we?").await;
    let context = next.message.context.clone().unwrap_or_default();
    let by_delta = context.find(DELTA_HEAD).is_some_and(|at| context[at..].contains(REPRICED));
    assert!(by_delta != has_notice(&context), "told once on its next turn, by the delta or the advisory: {context}");
    assert!(!has_notice(&next.message.text), "told as context, not a wake: {}", next.message.text);
    world.end(&p.page).await;

    world.stop().await;
}

// ======================================================= wake herd guard

/// The view of `project` as `project_view` reads it now.
async fn view_of(world: &World, project: &str) -> pill_hub::stale_work::ProjectView {
    let (of, now) = (project.parse::<ProjectId>().unwrap(), world.clock.now());
    world.hub.record.read(move |store| project_view(store, &of, now)).await.unwrap()
}

fn candidate_of(view: &pill_hub::stale_work::ProjectView, thread: &str) -> pill_hub::stale_work::StaleCandidateThread {
    view.candidates.iter().find(|c| c.thread_id == thread_id(thread)).unwrap_or_else(|| panic!("{thread} is not a candidate")).clone()
}

/// HM-15a (D1): a worker at rest whose claim has ended (its item closed or
/// dropped, its claim let go or lapsed), holding no live claim of its own
/// or through an ancestor, is finished: a change bearing on its work is
/// told on its next turn, never waking it. A thread holding a live claim,
/// a helper working under one, one that holds another item now, a
/// discussion that never claimed, and one that closed an item but whose
/// last turn is a member's (Review 1 Minor 2) are woken as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_whose_claim_ended_is_finished_and_never_woken() {
    let mut world = World::start("reactive-stale-work-claim-ended").await;
    let project = world.project("Vineyard");
    const PLAN: &str = "vineyard/rows/plan.md";
    let thread = |world: &mut World, title: &str| world.thread(&project, title, "Working the vineyard rows", &[PLAN]);
    let closed = thread(&mut world, "Closed worker");
    let dropped = thread(&mut world, "Dropped worker");
    let released = thread(&mut world, "Released worker");
    let lapsed = thread(&mut world, "Lapsed worker");
    let holder = thread(&mut world, "Holder");
    let moved_on = thread(&mut world, "Moved on");
    let chatter = thread(&mut world, "Chatter");
    let discussion = thread(&mut world, "Discussion");
    let helper = world.as_thread(&holder).created("thread.create", json!({ "title": "Row tests", "project": project, "harness": "a-harness", "parent": { "thread": holder, "as": "helper" } }));
    world.change_thread(&helper, |row| row.paths = vec![PLAN.into()]).await;
    let claimed = |world: &mut World, title: &str, thread: &str, lease: i64| -> String {
        let filed = world.client.done("item.file", json!({ "project": project, "title": title, "auto_dispatch": false, "claim": { "thread": thread, "lease": lease } }));
        filed["output"]["item"].as_str().unwrap_or_else(|| panic!("{filed}")).to_owned()
    };
    let done = claimed(&mut world, "Prune row one", &closed, 3_600_000);
    world.client.done("item.close", json!({ "item": done, "proof": { "kind": "manual", "note": "Pruned." } }));
    let gone = claimed(&mut world, "Prune row two", &dropped, 3_600_000);
    world.client.done("item.drop", json!({ "item": gone, "note": "Not owed after all." }));
    let let_go = claimed(&mut world, "Prune row three", &released, 3_600_000);
    world.client.done("item.release", json!({ "item": let_go }));
    claimed(&mut world, "Prune row four", &lapsed, MINUTE);
    claimed(&mut world, "Graft row five", &holder, 10 * 3_600_000);
    let earlier = claimed(&mut world, "Prune row six", &moved_on, 3_600_000);
    world.client.done("item.close", json!({ "item": earlier, "proof": { "kind": "manual", "note": "Pruned." } }));
    claimed(&mut world, "Graft row seven", &moved_on, 10 * 3_600_000);
    let talked = claimed(&mut world, "Prune row eight", &discussion, 3_600_000);
    world.client.done("item.close", json!({ "item": talked, "proof": { "kind": "manual", "note": "Pruned." } }));
    member_turn(&mut world, &discussion).await;
    world.clock.advance(2 * MINUTE);
    world.quiet().await;

    let view = view_of(&world, &project).await;
    for ended in [&closed, &dropped, &released, &lapsed] {
        assert!(candidate_of(&view, ended).is_finished, "{ended}: its claim ended");
    }
    for open in [&holder, &helper, &moved_on, &chatter, &discussion] {
        assert!(!candidate_of(&view, open).is_finished, "{open}: a live claim, its parent's, none ever, or a member's turn last");
    }

    // A change to the file they all work on wakes the open ones alone (as
    // many as their project's share of the burst, HM-15b: the fifth is
    // told next turn for the cap, never as finished).
    let of: ProjectId = project.parse().unwrap();
    let source = StaleSourceEvent::FileChanged { path: PLAN.into(), source_thread: None, rev: 1 };
    let ctx = PlanContext { project: &of, project_folders: &view.folders, source_label: "the owner", policy: ReactivePolicy::default(), now: world.clock.now() };
    let plan = StaleWorkPlanner::plan(&ctx, &source, &view.candidates, &StaleDispatchGuard::new());
    for ended in [&closed, &dropped, &released, &lapsed] {
        let told = plan.for_thread(&thread_id(ended)).unwrap_or_else(|| panic!("{ended} is told: {plan:?}"));
        assert!(matches!(told.action, ReactiveAction::QueueNextTurnAdvisory { .. }), "{ended}: {told:?}");
    }
    for open in [&holder, &helper, &moved_on, &chatter, &discussion] {
        let woken = plan.for_thread(&thread_id(open)).unwrap_or_else(|| panic!("{open} is told: {plan:?}"));
        assert!(matches!(woken.action, ReactiveAction::WakeIdle { .. }) || woken.downgraded == Some(pill_hub::stale_work::Downgrade::WakeBurst), "{open}: {woken:?}");
    }
    assert_eq!(plan.woken(), MAX_PROJECT_IDLE_WAKES_PER_WINDOW, "{plan:?}");

    world.stop().await;
}

/// HM-15a (D2, Review 1 P2-1): a thread at rest whose last turn the hub
/// sent for its own reasons (a job's end reporting back, a wake it set) is
/// woken by a change as before. Once the planner woke it, it is not woken
/// again while that wake is its last turn: told on its next turn instead,
/// and a person's turn makes it wakeable again. Running, it is never held
/// back; a live claim keeps it wakeable.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_the_hub_woke_last_is_not_woken_again_until_another_turn_is_its_own() {
    let mut world = World::start("reactive-stale-work-hub-turn").await;
    let p = pricing(&mut world, "Hub turn");
    // The page's last turn is the hub's own, as a job's end reporting back
    // leaves it (the record's row, set here).
    ended_turn(&mut world, &p.page).await;
    world.change_thread(&p.page, |row| row.turn_by = Some(Actor::Hub)).await;
    world.quiet().await;
    let view = view_of(&world, &p.project).await;
    let page_now = candidate_of(&view, &p.page);
    assert!(page_now.last_turn_by_hub && !page_now.is_long_idle && !page_now.is_finished, "{page_now:?}");

    // The repricing wakes it all the same: the planner never woke it.
    world.run(&p.deck, "Build the sales deck").await;
    world.quiet().await;
    reprice(&mut world, &p);
    let woken = world.take_turn(&p.page, 1).await;
    assert!(has_notice(&woken.message.text), "{}", woken.message.text);
    world.end(&p.page).await;
    world.quiet().await;
    let page = thread_id(&p.page);
    let row = world.hub.record.read(move |store| store.find::<pill_proto::Thread>(page.as_str())).await.unwrap().expect("the page");
    assert_eq!(row.turn_by, Some(Actor::Hub), "the woken turn is the hub's");
    let view = view_of(&world, &p.project).await;
    assert!(candidate_of(&view, &p.page).last_turn_by_hub, "the hub woke it last");
    assert!(!candidate_of(&view, &p.deck).last_turn_by_hub, "running, a member's turn");

    // A rule ten minutes on: the deck, running, is steered; the page, woken
    // for a change last, is not woken again.
    world.clock.advance(10 * MINUTE);
    let deck = thread_id(&p.deck);
    let text = "Sales slides and the landing page table quote the Pro tier at $39 per month";
    world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": p.project }, "text": text, "origin": world.said(text) }));
    world
        .until("the deck's steer of the rule", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == deck && steer.message.text.contains("A project rule changed") => Some(()),
            _ => None,
        })
        .await;
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), 2, "the page woken last was woken again");

    // Its next turn, a member's, is told; then it is wakeable again.
    let next = member_turn(&mut world, &p.page).await;
    let context = next.message.context.clone().unwrap_or_default();
    assert!(context.contains("Pro tier at $39"), "told on its next turn: {context}");
    assert!(!candidate_of(&view_of(&world, &p.project).await, &p.page).last_turn_by_hub, "a member's turn last");
    world.clock.advance(10 * MINUTE);
    let edited = "Sales slides and the landing page table quote the Pro tier at $45 per month";
    world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": p.project }, "text": edited, "origin": world.said(edited) }));
    let woken = world.take_turn(&p.page, 3).await;
    assert!(has_notice(&woken.message.text), "{}", woken.message.text);

    // Running a turn the hub started, it is never held back.
    let view = view_of(&world, &p.project).await;
    let running = candidate_of(&view, &p.page);
    assert!(running.is_running && !running.last_turn_by_hub && !running.is_long_idle, "{running:?}");
    world.end(&p.page).await;
    world.end(&p.deck).await;
    world.quiet().await;

    // A live claim keeps a thread the hub woke last wakeable.
    assert!(candidate_of(&view_of(&world, &p.project).await, &p.page).last_turn_by_hub);
    let held = world.client.done("item.file", json!({ "project": p.project, "title": "Reprice the table", "auto_dispatch": false, "claim": { "thread": p.page, "lease": 3_600_000 } }));
    assert!(held["output"]["item"].is_string(), "{held}");
    let view = view_of(&world, &p.project).await;
    assert!(!candidate_of(&view, &p.page).last_turn_by_hub && !candidate_of(&view, &p.page).is_finished, "its own live claim");

    world.stop().await;
}

/// HM-15a (D3): a page the hub flags as files it watches changed steers a
/// running thread working on them and wakes none at rest: each is told on
/// its next turn. A person saying a page is out of date still wakes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_watch_path_flag_steers_running_threads_and_wakes_none_at_rest() {
    let mut world = World::start("reactive-stale-work-watch-flag").await;
    let p = pricing(&mut world, "Watch flag");
    let faq = world.thread(&p.project, "Help centre", "Frequently asked questions for the site", &["site/pricing/faq.md"]);
    world.run(&faq, "Write the FAQ").await;
    world.quiet().await;

    world.clock.advance(10 * MINUTE);
    world.client.done("wiki.check_watch_paths", json!({ "project": p.project, "paths": ["site/pricing/table.tsx", "site/pricing/faq.md"] }));
    let running = thread_id(&faq);
    let steer = world
        .until("the FAQ's needs-review steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == running && has_notice(&steer.message.text) => Some(steer.clone()),
            _ => None,
        })
        .await;
    assert!(steer.message.text.contains("needs review"), "{}", steer.message.text);
    world.quiet().await;
    assert!(world.turns_of(&p.page).is_empty(), "a watch-path flag woke the page");
    world.end(&faq).await;

    // The page's next turn is told.
    let next = member_turn(&mut world, &p.page).await;
    let context = next.message.context.clone().unwrap_or_default();
    assert!(context.contains("needs review"), "told on its next turn: {context}");

    // Said out of date by a thread: the page, a member's turn last, wakes.
    world.clock.advance(10 * MINUTE);
    world.as_thread(&p.pricing).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": "The table's Pro tier price is $39 per month now" }));
    let woken = world.take_turn(&p.page, 1).await;
    assert!(has_notice(&woken.message.text), "{}", woken.message.text);
    world.end(&p.page).await;

    world.stop().await;
}

// ============================================================ topic owners

/// HM-11: two idle threads the member started with a message, never
/// registering themselves (the hub registered each from its opening
/// request). A decision about auth tokens wakes the one whose title is
/// about them; the one that only mentioned them in its request is not
/// woken, and is told once on its next turn instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_auto_registered_thread_is_woken_only_for_the_topic_it_owns() {
    the_topic_owner_alone_is_woken("reactive-stale-work-owner", false).await;
}

/// Hill-Climb 5B, Review 1 P2: so too once the one that only mentioned
/// them registered the paths it works on and nothing else. The description
/// it kept is still the hub's copy of its request, never the topic it owns.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_that_registers_its_paths_alone_owns_no_topic_of_the_hubs_words() {
    the_topic_owner_alone_is_woken("reactive-stale-work-owner-paths", true).await;
}

async fn the_topic_owner_alone_is_woken(name: &str, registers_paths: bool) {
    let mut world = World::start(name).await;
    let project = world.project("Studio");
    let decision = world.client.done("decision.record", json!({ "project": project, "title": "Auth token format", "statement": "Auth tokens are opaque session ids" }))["output"]["id"].as_str().expect("the decision's id").to_owned();
    let started = |world: &mut World, title: &str| world.client.created("thread.create", json!({ "title": title, "project": project, "harness": "a-harness" }));
    let owner = started(&mut world, "Client SDK auth");
    let consumer = started(&mut world, "Dashboard API calls");
    for (title, desc) in [("Billing invoices", "Invoice PDF layout and tax lines"), ("Docs search", "Search index for the docs site"), ("Infra firewall", "Firewall ports for the servers"), ("Support macros", "Canned replies about refunds")] {
        world.thread(&project, title, desc, &[]);
    }
    world.run(&owner, "Rework how the client SDK signs requests with the auth token").await;
    world.end(&owner).await;
    world.run(&consumer, "Wire the dashboard charts to the API; each call sends the auth token header").await;
    world.end(&consumer).await;
    world.quiet().await;
    // Registered by the hub alone, from their first messages.
    for thread in [&owner, &consumer] {
        let id = thread_id(thread);
        let history = world.hub.record.read(move |store| store.registration_history(&id)).await.unwrap();
        assert!(!history.is_empty() && history.iter().all(|revision| matches!(revision.by, Actor::Hub)), "{thread}: {history:?}");
    }

    let words = candidate_of(&view_of(&world, &project).await, &consumer).short_desc;
    if registers_paths {
        world.as_thread(&consumer).done("thread.register", json!({ "focus_paths": ["web/dashboard/charts.tsx"] }));
        world.quiet().await;
        let id = thread_id(&consumer);
        let summary = world.hub.record.read(move |store| store.registration_summary(&id)).await.unwrap();
        assert!(summary.has_non_hub_revision && !summary.has_non_hub_desc, "{summary:?}");
    }
    let view = view_of(&world, &project).await;
    let kept = candidate_of(&view, &consumer);
    assert_eq!((kept.short_desc.as_str(), kept.short_desc_from_prompt), (words.as_str(), true));
    assert_eq!(kept.focus_paths.is_empty(), !registers_paths, "{:?}", kept.focus_paths);

    world.clock.advance(MINUTE);
    const SIGNED: &str = "Auth tokens are now signed JWTs that expire after fifteen minutes";
    world.client.done("decision.record", json!({ "project": project, "title": "Auth token format", "statement": SIGNED, "supersedes": decision }));

    // The owner of the topic, idle, is woken.
    let woken = world.take_turn(&owner, 1).await;
    assert!(has_notice(&woken.message.text), "{}", woken.message.text);
    world.end(&owner).await;
    world.quiet().await;
    // The consumer is not, and is told on its next turn, once.
    assert_eq!(world.turns_of(&consumer).len(), 1, "the consumer was woken");
    assert_eq!(world.stale_bytes(&consumer), 0);
    // Its pulse delta names the decision, so its advisory is left out:
    // told once, either way.
    let next = world.run(&consumer, "Carry on with the charts").await;
    let context = next.message.context.clone().unwrap_or_default();
    let by_delta = context.find(DELTA_HEAD).is_some_and(|at| context[at..].contains(SIGNED));
    assert!(by_delta != has_notice(&context), "told once, by the delta or the advisory: {context}");
    assert!(told(&context) <= ADVISORY_MOST, "{}", told(&context));
    world.end(&consumer).await;
    let again = world.run(&consumer, "And the next chart").await;
    let context = again.message.context.clone().unwrap_or_default();
    assert!(!has_notice(&context) && !context.contains(SIGNED), "told once: {context}");
    world.end(&consumer).await;

    world.stop().await;
}

/// HM-11: four of six threads work on one subsystem: its words are not
/// boilerplate there. A superseding decision about it steers the two of
/// them running, wakes the two at rest and tells the other two nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_focused_subsystem_decision_reaches_every_thread_on_it_and_no_other() {
    let mut world = World::start("reactive-stale-work-subsystem").await;
    let project = world.project("Platform");
    let decision = world.client.done("decision.record", json!({ "project": project, "title": "Storage engine format", "statement": "The storage engine notes service writes fixed pages" }))["output"]["id"].as_str().expect("the decision's id").to_owned();
    let storage: Vec<String> = [
        ("Storage engine compaction", "Merge small segment files of the storage engine notes service during idle hours"),
        ("Storage engine snapshots", "Point in time snapshot export for the storage engine notes service backups"),
        ("Storage engine indexes", "Secondary lookup tables kept by the storage engine notes service"),
        ("Storage engine replication", "Copy writes of the storage engine notes service to a standby region"),
    ]
    .iter()
    .enumerate()
    .map(|(i, (title, desc))| world.thread(&project, title, desc, &[&format!("crates/storage/part{i}.rs")]))
    .collect();
    let hero = world.thread(&project, "Landing hero", "Hero copy and illustrations for the marketing site", &["site/hero/index.tsx"]);
    let billing = world.thread(&project, "Billing invoices", "Invoice PDF layout and tax lines", &["crates/billing/pdf.rs"]);
    // Two of the storage threads run, and so does the hero; two rest.
    world.run(&storage[0], "Go on with compaction").await;
    world.run(&storage[1], "Go on with snapshots").await;
    world.run(&hero, "Go on with the hero").await;
    world.quiet().await;

    world.clock.advance(MINUTE);
    world.client.done("decision.record", json!({ "project": project, "title": "Storage engine format", "statement": "The storage engine notes service now writes every record to an append-only journal", "supersedes": decision }));
    for running in &storage[..2] {
        let id = thread_id(running);
        world
            .until("a storage thread's stale-work steer", |frame| match frame {
                HubFrame::Steer(steer) if steer.thread == id && has_notice(&steer.message.text) => Some(()),
                _ => None,
            })
            .await;
    }
    for resting in &storage[2..] {
        let woken = world.take_turn(resting, 0).await;
        assert!(has_notice(&woken.message.text), "{}", woken.message.text);
    }
    world.quiet().await;
    for running in &storage[..2] {
        assert_eq!(world.steers_of(running).iter().filter(|s| has_notice(&s.message.text)).count(), 1, "{running}");
        assert_eq!(world.turns_of(running).len(), 1, "{running} was steered, never woken again");
    }
    for resting in &storage[2..] {
        assert_eq!(world.turns_of(resting).len(), 1, "{resting} woken once");
    }
    assert_eq!(world.stale_bytes(&hero), 0, "the hero was told nothing");
    assert_eq!(world.stale_bytes(&billing), 0, "billing was told nothing");
    assert!(world.turns_of(&billing).is_empty(), "billing was woken");

    world.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_woken_turn_handed_again_and_whoever_it_messages_react_no_further() {
    let mut world = World::start("reactive-stale-work-again").await;
    let p = pricing(&mut world, "Again launch");
    let faq = world.thread(&p.project, "Help centre", "Frequently asked questions for the site", &["site/pricing/faq.md"]);
    let desk = world.thread(&p.project, "Copy desk", "Proofreading", &[]);
    world.run(&p.deck, "Build the sales deck").await;
    world.quiet().await;
    reprice(&mut world, &p);
    // The page's woken turn is handed, never taken: its node's line drops,
    // and the same turn is handed again when it is back.
    let page = thread_id(&p.page);
    world
        .until("the page's woken turn", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == page => Some(()),
            _ => None,
        })
        .await;
    world.reconnect().await;
    let again = world.take_turn(&p.page, 1).await;
    assert!(has_notice(&again.message.text), "{}", again.message.text);
    world.clock.advance(10 * MINUTE);

    // Its changes react no further, handed twice as it was.
    world.as_thread(&p.page).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": "The table's Pro tier price is $39 per month now" }));
    world.quiet().await;
    assert!(world.turns_of(&faq).is_empty(), "the turn handed again woke the FAQ");

    // A message it sends another thread carries its mark: that thread's
    // turn reacts no further either.
    world.as_thread(&p.page).done("thread.send", json!({ "thread": desk, "text": "Proofread the new price on the page" }));
    world.take_turn(&desk, 0).await;
    world.as_thread(&desk).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": "The proofread table says the Pro tier is $39 per month" }));
    world.quiet().await;
    assert!(world.turns_of(&faq).is_empty(), "the turn the woken one messaged woke the FAQ");
    world.end(&p.page).await;
    world.end(&desk).await;

    // Past its grace, the copy desk's own work reacts again.
    world.clock.advance(MINUTE);
    world.as_thread(&desk).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": "The FAQ must say the Pro tier is $39 per month" }));
    world.take_turn(&faq, 0).await;

    world.stop().await;
}

// ============================================================= every kind

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rules_deliverables_and_watched_paths_react_and_a_plain_wiki_write_or_a_watch_flag_wakes_nothing() {
    let mut world = World::start("reactive-stale-work-kinds").await;
    let p = pricing(&mut world, "Kinds launch");
    world.client.done("project.set_sent", json!({ "project": p.project, "sent": { "folders": ["/srv/launch"] } }));
    world.run(&p.deck, "Build the sales deck").await;
    world.quiet().await;
    let deck_steers = |world: &World| world.steers_of(&p.deck).iter().filter(|s| has_notice(&s.message.text)).count();
    let mut page_turns = 0;

    // A plain wiki write: the page is not woken; told on its next turn.
    world.client.done("wiki.write", json!({ "project": p.project, "slug": "pricing", "title": "Pricing", "summary": "About Pricing", "body": "Prices of the plans, as of this week.", "watch_paths": ["site/pricing"], "change_summary": "Reworded", "expected_version": 1 }));
    world.quiet().await;
    assert!(world.turns_of(&p.page).is_empty(), "a plain wiki write woke the page");

    // A rule added, then edited, by the owner: the deck is steered and the
    // page woken each time.
    world.clock.advance(10 * MINUTE);
    let text = "Sales slides and the landing page table quote the Pro tier at $39 per month";
    let rule = world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": p.project }, "text": text, "origin": world.said(text) }));
    let turn = world.take_turn(&p.page, page_turns).await;
    page_turns += 1;
    assert!(turn.message.text.contains("A project rule changed"), "{}", turn.message.text);
    assert!(has_notice(turn.message.context.as_deref().unwrap_or_default()), "the plain write told on its next turn: {:?}", turn.message.context);
    world.end(&p.page).await;
    world.quiet().await;
    assert_eq!(deck_steers(&world), 1, "rule added");
    // A member's turn of the page's: its last turn is no longer the hub's
    // own, so it may be woken again (HM-15a).
    member_turn(&mut world, &p.page).await;
    page_turns += 1;
    world.clock.advance(10 * MINUTE);
    let edited = "Sales slides and the landing page table quote the Pro tier at $45 per month";
    world.client.done("rule.edit", json!({ "rule": rule, "text": edited, "origin": world.said(edited) }));
    world.take_turn(&p.page, page_turns).await;
    page_turns += 1;
    world.end(&p.page).await;
    world.quiet().await;
    assert_eq!(deck_steers(&world), 2, "rule edited");
    member_turn(&mut world, &p.page).await;
    page_turns += 1;

    // A watched path checked: the page is not woken (HM-15a), and is told
    // on its next turn.
    world.clock.advance(10 * MINUTE);
    world.client.done("wiki.check_watch_paths", json!({ "project": p.project, "paths": ["site/pricing/table.tsx"] }));
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), page_turns, "a watch-path flag woke the page");
    let turn = member_turn(&mut world, &p.page).await;
    page_turns += 1;
    let context = turn.message.context.clone().unwrap_or_default();
    assert!(context.contains("needs review"), "told on its next turn: {context}");

    // A deliverable registered at the page's own file: the page is woken,
    // told it was registered.
    world.clock.advance(10 * MINUTE);
    let sheet = world.client.done("deliverable.register", json!({ "project": p.project, "name": "Pricing table", "media_type": "text/plain", "source": { "kind": "node", "node": world.node_id, "path": "/srv/launch/site/pricing/table.tsx" } }))["output"]["deliverable"]["deliverable"].as_str().expect("the deliverable's id").to_owned();
    let turn = world.take_turn(&p.page, page_turns).await;
    page_turns += 1;
    assert!(turn.message.text.contains("was registered"), "{}", turn.message.text);
    world.end(&p.page).await;
    member_turn(&mut world, &p.page).await;
    page_turns += 1;

    // A revision of it committed: the page is woken again.
    world.clock.advance(10 * MINUTE);
    world.client.done("deliverable.commit_revision", json!({ "deliverable": sheet, "content_ref": { "kind": "node_snapshot", "node": world.node_id, "path": "/srv/launch/site/pricing/table.tsx" }, "sha256": "a".repeat(64), "byte_size": 3, "summary": "Repriced" }));
    let turn = world.take_turn(&p.page, page_turns).await;
    page_turns += 1;
    assert!(turn.message.text.contains("has a new revision"), "{}", turn.message.text);
    world.end(&p.page).await;
    member_turn(&mut world, &p.page).await;
    page_turns += 1;

    // A deliverable beside the page's file is other work: no one is woken.
    world.clock.advance(10 * MINUTE);
    world.client.done("deliverable.register", json!({ "project": p.project, "name": "Pricing sheet", "media_type": "application/pdf", "source": { "kind": "node", "node": world.node_id, "path": "/srv/launch/site/pricing/sheet.pdf" } }));
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), page_turns, "a file beside its own woke the page");

    world.stop().await;
}

// ================================================= told once, not twice

/// A member's turn of `thread`, run and ended: its last turn is a
/// person's, never the hub's own (HM-15a).
async fn member_turn(world: &mut World, thread: &str) -> StartTurn {
    let turn = world.run(thread, "Carry on with the table").await;
    world.end(thread).await;
    turn
}

/// The pricing page's words, as a plain write (`expected_version`) says them.
fn write_pricing(world: &mut World, project: &str, body: &str, version: u64) {
    world.client.done("wiki.write", json!({ "project": project, "slug": "pricing", "title": "Pricing", "summary": "About Pricing", "body": body, "watch_paths": ["site/pricing"], "change_summary": "Repriced", "expected_version": version }));
}

/// HM-6 × HM-9b: a change a turn's `[Relevant project context]` tells is
/// left out of its stale-work advisory (told once, not twice), while an
/// unrelated change waiting beside it is still told. Only what this turn's
/// block told is left out: a later change to a page told on an earlier
/// turn is told on the next, however short and unrelated its words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_the_relevance_block_tells_is_not_told_twice_and_a_later_one_still_is() {
    let mut world = World::start("reactive-stale-work-relevance").await;
    let project = world.project("Relevance launch");
    world.page(&project, "pricing", "Pricing", &["site/pricing"]);
    world.client.done("wiki.write", json!({ "project": project, "slug": "help/faq", "title": "Help centre answers", "summary": "Answers to account questions", "body": "Answers to common account questions.", "watch_paths": ["site/pricing"], "change_summary": "Written" }));
    let page = world.thread(&project, "Pricing page", "Landing page table of the plans", &["site/pricing/table.tsx"]);
    world.run(&page, "Say hello").await;
    world.end(&page).await;

    // Two plain writes while it rests: each waits for its next turn.
    world.clock.advance(MINUTE);
    write_pricing(&mut world, &project, "The Pro plan costs 39 dollars per month and the Team plan costs 99 dollars per month.", 1);
    world.client.done("wiki.write", json!({ "project": project, "slug": "help/faq", "title": "Help centre answers", "summary": "Answers to account questions", "body": "Answers to common account questions, refreshed for the launch.", "watch_paths": ["site/pricing"], "change_summary": "Refreshed", "expected_version": 1 }));
    world.quiet().await;
    assert_eq!(world.turns_of(&page).len(), 1, "a plain write wakes nothing");

    // Its words find the pricing page: told it there, never again in the
    // advisory, which still tells the help centre's change.
    let first = world.run(&page, "How much do the Pro plan and the Team plan cost per month on the Pricing doc?").await;
    let context = first.message.context.clone().unwrap_or_default();
    assert!(context.contains(RELEVANCE_HEAD) && context.contains("- Wiki: Pricing"), "{context}");
    assert!(has_notice(&context) && context.contains("‘Help centre answers’ changed"), "the unrelated change is still told: {context}");
    assert!(!context.contains("‘Pricing’ changed"), "told once, by the relevance block: {context}");
    world.end(&page).await;

    // The page changes again; a short turn whose words find nothing is
    // told that change, though an earlier turn was told the page.
    world.clock.advance(MINUTE);
    write_pricing(&mut world, &project, "The Pro plan costs 45 dollars per month and the Team plan costs 99 dollars per month.", 2);
    world.quiet().await;
    let second = world.run(&page, "Proceed").await;
    let context = second.message.context.clone().unwrap_or_default();
    assert!(!context.contains(RELEVANCE_HEAD), "{context}");
    assert!(has_notice(&context) && context.contains("‘Pricing’ changed"), "a later change is still told: {context}");
    world.end(&page).await;

    world.stop().await;
}

/// A page someone said is out of date, found by a turn's own words: its
/// relevance line tells what the page says, never that it is wrong, so the
/// advisory that says so (and why) is still told beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flagged_page_the_relevance_block_tells_keeps_its_needs_review_advisory() {
    // One thread runs at once: the page's message waits in the queue.
    let mut world = World::start_with("reactive-stale-work-flagged", 1, false).await;
    let p = pricing(&mut world, "Flagged launch");
    write_pricing(&mut world, &p.project, "The Pro plan costs 29 dollars per month and the Team plan costs 99 dollars per month.", 1);
    world.run(&p.auth, "Refresh the OAuth sessions").await;
    world.clock.advance(MINUTE);
    let asked = "How much do the Pro plan and the Team plan cost per month on the Pricing doc?";
    world.client.done("thread.send", json!({ "thread": p.page, "text": asked }));
    wait("the page, queued", WITHIN, || (world.state(&p.page) == "queued").then_some(()));

    let reason = "The Pro plan is 39 dollars per month now";
    world.as_thread(&p.pricing).done("wiki.flag_stale", json!({ "project": p.project, "slug": "pricing", "reason": reason }));
    world.quiet().await;
    world.end(&p.auth).await;
    let turn = world.take_turn(&p.page, 0).await;
    assert_eq!(turn.message.text, asked);
    let context = turn.message.context.clone().unwrap_or_default();
    assert!(context.contains(RELEVANCE_HEAD) && context.contains("- Wiki: Pricing"), "the page is told: {context}");
    assert!(context.contains(&format!("needs review: {reason}")), "and why it is out of date: {context}");
    world.end(&p.page).await;

    world.stop().await;
}

/// HM-4b × HM-9b: a Discussion's `[Project pulse delta]` that names a
/// decision tells it, so the stale-work advisory of that decision waiting
/// for the same turn is left out (told once, not twice); a change the
/// delta never tells (a wiki write) is still told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_decision_the_pulse_delta_tells_is_not_told_twice() {
    // One thread runs at once: the page's message waits in the queue.
    let mut world = World::start_with("reactive-stale-work-delta", 1, false).await;
    let p = pricing(&mut world, "Delta launch");
    // A first turn told its full pulse: the next is told a delta.
    world.run(&p.page, "Say hello").await;
    world.end(&p.page).await;
    world.run(&p.auth, "Refresh the OAuth sessions").await;
    world.clock.advance(MINUTE);
    world.client.done("thread.send", json!({ "thread": p.page, "text": "Update the table" }));
    wait("the page, queued", WITHIN, || (world.state(&p.page) == "queued").then_some(()));

    reprice(&mut world, &p);
    write_pricing(&mut world, &p.project, "Prices of the plans, as of this week.", 1);
    world.quiet().await;
    world.end(&p.auth).await;
    let turn = world.take_turn(&p.page, 1).await;
    assert_eq!(turn.message.text, "Update the table");
    let context = turn.message.context.clone().unwrap_or_default();
    let delta = context.find(DELTA_HEAD).map(|at| &context[at..]).unwrap_or_else(|| panic!("a delta: {context}"));
    assert!(delta.contains(REPRICED), "the delta names the decision: {context}");
    assert!(!context.contains("A decision was replaced"), "told once, by the delta: {context}");
    assert!(has_notice(&context) && context.contains("‘Pricing’ changed"), "a change the delta never tells is still told: {context}");
    world.end(&p.page).await;

    world.stop().await;
}

// ======================================================= what is kept

fn thread(n: i64) -> ThreadId {
    IdGen::new().id(T0 + n)
}

fn advisory(id: &str, rev: u64, at: i64, notice: &str) -> PendingAdvisory {
    PendingAdvisory::new(StaleSourceKind::Decision, id, rev, notice, at)
}

#[test]
fn an_advisory_is_told_once_dropped_when_told_another_way_and_put_back_unanswered() {
    let mut kept = ReactiveStaleWork::new();
    let t = thread(1);
    let none = HashSet::new();
    kept.queue_advisory(&t, advisory("dec_1", 1, T0, "[System message — Stale work detected] A decision changed: price $29."));
    kept.queue_advisory(&t, advisory("dec_1", 2, T0 + 1, "[System message — Stale work detected] A decision changed: price $39."));
    assert_eq!(kept.pending_for(&t).len(), 1, "a newer revision of one change takes the older's place");

    let told = kept.take_pending_advisory(&t, "msg-1", &none, T0 + 2).unwrap();
    assert!(told.contains("$39") && !told.contains("$29"), "{told}");
    // The same message handed again (another connection) is told it again.
    assert_eq!(kept.take_pending_advisory(&t, "msg-1", &none, T0 + 3).as_deref(), Some(told.as_str()));
    // Another message is told nothing more: once.
    assert_eq!(kept.take_pending_advisory(&t, "msg-2", &none, T0 + 4), None);

    // Put back unanswered: the next turn has it again.
    kept.queue_advisory(&t, advisory("dec_2", 1, T0 + 5, "[System message — Stale work detected] A rule changed."));
    let again = kept.take_pending_advisory(&t, "msg-3", &none, T0 + 6).unwrap();
    kept.restore_advisory(&t, "msg-other");
    assert!(kept.pending_for(&t).is_empty(), "only the message it was handed with puts it back");
    kept.restore_advisory(&t, "msg-3");
    assert_eq!(kept.take_pending_advisory(&t, "msg-4", &none, T0 + 7), Some(again));

    // What a turn's relevance block told already (HM-6) is left out, named
    // bare or as `<kind>:<id>`.
    kept.queue_advisory(&t, advisory("dec_3", 1, T0 + 8, "[System message — Stale work detected] Three."));
    kept.queue_advisory(&t, advisory("dec_4", 1, T0 + 9, "[System message — Stale work detected] Four."));
    kept.queue_advisory(&t, advisory("dec_5", 1, T0 + 10, "[System message — Stale work detected] Five."));
    let exclude: HashSet<String> = ["dec_3".to_owned(), "decision:dec_4".to_owned()].into_iter().collect();
    let left = kept.take_pending_advisory(&t, "msg-5", &exclude, T0 + 11).unwrap();
    assert!(left.contains("Five") && !left.contains("Three") && !left.contains("Four"), "{left}");
    // Put back unanswered, what it left out waits again too: told on the
    // next turn, which tells none of it another way.
    kept.restore_advisory(&t, "msg-5");
    let back = kept.take_pending_advisory(&t, "msg-6", &none, T0 + 20).unwrap();
    assert!(back.contains("Three") && back.contains("Four") && back.contains("Five"), "{back}");
    // Left out whole, it is still kept as handed: put back, it is told.
    kept.queue_advisory(&t, advisory("dec_7", 1, T0 + 21, "[System message — Stale work detected] Seven."));
    let all: HashSet<String> = ["decision:dec_7".to_owned()].into_iter().collect();
    assert_eq!(kept.take_pending_advisory(&t, "msg-7", &all, T0 + 22), None);
    assert_eq!(kept.take_pending_advisory(&t, "msg-7", &all, T0 + 23), None, "handed again, its turn tells it still");
    kept.restore_advisory(&t, "msg-7");
    assert_eq!(kept.pending_for(&t).len(), 1, "put back");
    let seven = kept.take_pending_advisory(&t, "msg-8", &none, T0 + 24).unwrap();
    assert!(seven.contains("Seven"), "{seven}");
    // Answered (another message taken), nothing left out comes back.
    assert_eq!(kept.take_pending_advisory(&t, "msg-9", &none, T0 + 25), None);

    // A change steered or woken drops its older advisory: told once.
    kept.queue_advisory(&t, advisory("dec_6", 1, T0 + 12, "[System message — Stale work detected] Six."));
    kept.told_now(&t, StaleSourceKind::Decision, "dec_6");
    assert!(kept.pending_for(&t).is_empty());
}

#[test]
fn an_advisory_never_passes_600_bytes_and_says_what_it_left_out() {
    let long = format!("[System message — Stale work detected] {}", "é".repeat(400));
    let list: Vec<PendingAdvisory> = (0..5).map(|i| advisory(&format!("dec_{i}"), 1, T0 + i, &long[..long.char_indices().nth(150 + i as usize * 10).unwrap().0])).collect();
    let told = format_advisory(&list).unwrap();
    assert!(told.len() <= ADVISORY_MOST, "{}", told.len());
    assert!(told.contains("more change"), "{told}");
    let one = format_advisory(&[advisory("dec_x", 1, T0, &long)]).unwrap();
    assert!(one.len() <= ADVISORY_MOST && one.is_char_boundary(one.len()));
    assert_eq!(format_advisory(&[]), None);
}

#[test]
fn reacted_work_reacts_no_further_until_its_cause_is_done() {
    let mut kept = ReactiveStaleWork::new();
    let as_thread = |t: &ThreadId| Actor::Thread { thread: t.clone() };
    let (steered, woken, other) = (thread(1), thread(2), thread(3));

    // A steered turn is reacted work at once; a wake once its message is
    // handed.
    kept.mark_steered(&steered, 1, Some("its-turn"), T0);
    kept.mark_wake(&woken, 1, "wake-1", T0);
    assert_eq!(kept.depth_of(&as_thread(&steered), T0), 1);
    assert_eq!(kept.depth_of(&as_thread(&woken), T0), 0, "a wake not yet under way runs nothing");
    assert_eq!(kept.depth_of(&as_thread(&other), T0), 0);
    assert_eq!(kept.depth_of(&Actor::Hub, T0), 0);

    // The steered turn's own message handed again (a frame re-sent) keeps
    // it: idempotent.
    kept.handed(&steered, "its-turn", false, T0 + 1);
    assert_eq!(kept.depth_of(&as_thread(&steered), T0 + 1), 1, "handed again, still reacted work");

    // Waiting in the queue behind another message: that turn is not the
    // wake's, and the wake still waits.
    kept.handed(&woken, "members-message", false, T0);
    assert_eq!(kept.depth_of(&as_thread(&woken), T0), 0, "the earlier message's turn is not reacted work");
    kept.handed(&woken, "wake-1", false, T0 + 2);
    assert_eq!(kept.depth_of(&as_thread(&woken), T0 + 2), 1);
    // Handed again (re-sent, or retried after a refusal): still its cause.
    kept.handed(&woken, "wake-1", false, T0 + 3);
    assert_eq!(kept.depth_of(&as_thread(&woken), T0 + 3), 1, "the same message handed twice keeps the mark");

    // A long turn never loses it; its end keeps it for the grace, whatever
    // is handed next.
    let long = T0 + 3 * 60 * 60 * 1000;
    kept.turn_started(&woken, long);
    kept.prune(long, true);
    assert_eq!(kept.depth_of(&as_thread(&woken), long), 1, "a long turn keeps its mark");
    let end = long + 10;
    kept.turn_ended(&woken, end);
    kept.handed(&woken, "queued-behind-it", false, end + 1);
    assert_eq!(kept.depth_of(&as_thread(&woken), end + REACTIVE_GRACE_MS - 1), 1, "a message handed next never cuts the grace short");
    assert_eq!(kept.depth_of(&as_thread(&woken), end + REACTIVE_GRACE_MS), 0, "past the grace");

    // Put back unanswered and run again (`failed-`, `again-`, `folded-`):
    // reacted work again; the member's next message ends it.
    let mut again = ReactiveStaleWork::new();
    again.mark_wake(&woken, 1, "wake-2", T0);
    again.handed(&woken, "wake-2", false, T0);
    again.turn_ended(&woken, T0 + 1);
    again.handed(&woken, "failed-wake-2", true, T0 + 60_000);
    assert_eq!(again.depth_of(&as_thread(&woken), T0 + 60_000), 1, "the same message run again");
    again.turn_ended(&woken, T0 + 60_001);
    again.handed(&woken, "a-members-message", false, T0 + 120_000);
    assert_eq!(again.depth_of(&as_thread(&woken), T0 + 120_000), 0);
    assert_eq!(again.mark_of(&woken), None);

    // A reacted turn that runs longer than marks are kept: its end keeps it,
    // through a prune, for the grace and for its message run again.
    let mut slow = ReactiveStaleWork::new();
    let hours = 3 * 60 * 60 * 1000;
    slow.mark_wake(&woken, 1, "wake-slow", T0);
    slow.handed(&woken, "wake-slow", false, T0);
    slow.turn_ended(&woken, T0 + hours);
    slow.prune(T0 + hours + 1_000, true);
    assert_eq!(slow.depth_of(&as_thread(&woken), T0 + hours + 1_000), 1, "within the grace, after a prune");
    slow.handed(&woken, "failed-wake-slow", true, T0 + hours + 60_000);
    assert_eq!(slow.depth_of(&as_thread(&woken), T0 + hours + 60_000), 1, "its message run again is still reacted work");

    // Two reacted messages queued before either runs: each is its own.
    let mut two = ReactiveStaleWork::new();
    two.mark_wake(&woken, 1, "wake-a", T0);
    two.mark_wake(&woken, 1, "from-a-reacted-turn", T0);
    two.handed(&woken, "wake-a", false, T0 + 1);
    assert_eq!(two.depth_of(&as_thread(&woken), T0 + 1), 1);
    two.turn_ended(&woken, T0 + 2);
    two.handed(&woken, "from-a-reacted-turn", false, T0 + 60_000);
    assert_eq!(two.depth_of(&as_thread(&woken), T0 + 60_000), 1, "the second waits on its own, never overwritten");

    // A helper or handoff of reacted work is reacted work from the start,
    // its first message its cause; its next unrelated turn ends it.
    let helper = thread(4);
    kept.mark_inherited(&helper, 1, T0);
    assert_eq!(kept.depth_of(&as_thread(&helper), T0), 1);
    kept.handed(&helper, "its-task", false, T0 + 1);
    kept.handed(&helper, "its-task", false, T0 + 2);
    assert_eq!(kept.depth_of(&as_thread(&helper), T0 + 2), 1, "its first turn, handed twice");
    kept.turn_ended(&helper, T0 + 3);
    kept.handed(&helper, "later", false, T0 + 60_000);
    assert_eq!(kept.depth_of(&as_thread(&helper), T0 + 60_000), 0);

    // A wake whose message is cancelled waits no more.
    kept.mark_wake(&other, 1, "wake-3", T0);
    kept.message_cancelled(&other, "wake-3", T0);
    assert_eq!(kept.mark_of(&other), None);

    // A reaction that never reached its thread takes its mark back.
    let was = kept.mark_of(&other);
    kept.mark_steered(&other, 1, None, T0);
    kept.unmark(&other, was);
    assert_eq!(kept.mark_of(&other), None);

    // A stale steer that missed its turn is kept as an advisory, never
    // folded; another's steer folds as before.
    kept.steer_sent(&other, "steer-1", advisory("dec_7", 1, T0, "[System message — Stale work detected] Seven."));
    assert_eq!(kept.fold_out(&other, &["steer-1".to_owned(), "members".to_owned()]), vec![true, false]);
    assert_eq!(kept.pending_for(&other).len(), 1);

    // Never kept for ever.
    kept.prune(T0 + 48 * 60 * 60 * 1000, true);
    assert_eq!(kept.sizes(), (0, 0, 0, 0), "{:?}", kept.sizes());
}

/// `reactive_enabled`, row by row: on by default; off where the project's
/// own setting, its memory or its archiving says so; and the hub's switch
/// winning over a setting left on.
#[test]
fn a_project_reacts_by_its_setting_its_memory_its_state_and_the_hubs_switch() {
    let row = || -> Project {
        let id: ProjectId = IdGen::new().id(T0);
        serde_json::from_value(json!({ "id": id, "name": "Launch", "rank": "000000", "state": "active", "rev": 0, "created_rev": 0 })).unwrap()
    };
    let fresh = row();
    assert!(fresh.check_in_policy.reactive_stale_work && reactive_enabled(&fresh), "on by default");
    let mut setting_off = row();
    setting_off.check_in_policy.reactive_stale_work = false;
    assert!(!reactive_enabled(&setting_off), "its own setting off");
    let mut forgets = row();
    forgets.settings.memory.on = false;
    assert!(!reactive_enabled(&forgets), "memory off, the setting on");
    let mut archived = row();
    archived.state = ProjectState::Archived;
    assert!(!reactive_enabled(&archived), "archived, the setting on");
    // The hub's switch, from inside the process (as its environment would
    // name the project), wins over the setting left on.
    let switched = row();
    assert!(reactive_enabled(&switched));
    opt_out(&switched.id);
    assert!(switched.check_in_policy.reactive_stale_work && !reactive_enabled(&switched), "the hub's switch overrides");
    assert!(reactive_enabled(&fresh), "and only for the project it names");
}

#[test]
fn the_hubs_switch_names_projects_or_all() {
    let p: ProjectId = IdGen::new().id(T0);
    assert!(opted_out_in(&format!("prj_other,{p}"), &p));
    assert!(opted_out_in(&format!(" {p} "), &p));
    assert!(opted_out_in("all", &p) && opted_out_in("ALL", &p) && opted_out_in("*", &p));
    assert!(!opted_out_in("", &p) && !opted_out_in("prj_other", &p));
}

/// HM-14 Review 1 Minor 1: a wake told on the next turn instead (its
/// delivery refused) is told as any advisory, never with the woken turn's
/// tail: the next turn may be the member's own.
#[test]
fn a_refused_wake_is_told_next_turn_as_any_advisory() {
    let t = thread(1);
    let mut kept = ReactiveStaleWork::new();
    let head = "[System message — Stale work detected] A decision changed: price $39 (from 'Pricing', same topic)";
    kept.queue_advisory(&t, advisory("dec_1", 1, T0, &format!("{head}{WAKE_NOTICE_TAIL}")));
    let pending = kept.pending_for(&t);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].notice, format!("{head}. Check whether your current work needs an update."));
    // Any other advisory is kept as it was.
    let other = thread(2);
    kept.queue_advisory(&other, advisory("dec_2", 1, T0, "[System message — Stale work detected] A rule changed."));
    assert_eq!(kept.pending_for(&other)[0].notice, "[System message — Stale work detected] A rule changed.");
}

// ======================================================= HM-15b (pure)

/// A decision's advisory, as the runner keeps it (`PendingAdvisory::of`).
fn decided(id: &str, title: &str, supersedes: Option<&str>, rev: u64, at: i64) -> PendingAdvisory {
    let source = StaleSourceEvent::DecisionChanged { id: id.into(), title: title.into(), statement: format!("{title}: rev {rev}"), supersedes: supersedes.map(str::to_owned), decided_by: DecidedBy::Owner, source_thread: None, rev };
    PendingAdvisory::of(&source, format!("{STALE} A decision changed: {title} ({id}). Check whether your current work needs an update."), at)
}

fn waking(mut advisory: PendingAdvisory) -> PendingAdvisory {
    advisory.wake_on_turn_end = true;
    advisory
}

fn ids(list: &[PendingAdvisory]) -> Vec<&str> {
    list.iter().map(|advisory| advisory.source_id.as_str()).collect()
}

/// HM-15b Pillar 2: a decision that replaces another (by `supersedes`, or
/// by the same title) drops the older one waiting, so only the newest
/// rides into the next turn or wake; a decision with no title is never
/// taken for another; a late older one never comes back; and the wake one
/// of them asked for carries over to what is kept.
#[test]
fn a_superseded_decision_waiting_is_dropped_for_the_one_that_replaces_it() {
    assert_eq!(decision_topic_key("  Cache — Backend! "), Some("cache backend".to_owned()));
    assert_eq!(decision_topic_key(" -- "), None);
    assert_eq!(decision_topic_key(""), None);

    // By `supersedes`: D3 ("Use Dragonfly") replaces D2 ("Use Valkey").
    let t = thread(1);
    let mut kept = ReactiveStaleWork::new();
    kept.queue_advisory(&t, waking(decided("dec_2", "Use Valkey", None, 2, T0)));
    kept.queue_advisory(&t, decided("rul_x", "unrelated", None, 3, T0 + 1));
    kept.queue_advisory(&t, decided("dec_3", "Use Dragonfly", Some("dec_2"), 4, T0 + 2));
    assert_eq!(ids(kept.pending_for(&t)), vec!["rul_x", "dec_3"]);
    assert!(kept.pending_for(&t)[1].wake_on_turn_end, "the wake D2 asked for carries over to D3");
    assert!(kept.wakes_on_turn_end(&t));
    // An older one that comes late is not kept beside its replacement.
    kept.queue_advisory(&t, decided("dec_2", "Use Valkey", None, 2, T0));
    assert_eq!(ids(kept.pending_for(&t)), vec!["rul_x", "dec_3"]);

    // By the same non-empty title, normalized.
    let u = thread(2);
    let mut by_title = ReactiveStaleWork::new();
    by_title.queue_advisory(&u, decided("dec_a", "Cache backend", None, 1, T0));
    by_title.queue_advisory(&u, decided("dec_b", "cache  BACKEND.", None, 2, T0 + 1));
    assert_eq!(ids(by_title.pending_for(&u)), vec!["dec_b"]);
    // Never a newer one for an older one of the same title.
    by_title.queue_advisory(&u, decided("dec_c", "Cache backend", None, 1, T0 + 5));
    assert_eq!(ids(by_title.pending_for(&u)), vec!["dec_b", "dec_c"], "older by revision: neither replaces the other");

    // Never two decisions with no title, nor another kind's change.
    let v = thread(3);
    let mut untitled = ReactiveStaleWork::new();
    untitled.queue_advisory(&v, decided("dec_x", "", None, 1, T0));
    untitled.queue_advisory(&v, decided("dec_y", " ", None, 2, T0 + 1));
    untitled.queue_advisory(&v, PendingAdvisory::new(StaleSourceKind::Rule, "dec_x", 3, "A rule.", T0 + 2));
    assert_eq!(ids(untitled.pending_for(&v)), vec!["dec_x", "dec_y", "dec_x"]);

    // Told live (a steer), D3 drops the D2 still waiting.
    let w = thread(4);
    let mut live = ReactiveStaleWork::new();
    live.queue_advisory(&w, waking(decided("dec_2", "Use Valkey", None, 2, T0)));
    live.queue_advisory(&w, decided("dec_9", "Other", None, 2, T0));
    live.told_change(&w, &decided("dec_3", "Use Dragonfly", Some("dec_2"), 4, T0 + 2));
    assert_eq!(ids(live.pending_for(&w)), vec!["dec_9"]);
    assert!(!live.wakes_on_turn_end(&w), "what was told live wakes nothing as the turn ends");
}

/// R4-M3: a decision told now (`told_change`) also drops, from what a turn
/// was handed, an older decision it replaces: should that turn's message be
/// put back unanswered, the replaced one never comes back to wait again,
/// while what it does not replace does; and a thread whose handed list it
/// empties keeps nothing to put back.
#[test]
fn a_decision_told_now_prunes_what_it_replaces_from_what_a_turn_was_handed() {
    let none = HashSet::new();
    let t = thread(1);
    let mut kept = ReactiveStaleWork::new();
    kept.queue_advisory(&t, decided("dec_2", "Use Valkey", None, 2, T0));
    kept.queue_advisory(&t, decided("dec_9", "Other", None, 2, T0 + 1));
    let told = kept.take_pending_advisory(&t, "msg-1", &none, T0 + 2).expect("handed to the turn");
    assert!(told.contains("Use Valkey") && told.contains("Other"), "{told}");
    assert!(kept.pending_for(&t).is_empty(), "handed, nothing waits");
    // D3 replaces D2, told live while the turn runs.
    kept.told_change(&t, &decided("dec_3", "Use Dragonfly", Some("dec_2"), 4, T0 + 3));
    // The turn's message is put back: only what D3 does not replace waits.
    kept.restore_advisory(&t, "msg-1");
    assert_eq!(ids(kept.pending_for(&t)), vec!["dec_9"], "the replaced decision is never put back");

    // Replaced by the same title too, and a handed list it empties is let
    // go: nothing comes back for that message.
    let u = thread(2);
    let mut alone = ReactiveStaleWork::new();
    alone.queue_advisory(&u, decided("dec_a", "Cache backend", None, 1, T0));
    alone.take_pending_advisory(&u, "msg-2", &none, T0 + 1).expect("handed to the turn");
    alone.told_change(&u, &decided("dec_b", "cache  BACKEND.", None, 2, T0 + 2));
    alone.restore_advisory(&u, "msg-2");
    assert!(alone.pending_for(&u).is_empty(), "{:?}", ids(alone.pending_for(&u)));

    // Without a decision that replaces it, the handed one is put back whole.
    let v = thread(3);
    let mut kept_whole = ReactiveStaleWork::new();
    kept_whole.queue_advisory(&v, decided("dec_2", "Use Valkey", None, 2, T0));
    kept_whole.take_pending_advisory(&v, "msg-3", &none, T0 + 1).expect("handed to the turn");
    kept_whole.told_change(&v, &decided("dec_7", "Unrelated", None, 3, T0 + 2));
    kept_whole.restore_advisory(&v, "msg-3");
    assert_eq!(ids(kept_whole.pending_for(&v)), vec!["dec_2"]);
}

/// HM-15b Pillar 1: the turn-end wake a cooldown-held change asks for is
/// consumed when it is told (handed to a turn, or told live); put back
/// unanswered it waits for the next turn, waking nothing; and the wake's
/// message ends in the woken turn's tail, told once.
#[test]
fn a_turn_end_wake_is_consumed_once_told_and_ends_in_the_woken_tail() {
    let t = thread(1);
    let none = HashSet::new();
    let mut kept = ReactiveStaleWork::new();
    kept.queue_advisory(&t, waking(decided("dec_3", "Use Dragonfly", Some("dec_2"), 4, T0)));
    assert!(kept.wakes_on_turn_end(&t));
    let told = kept.take_pending_advisory(&t, "msg-1", &none, T0 + 1).expect("told");
    assert!(told.contains("Use Dragonfly"), "{told}");
    assert!(!kept.wakes_on_turn_end(&t), "handed to a turn: no wake");
    kept.restore_advisory(&t, "msg-1");
    assert_eq!(kept.pending_for(&t).len(), 1, "put back");
    assert!(!kept.wakes_on_turn_end(&t), "put back, it waits for the next turn, waking nothing");

    // Told live: nothing waits.
    let u = thread(2);
    kept.queue_advisory(&u, waking(decided("dec_3", "Use Dragonfly", Some("dec_2"), 4, T0)));
    kept.told_now(&u, StaleSourceKind::Decision, "dec_3");
    assert!(kept.pending_for(&u).is_empty());

    // A wake cleared (a turn that did not complete, a cap) keeps the change.
    let v = thread(3);
    kept.queue_advisory(&v, waking(decided("dec_3", "Use Dragonfly", Some("dec_2"), 4, T0)));
    kept.clear_turn_end_wake(&v);
    assert_eq!(kept.pending_for(&v).len(), 1);
    assert!(!kept.wakes_on_turn_end(&v));

    // Taken for a wake and refused: back, waking nothing; walled: gone.
    let w = thread(4);
    kept.queue_advisory(&w, waking(decided("dec_3", "Use Dragonfly", Some("dec_2"), 4, T0)));
    kept.queue_advisory(&w, decided("dec_7", "Other", None, 5, T0 + 1));
    let list = kept.take_pending(&w);
    assert!(kept.pending_for(&w).is_empty());
    let text = format_turn_end_wake(&list, |_| false).expect("a wake's words").text;
    assert!(text.ends_with(WAKE_NOTICE_TAIL), "{text}");
    assert!(text.contains("Use Dragonfly") && text.contains("Other"), "{text}");
    assert_eq!(text.matches(WAKE_NOTICE_TAIL).count(), 1, "the woken tail once: {text}");
    assert!(text.len() <= ADVISORY_MOST, "{}", text.len());
    kept.restore_pending(&w, list);
    assert_eq!(kept.pending_for(&w).len(), 2);
    assert!(!kept.wakes_on_turn_end(&w));
    kept.drop_walled(&w, &[(StaleSourceKind::Decision, "dec_3".into())]);
    assert_eq!(ids(kept.pending_for(&w)), vec!["dec_7"]);

    // A long notice keeps the woken tail whole.
    let long = format!("{STALE} {}. Check whether your current work needs an update.", "word ".repeat(200));
    let one = vec![PendingAdvisory::new(StaleSourceKind::Rule, "rul_1", 1, long, T0)];
    let text = format_turn_end_wake(&one, |_| false).unwrap().text;
    assert!(text.ends_with(WAKE_NOTICE_TAIL) && text.len() <= STALE_NOTICE_MOST, "{} bytes", text.len());
    assert_eq!(format_turn_end_wake(&[], |_| false), None);
}

/// HM-15b Pillar 4: a member's or a thread's turn handed to a thread the
/// planner woke ends the planner's hold on waking it again; the hub's own
/// (a wake, a carry-on) does not.
#[test]
fn a_members_turn_lets_a_stale_woken_thread_be_woken_again() {
    let (t, member) = (thread(1), Actor::Member { member: IdGen::new().id(T0) });
    let mut kept = ReactiveStaleWork::new();
    let wake = ReactiveAction::WakeIdle { thread: t.clone(), notice: "woken".into(), no_cascade: true, next_depth: 1 };
    kept.guard.record_dispatched(&StaleSourceEvent::FileChanged { path: "a.md".into(), source_thread: None, rev: 1 }, &wake, T0);
    assert!(kept.guard.was_stale_woken(&t, T0));
    kept.handed_by(&t, "again-1", &Actor::Hub, true, T0 + 1);
    assert!(kept.guard.was_stale_woken(&t, T0 + 1), "the hub's own turn keeps it");
    kept.handed_by(&t, "msg-1", &member, false, T0 + 2);
    assert!(!kept.guard.was_stale_woken(&t, T0 + 2), "a member's turn is its own again");
    kept.guard.record_dispatched(&StaleSourceEvent::FileChanged { path: "a.md".into(), source_thread: None, rev: 2 }, &wake, T0 + 3);
    kept.handed_by(&t, "msg-2", &Actor::Thread { thread: thread(9) }, false, T0 + 4);
    assert!(!kept.guard.was_stale_woken(&t, T0 + 4), "so is another thread's");
}

/// HM-15b Pillar 4: each hub keeps its own requests, forgotten with the
/// thread, bounded.
#[test]
fn each_hub_keeps_its_own_remembered_requests() {
    let (t, u) = (thread(1), thread(2));
    let a = ReactiveStaleWork::new().with_remembered(RememberedRequests::new());
    let b = RememberedRequests::new();
    a.remembered.remember(&t, "Fix the sync of boot-notes.md", T0);
    assert_eq!(a.remembered.get(&t).as_deref(), Some("Fix the sync of boot-notes.md"));
    assert_eq!(b.get(&t), None, "another hub's ledger knows nothing of it");
    b.remember(&u, "Another", T0);
    assert_eq!(a.remembered.get(&u), None);
    let mut a = a;
    a.forget(&t);
    assert_eq!(a.remembered.get(&t), None, "forgotten with the thread");
    assert!(a.remembered.is_empty());
    for n in 0..4_100 {
        b.remember(&thread(10 + n), "x", T0 + n);
    }
    assert_eq!(b.len(), 4_096, "bounded");
    assert_eq!(b.get(&thread(10)), None, "the oldest go first");
}

// ================================================== HM-15b (end to end)

/// The price D3 settles on, replacing D2 ([`REPRICED`]).
const FINAL_PRICE: &str = "The Pro tier price is now $49 per month, up from $39";
/// D4, replacing D3.
const LAST_PRICE: &str = "The Pro tier price is now $59 per month, up from $49";
const PULSE_HEAD: &str = "[Project pulse]";

/// Ends the running turn of `thread` as `mark` says, after `words` of its
/// own (none: it wrote nothing), not waiting for it to rest.
async fn end_as(world: &mut World, thread: &str, words: Option<&str>, mark: TurnMark) {
    let id = thread_id(thread);
    if let Some(words) = words {
        let seq = world.next_seq(&id);
        world.node.send(&NodeFrame::Entry(text_piece(&id, seq, seq, false, words))).await;
    }
    let seq = world.next_seq(&id);
    world.node.send(&NodeFrame::Entry(mark_piece(&id, seq, mark))).await;
    world.until("the end, acknowledged", |frame| acked(frame, &id, seq)).await;
}

fn failed_at(error: &str) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

/// A rate limit: held, and run again.
fn limited() -> TurnMark {
    failed_at("429 Too Many Requests")
}

/// Held turns run again soon.
fn quick_retry(config: &mut Config) {
    config.retry_ms = 1_500;
    config.retry_least_ms = 1_000;
    config.retry_most_ms = 3_000;
}

fn context_of(turn: &StartTurn) -> &str {
    turn.message.context.as_deref().unwrap_or_default()
}

/// The pricing page runs; D2 (the owner's repricing, from the pricing
/// thread) steers it; within its steer cooldown D3 replaces D2: held back,
/// kept for its next turn.
struct Superseded {
    project: String,
    pricing: String,
    page: String,
    /// The decision that replaced D2 (D3).
    d3: String,
}

/// The pricing page runs and D2 (the owner's repricing, from the pricing
/// thread) steers it: the project, the pricing thread, the page and D2.
async fn steered_by_d2(world: &mut World, name: &str) -> (String, String, String, String) {
    let project = world.project(name);
    let first = world.client.done("decision.record", json!({ "project": project, "title": "Pro tier price", "statement": "The Pro tier is $29 per month" }))["output"]["id"].as_str().expect("the decision's id").to_owned();
    world.page(&project, "pricing", "Pricing", &["site/pricing"]);
    let pricing = world.thread(&project, "Pricing", "Decide the plans and the Pro tier price per month", &[]);
    let page = world.thread(&project, "Pricing page", "Landing page table: Free, Pro tier price $29 per month, Team $99", &["site/pricing/table.tsx"]);
    world.run(&page, "Update the pricing table").await;
    world.quiet().await;
    let d2 = world.client.done("decision.record", json!({ "project": project, "title": "Pro tier price", "statement": REPRICED, "supersedes": first, "thread": pricing }))["output"]["id"].as_str().expect("D2's id").to_owned();
    let id = thread_id(&page);
    world
        .until("the page's stale-work steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == id && has_notice(&steer.message.text) => Some(()),
            _ => None,
        })
        .await;
    (project, pricing, page, d2)
}

/// D3 replacing `d2`, within the page's steer cooldown (no time has
/// passed): its id.
fn record_d3(world: &mut World, project: &str, pricing: &str, d2: &str) -> String {
    world.client.done("decision.record", json!({ "project": project, "title": "Pro tier price", "statement": FINAL_PRICE, "supersedes": d2, "thread": pricing }))["output"]["id"].as_str().expect("D3's id").to_owned()
}

async fn steered_then_superseded(world: &mut World, name: &str) -> Superseded {
    let (project, pricing, page, d2) = steered_by_d2(world, name).await;
    let d3 = record_d3(world, &project, &pricing, &d2);
    world.quiet().await;
    let steered = world.steers_of(&page).iter().filter(|steer| has_notice(&steer.message.text)).count();
    assert_eq!(steered, 1, "D3 is held back by the steer cooldown");
    assert_eq!(world.turns_of(&page).len(), 1);
    Superseded { project, pricing, page, d3 }
}

/// HM-15b Pillar 1 (HiveBench `S04-decision-thrash`): a high change held
/// back by a running thread's steer cooldown wakes it once its turn
/// completes, told the newest decision alone (never the one it replaced),
/// in the woken turn's words; told once, it wakes it no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_held_by_the_steer_cooldown_wakes_the_thread_once_its_turn_completes() {
    let mut world = World::start("reactive-turn-end-wake").await;
    let s = steered_then_superseded(&mut world, "Turn-end wake").await;
    end_as(&mut world, &s.page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;

    let woken = world.take_turn(&s.page, 1).await;
    let text = &woken.message.text;
    assert!(has_notice(text) && text.contains("$49") && text.ends_with(WAKE_NOTICE_TAIL), "{text}");
    assert_eq!(text.matches(STALE).count(), 1, "the newest decision alone: {text}");
    assert!(text.len() <= ADVISORY_MOST, "{}", text.len());
    assert!(matches!(woken.message.from, MessageFrom::System { .. }), "{:?}", woken.message.from);
    assert!(!has_notice(context_of(&woken)), "told once, never again in its context: {:?}", woken.message.context);
    assert_eq!(world.stale_bytes(&s.pricing), 0, "the thread it came from is told nothing");

    // The woken turn completes: nothing waits, and no second wake comes.
    end_as(&mut world, &s.page, Some("The table shows $49."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 2, "woken once");
    let _ = s.project;
    world.stop().await;
}

/// HiveBench `S04-decision-thrash`, its last reversal landing while the
/// page runs the turn it was woken for the one before: that turn told it
/// D3, D4 replaces D3 and is held back by the wake's cooldown, so the page
/// is woken once more as it ends, told D4 alone. A change that reverses
/// nothing it was told still never wakes it twice in a row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_decision_reversed_during_its_own_wake_wakes_the_thread_once_more() {
    let mut world = World::start("reactive-turn-end-reversal").await;
    let s = steered_then_superseded(&mut world, "Turn-end reversal").await;
    end_as(&mut world, &s.page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;
    let woken = world.take_turn(&s.page, 1).await;
    assert!(woken.message.text.contains("$49"), "{}", woken.message.text);

    world.client.done("decision.record", json!({ "project": s.project, "title": "Pro tier price", "statement": LAST_PRICE, "supersedes": s.d3, "thread": s.pricing }));
    world.quiet().await;
    assert_eq!(world.steers_of(&s.page).iter().filter(|steer| has_notice(&steer.message.text)).count(), 1, "D4 is held back: the wake is still cooling");
    end_as(&mut world, &s.page, Some("The table shows $49."), ended(TurnOutcome::Completed)).await;

    let again = world.take_turn(&s.page, 2).await;
    let text = &again.message.text;
    assert!(has_notice(text) && text.contains("$59") && text.ends_with(WAKE_NOTICE_TAIL), "{text}");
    assert_eq!(text.matches(STALE).count(), 1, "D4 alone: {text}");

    assert_eq!(world.stale_bytes(&s.pricing), 0, "the thread the decisions came from is told none of them");

    // A rule on its topic lands during that turn: it reverses nothing the
    // page was told, so the page is left at rest.
    let rule = "The landing page pricing table quotes the Pro tier price per month";
    world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": s.project }, "text": rule, "origin": world.said(rule) }));
    world.quiet().await;
    end_as(&mut world, &s.page, Some("The table shows $59."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 3, "once per reversal, never for anything else");
    // The rule is the owner's, so the pricing thread hears it, and it alone.
    let heard: Vec<String> = world.turns_of(&s.pricing).into_iter().map(|turn| turn.message.text).filter(|text| has_notice(text)).collect();
    assert!(heard.iter().all(|text| text.contains("A project rule changed") && !text.contains("A decision was replaced")), "{heard:?}");
    world.stop().await;
}

/// The same, a newer rule landing in that wake turn after D4, the two too
/// long for one wake: the page is woken told D4, what the wake is for. The
/// rule, not told by the wake, is told once in that turn's context, and
/// wakes the page no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reversal_is_told_by_its_wake_however_much_came_after_it() {
    let mut world = World::start("reactive-turn-end-reversal-first").await;
    let s = steered_then_superseded(&mut world, "Reversal first").await;
    end_as(&mut world, &s.page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;
    let woken = world.take_turn(&s.page, 1).await;
    assert!(woken.message.text.contains("$49"), "{}", woken.message.text);

    world.client.done("decision.record", json!({ "project": s.project, "title": "Pro tier price", "statement": LAST_PRICE, "supersedes": s.d3, "thread": s.pricing }));
    world.quiet().await;
    let rule = "The landing page pricing table quotes the Pro tier price per month";
    world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": s.project }, "text": rule, "origin": world.said(rule) }));
    world.quiet().await;
    end_as(&mut world, &s.page, Some("The table shows $49."), ended(TurnOutcome::Completed)).await;

    let again = world.take_turn(&s.page, 2).await;
    let text = &again.message.text;
    assert!(has_notice(text) && text.contains("$59") && text.contains(WAKE_NOTICE_TAIL), "{text}");
    assert!(!text.contains(rule) && text.ends_with("(1 more change may bear on your work.)"), "the premise: no room for both: {text}");
    assert!(text.len() <= ADVISORY_MOST, "{}", text.len());
    // By the project pulse here, which tells the rule too: so not again as a
    // stale-work notice.
    let context = context_of(&again);
    assert!(context.matches(rule).count() == 1 && !has_notice(context), "what was left out is told as that turn starts, once: {context}");

    end_as(&mut world, &s.page, Some("The table shows $59."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 3, "and wakes it no more");
    let next = member_turn(&mut world, &s.page).await;
    assert!(!has_notice(context_of(&next)), "told once: {:?}", next.message.context);
    world.stop().await;
}

/// A page told D3 live, then moved to another project: a decision there of
/// the same title reverses nothing it was told, and a topic alone wakes no
/// thread at rest, so it is left there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_moved_thread_is_not_woken_by_a_like_titled_decision_of_its_new_project() {
    let mut world = World::start_config("reactive-moved-reversal", 32, false, |config| config.stale_wake_idle_topic = false).await;
    let s = steered_then_superseded(&mut world, "Moved from").await;
    end_as(&mut world, &s.page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;
    let woken = world.take_turn(&s.page, 1).await;
    assert!(woken.message.text.contains("$49"), "{}", woken.message.text);
    end_as(&mut world, &s.page, Some("The table shows $49."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);

    let there = world.project("Moved to");
    let plans = world.thread(&there, "Pricing", "Decide the plans and the Pro tier price per month", &[]);
    world.client.done("thread.move", json!({ "thread": s.page, "project": there }));
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 2, "the premise: at rest in its new project");
    world.client.done("decision.record", json!({ "project": there, "title": "Pro tier price", "statement": LAST_PRICE, "thread": plans }));
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 2, "woken for what reverses nothing it was told");
    let next = member_turn(&mut world, &s.page).await;
    assert!(context_of(&next).contains("$59"), "the premise: the decision bears on it, told on its next turn: {:?}", next.message.context);
    world.stop().await;
}

/// HiveBench `S04-decision-thrash`, its last reversal landing just after
/// the page's wake for the one before has ended, as the hub runs by default
/// (a topic alone wakes no thread at rest): the page is woken for D4, told
/// it alone; a rule on the same topic still leaves it at rest.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_decision_reversed_just_after_its_own_wake_ended_wakes_the_thread() {
    let mut world = World::start_config("reactive-idle-reversal", 32, false, |config| config.stale_wake_idle_topic = false).await;
    let s = steered_then_superseded(&mut world, "Idle reversal").await;
    end_as(&mut world, &s.page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;
    let woken = world.take_turn(&s.page, 1).await;
    assert!(woken.message.text.contains("$49"), "{}", woken.message.text);
    end_as(&mut world, &s.page, Some("The table shows $49."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 2, "the premise: at rest, on D3");

    world.client.done("decision.record", json!({ "project": s.project, "title": "Pro tier price", "statement": LAST_PRICE, "supersedes": s.d3, "thread": s.pricing }));
    let again = world.take_turn(&s.page, 2).await;
    let text = &again.message.text;
    assert!(has_notice(text) && text.contains("$59") && text.ends_with(WAKE_NOTICE_TAIL), "{text}");
    assert_eq!(text.matches(STALE).count(), 1, "D4 alone: {text}");
    end_as(&mut world, &s.page, Some("The table shows $59."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);

    let rule = "The landing page pricing table quotes the Pro tier price per month";
    world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": s.project }, "text": rule, "origin": world.said(rule) }));
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 3, "a topic alone wakes nothing at rest");
    world.stop().await;
}

/// HM-15b Pillar 1: a turn that does not complete (it failed) wakes
/// nothing; the held change is told on the thread's next turn instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_held_by_the_steer_cooldown_wakes_nothing_when_its_turn_fails() {
    let mut world = World::start("reactive-turn-end-failed").await;
    let s = steered_then_superseded(&mut world, "Turn-end failed").await;
    end_as(&mut world, &s.page, Some("Half the table."), failed_at("invalid_request_error: the request was malformed")).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 1, "no wake for a turn that failed");

    let next = world.run(&s.page, "Go on").await;
    // Told once: by its advisory, or by the pulse delta that tells the
    // same decision already (HM-6 × HM-9b).
    assert!(context_of(&next).contains("$49"), "told on its next turn: {:?}", next.message.context);
    assert!(!context_of(&next).contains("$39 per month, up from $29"), "never the decision it replaced: {:?}", next.message.context);
    world.end(&s.page).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 2);
    world.stop().await;
}

/// HM-15b Pillar 1, failing closed: a thread with a message waiting is
/// never woken as its turn completes; that message's turn is told the
/// held change instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_held_by_the_steer_cooldown_rides_with_a_queued_message_instead_of_waking() {
    let mut world = World::start("reactive-turn-end-queued").await;
    let s = steered_then_superseded(&mut world, "Turn-end queued").await;
    world.client.done("thread.send", json!({ "thread": s.page, "text": "And the footer" }));
    let row = world.row(&s.page);
    assert!(row["queued"].as_array().is_some_and(|queued| !queued.is_empty()), "the premise: it waits in the queue: {row}");
    end_as(&mut world, &s.page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;

    let next = world.take_turn(&s.page, 1).await;
    assert_eq!(next.message.text, "And the footer");
    assert!(context_of(&next).contains("$49"), "told with the queued message's turn: {:?}", next.message.context);
    world.end(&s.page).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 2, "never woken besides");
    world.stop().await;
}

/// HM-15b Pillar 1: what a turn-end wake reads of its thread, fresh and
/// failing closed: a thread at rest of a reacting project may be woken, a
/// change it may not see (a straddler, a sealed thread's) is walled; an
/// archived thread, one unknown, or one of a project whose memory is off,
/// may not be woken at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_end_wake_reads_the_thread_fresh_and_its_walls_failing_closed() {
    let mut world = World::start("reactive-turn-end-target").await;
    let p = pricing(&mut world, "Turn-end target");
    let vault = world.project("Vault");
    let wall = world.client.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
    world.client.done("project.set_compartment", json!({ "project": vault, "compartment": wall }));
    let places = world.client.get("rows", json!({ "kind": "place" }));
    let place = places.as_array().unwrap().iter().map(|place| &place["row"]).find(|place| place["node"].as_str() == Some(world.node_id.as_str())).and_then(|place| place["id"].as_str()).expect("the machine's place").to_owned();
    world.client.done("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": { "projects": { "kind": "only", "projects": [p.project, vault] }, "threads": { "kind": "none" } } }));
    let clauses = world.thread(&vault, "Clause review", "Contract clauses: the escrow holdback is 14 days", &["contracts/escrow.md"]);
    let straddler = child(&mut world, &p.project, &clauses, "helper", "Table, from the clauses", "Landing page table: Free, Pro tier price $29 per month, Team $99", &["site/pricing/table.tsx"]);
    world.client.done("thread.archive", json!({ "thread": p.auth }));
    world.quiet().await;

    let (page, straddling, archived, unknown, sealed) = (thread_id(&p.page), thread_id(&straddler), thread_id(&p.auth), IdGen::new().id::<ThreadId>(T0 + 99), thread_id(&clauses));
    let now = world.clock.now();
    let read = |world: &World, thread: ThreadId| {
        let sources = vec![
            StaleSourceEvent::DecisionChanged { id: "dec_x".into(), title: "Pro tier price".into(), statement: FINAL_PRICE.into(), supersedes: None, decided_by: DecidedBy::Owner, source_thread: None, rev: 1 },
            StaleSourceEvent::RuleChanged { id: "rul_x".into(), text: "Prices".into(), source_thread: Some(sealed.clone()), rev: 1 },
        ];
        let record = world.hub.record.clone();
        async move { record.read(move |store| turn_end_wake_target(store, &thread, &sources, now)).await.unwrap() }
    };
    let at_page = read(&world, page.clone()).await.expect("the page may be woken");
    assert_eq!(at_page.project, p.project.parse::<ProjectId>().unwrap());
    assert_eq!(at_page.walled, vec![1], "a sealed thread's change is walled, the owner's is not");
    let at_straddler = read(&world, straddling).await.expect("a straddler at rest of a reacting project");
    assert_eq!(at_straddler.walled, vec![0, 1], "a straddler sees no change of its project");
    assert_eq!(read(&world, archived).await, None, "archived");
    assert_eq!(read(&world, unknown).await, None, "unknown");

    memory_off(&mut world.client, &p.project);
    world.quiet().await;
    assert_eq!(read(&world, page).await, None, "its project no longer reacts");
    world.stop().await;
}

/// HM-15b Pillar 3 (HM-4b): a held turn that wrote is run again as the
/// hub's own carry-on; a weighty change lands during the hold and is told
/// with the carry-on, which fails at a rate limit before its harness writes
/// anything: the next run again is told the delta again, never lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_that_fails_before_writing_is_told_its_pulse_delta_again() {
    let mut world = World::start_config("reactive-carry-on-pulse", 32, false, quick_retry).await;
    let (project, _) = world.client.project_with("Spring launch", json!({ "harness": "a-harness" }));
    world.client.done("board.create_channel", json!({ "project": project, "path": "waves/active" }));
    world.client.done("board.task_create", json!({ "project": project, "channel": "waves/active", "text": "Gateway handoff ready for review" }));
    let plan = world.client.created("thread.create", json!({ "title": "Launch plan", "project": project }));
    let first = world.run(&plan, "Plan the launch").await;
    assert!(context_of(&first).contains(PULSE_HEAD), "{:?}", first.message.context);
    world.end(&plan).await;

    // A turn that wrote, then stops at a rate limit: held.
    world.run(&plan, "Go on").await;
    end_as(&mut world, &plan, Some("Working on the plan."), limited()).await;
    // A weighty change during the hold: told at once.
    let outcome = world.client.created("outcome.create", json!({ "project": project, "title": "Daily-Driver UX" }));
    let told = format!("{outcome} Daily-Driver UX");

    let carry = world.take_turn(&plan, 2).await;
    assert!(carry.message.id.starts_with("again-retry-"), "the hub's own carry-on: {}", carry.message.id);
    assert!(context_of(&carry).contains(DELTA_HEAD) && context_of(&carry).contains(&told), "{:?}", carry.message.context);
    // It fails at its first request: nothing written.
    end_as(&mut world, &plan, None, limited()).await;

    let again = world.take_turn(&plan, 3).await;
    assert!(again.message.id.starts_with("again-retry-") && again.message.id != carry.message.id, "{}", again.message.id);
    assert!(context_of(&again).contains(DELTA_HEAD) && context_of(&again).contains(&told), "told the delta again: {:?}", again.message.context);
    end_as(&mut world, &plan, Some("Planned."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&plan, 0, WITHIN);

    // Once one ran, it is noted: the next turn is told it no more.
    world.clock.advance(1_000);
    let after = world.run(&plan, "Thanks").await;
    assert!(!context_of(&after).contains(&told), "{:?}", after.message.context);
    world.stop().await;
}

/// HM-15b Pillar 3 (HM-9b): the same with a stale-work advisory waiting
/// for the next turn: handed to the carry-on that never wrote, it is told
/// again to the run again that follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_that_fails_before_writing_is_told_its_stale_work_again() {
    let mut world = World::start_config("reactive-carry-on-advisory", 32, false, quick_retry).await;
    let s = steered_then_superseded(&mut world, "Carry-on advisory").await;
    // The turn wrote, then stops at a rate limit: held, D3 still waiting.
    end_as(&mut world, &s.page, Some("Half the table."), limited()).await;

    let carry = world.take_turn(&s.page, 1).await;
    assert!(carry.message.id.starts_with("again-retry-"), "{}", carry.message.id);
    assert!(context_of(&carry).contains("$49"), "handed the held change: {:?}", carry.message.context);
    end_as(&mut world, &s.page, None, limited()).await;

    let again = world.take_turn(&s.page, 2).await;
    assert!(again.message.id.starts_with("again-retry-") && again.message.id != carry.message.id, "{}", again.message.id);
    assert!(context_of(&again).contains("$49"), "told it again: {:?}", again.message.context);
    end_as(&mut world, &s.page, Some("The table shows $49."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 3, "no turn-end wake: what waited was told");
    world.stop().await;
}

/// HM-4b R3-N2: a turn handed, its thread archived before its node took
/// it, then brought back: the late ack notes nothing, and the thread is
/// told its whole project pulse again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_archived_before_its_node_took_it_is_told_the_whole_pulse_once_back() {
    let mut world = World::start("reactive-stale-ack").await;
    let (project, _) = world.client.project_with("Spring launch", json!({ "harness": "a-harness" }));
    world.client.done("board.create_channel", json!({ "project": project, "path": "waves/active" }));
    world.client.done("board.task_create", json!({ "project": project, "channel": "waves/active", "text": "Gateway handoff ready for review" }));
    let plan = world.client.created("thread.create", json!({ "title": "Launch plan", "project": project }));
    let first = world.run(&plan, "Plan the launch").await;
    assert!(context_of(&first).contains(PULSE_HEAD), "{:?}", first.message.context);
    world.end(&plan).await;

    world.clock.advance(1_000);
    let outcome = world.client.created("outcome.create", json!({ "project": project, "title": "Daily-Driver UX" }));
    let id = thread_id(&plan);
    let from = world.frames.len();
    world.client.done("thread.send", json!({ "thread": plan, "text": "Go on" }));
    let handed = world
        .until_from(from, "the turn handed", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.clone()),
            _ => None,
        })
        .await;
    assert!(context_of(&handed).contains(DELTA_HEAD), "{:?}", handed.message.context);
    // Archived before its node took it; the node's ack comes late.
    world.client.done("thread.archive", json!({ "thread": plan }));
    world.node.applied(&handed.id).await;
    world.quiet().await;
    world.client.done("thread.unarchive", json!({ "thread": plan }));
    world.quiet().await;

    let back = world.run(&plan, "Where are we?").await;
    let context = context_of(&back);
    assert!(context.contains(PULSE_HEAD), "the whole pulse once back: {context}");
    assert!(context.contains(outcome.as_str()), "{context}");
    world.stop().await;
}

/// HM-15b Pillar 4: a running thread's work is read with both the request
/// its turn started with (the hub's own ledger) and the follow-up waiting
/// in its queue; another hub's ledger knows nothing of the first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_running_threads_request_and_its_queued_follow_up_are_both_its_work() {
    let mut world = World::start("reactive-dual-request").await;
    let project = world.project("Launch app");
    let lead = world.thread(&project, "iOS launch", "Speed up the app launch", &[]);
    world.run(&lead, "Speed up the iOS cold launch and write the plan to boot-notes.md").await;
    world.client.done("thread.send", json!({ "thread": lead, "text": "Then also trim footer-links.md" }));
    let row = world.row(&lead);
    assert!(row["queued"].as_array().is_some_and(|queued| !queued.is_empty()), "the premise: a follow-up waits: {row}");
    assert!(world.hub.remembered_requests().get(&thread_id(&lead)).is_some_and(|request| request.contains("boot-notes.md")), "the hub's own ledger keeps its request");

    let (of, now, id, remembered) = (project.parse::<ProjectId>().unwrap(), world.clock.now(), thread_id(&lead), world.hub.remembered_requests().clone());
    let (ours, another) = world
        .hub
        .record
        .read(move |store| {
            let row = store.find::<pill_proto::Thread>(id.as_str())?.expect("its row");
            let ours = pill_hub::stale_work::narrow_view(store, &remembered, &of, std::slice::from_ref(&row), false, now)?;
            let another = pill_hub::stale_work::narrow_view(store, &RememberedRequests::default(), &of, std::slice::from_ref(&row), false, now)?;
            Ok((ours.work[&id].text.clone(), another.work[&id].text.clone()))
        })
        .await
        .unwrap();
    assert!(ours.contains("boot-notes.md") && ours.contains("footer-links.md"), "both requests: {ours}");
    assert_eq!(ours.matches("boot-notes.md").count(), 1, "each once: {ours}");
    assert!(another.contains("footer-links.md") && !another.contains("boot-notes.md"), "another hub's ledger: {another}");

    // Archived, it is forgotten.
    world.client.done("thread.archive", json!({ "thread": lead }));
    world.quiet().await;
    assert_eq!(world.hub.remembered_requests().get(&thread_id(&lead)), None);
    world.stop().await;
}

/// HM-15b Pillar 4: the threads whose claim ended, read from the items'
/// claims alone: every past claim, a lapsed lease on an open item, a
/// closed or dropped item's holder (past `after` only); never a live claim
/// nor a thread that never claimed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ended_claims_are_read_from_the_claims_alone() {
    let mut world = World::start("reactive-ended-claims").await;
    let project = world.project("Vineyard");
    let thread = |world: &mut World, title: &str| world.thread(&project, title, "Working the vineyard rows", &["vineyard/rows/plan.md"]);
    let (closed, dropped, released, lapsed, holder, chatter) = (thread(&mut world, "Closed"), thread(&mut world, "Dropped"), thread(&mut world, "Released"), thread(&mut world, "Lapsed"), thread(&mut world, "Holder"), thread(&mut world, "Chatter"));
    let claimed = |world: &mut World, title: &str, thread: &str, lease: i64| -> String {
        let filed = world.client.done("item.file", json!({ "project": project, "title": title, "auto_dispatch": false, "claim": { "thread": thread, "lease": lease } }));
        filed["output"]["item"].as_str().unwrap_or_else(|| panic!("{filed}")).to_owned()
    };
    let done = claimed(&mut world, "Prune row one", &closed, 3_600_000);
    world.client.done("item.close", json!({ "item": done, "proof": { "kind": "manual", "note": "Pruned." } }));
    let gone = claimed(&mut world, "Prune row two", &dropped, 3_600_000);
    world.client.done("item.drop", json!({ "item": gone, "note": "Not owed after all." }));
    let let_go = claimed(&mut world, "Prune row three", &released, 3_600_000);
    world.client.done("item.release", json!({ "item": let_go }));
    claimed(&mut world, "Prune row four", &lapsed, MINUTE);
    claimed(&mut world, "Graft row five", &holder, 10 * 3_600_000);
    world.clock.advance(2 * MINUTE);
    world.quiet().await;

    let (of, now) = (project.parse::<ProjectId>().unwrap(), world.clock.now());
    let (all, recent) = world.hub.record.read(move |store| Ok((store.ended_claim_threads_of(&of, now, pill_proto::Revision(0))?, store.ended_claim_threads_of(&of, now, pill_proto::Revision(i64::MAX as u64))?))).await.unwrap();
    for ended in [&closed, &dropped, &released, &lapsed] {
        assert!(all.contains(&thread_id(ended)), "{ended}: its claim ended: {all:?}");
    }
    for open in [&holder, &chatter] {
        assert!(!all.contains(&thread_id(open)), "{open}: a live claim, or none ever: {all:?}");
    }
    assert!(!recent.contains(&thread_id(&closed)) && !recent.contains(&thread_id(&dropped)), "closed items only past `after`: {recent:?}");
    assert!(recent.contains(&thread_id(&released)) && recent.contains(&thread_id(&lapsed)), "open items always: {recent:?}");
    // The view reads them the same: each ended worker is finished.
    let view = view_of(&world, &project).await;
    for ended in [&closed, &dropped, &released, &lapsed] {
        assert!(candidate_of(&view, ended).is_finished, "{ended}");
    }
    assert!(!candidate_of(&view, &holder).is_finished);
    world.stop().await;
}

// ============================================ HM-15b Step 4 (Review 1)

fn cut_under() -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: Some("Run interrupted by engine restart".into()), how: Some(TurnEnd::Cut), grant: None, prompt_persisted: false, turn_id: None }
}

fn quick_cut(config: &mut Config) {
    config.crash_resume_ms = 50;
}

/// A Discussion told its pulse, its second turn running, a weighty change
/// landing under it, cut once it wrote: its carry-on is told the delta.
/// Gives the thread, the delta's words and the carry-on.
async fn cut_carry_on(world: &mut World) -> (String, String, StartTurn) {
    let (plan, told) = cut_as_a_delta_waits(world).await;
    let carry = world.take_turn(&plan, 2).await;
    assert!(carry.message.id.starts_with("again-"), "a carry-on of the hub's own: {}", carry.message.id);
    assert!(context_of(&carry).contains(&told), "the carry-on is told the delta: {:?}", carry.message.context);
    (plan, told, carry)
}

/// [`cut_carry_on`] up to the cut: its carry-on is still to be handed.
/// Gives the thread and the delta's words.
async fn cut_as_a_delta_waits(world: &mut World) -> (String, String) {
    let (project, _) = world.client.project_with("Spring launch", json!({ "harness": "a-harness" }));
    world.client.done("board.create_channel", json!({ "project": project, "path": "waves/active" }));
    world.client.done("board.task_create", json!({ "project": project, "channel": "waves/active", "text": "Gateway handoff ready for review" }));
    let plan = world.client.created("thread.create", json!({ "title": "Launch plan", "project": project }));
    let first = world.run(&plan, "Plan the launch").await;
    assert!(context_of(&first).contains(PULSE_HEAD), "{:?}", first.message.context);
    world.end(&plan).await;
    world.run(&plan, "Go on").await;
    let outcome = world.client.created("outcome.create", json!({ "project": project, "title": "Daily-Driver UX" }));
    let told = format!("{outcome} Daily-Driver UX");
    end_as(world, &plan, Some("Working on the plan."), cut_under()).await;
    (plan, told)
}

/// Review 1 P2-2 (b): a carry-on cut under it before its harness wrote
/// anything takes back what it was handed: the next carry-on is told the
/// delta again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_cut_before_writing_is_told_its_pulse_delta_again() {
    let mut world = World::start_config("reactive-cut-carry-on-unwritten", 32, false, quick_cut).await;
    let (plan, told, carry) = cut_carry_on(&mut world).await;
    end_as(&mut world, &plan, None, cut_under()).await;
    let again = world.take_turn(&plan, 3).await;
    assert!(again.message.id.starts_with("again-") && again.message.id != carry.message.id, "{}", again.message.id);
    assert!(context_of(&again).contains(&told), "told the delta again: {:?}", again.message.context);
    end_as(&mut world, &plan, Some("Planned."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&plan, 0, WITHIN);
    world.stop().await;
}

/// Review 1 P2-2 (b): a carry-on cut after its harness wrote had what it
/// was handed: the next carry-on is not told it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_cut_after_writing_is_not_told_its_pulse_delta_again() {
    let mut world = World::start_config("reactive-cut-carry-on-written", 32, false, quick_cut).await;
    let (plan, told, carry) = cut_carry_on(&mut world).await;
    end_as(&mut world, &plan, Some("Read the outcome; carrying on."), cut_under()).await;
    let again = world.take_turn(&plan, 3).await;
    assert!(again.message.id.starts_with("again-") && again.message.id != carry.message.id, "{}", again.message.id);
    assert!(!context_of(&again).contains(&told), "told once: {:?}", again.message.context);
    end_as(&mut world, &plan, Some("Planned."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&plan, 0, WITHIN);
    world.stop().await;
}

/// Review 1 P2-3: a held message whose harness never read it is run again
/// as `again-retry-`; what stale work hands each run again is kept under
/// the held message's id, so two runs again in a row failing at a rate
/// limit before writing never lose the waiting advisory.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_unread_message_keeps_its_stale_work_across_runs_again() {
    let mut world = World::start_config("reactive-held-unread-advisory", 32, false, quick_retry).await;
    let s = steered_then_superseded(&mut world, "Held unread").await;
    // Its turn stops at a rate limit before its harness wrote: held, its
    // own message unread, D3 still waiting.
    end_as(&mut world, &s.page, None, limited()).await;
    let first = world.take_turn(&s.page, 1).await;
    assert!(first.message.id.starts_with("again-retry-") && first.message.text == "Update the pricing table", "run again with its own message: {:?}", first.message);
    assert!(context_of(&first).contains("$49"), "handed the held change: {:?}", first.message.context);
    end_as(&mut world, &s.page, None, limited()).await;

    let second = world.take_turn(&s.page, 2).await;
    assert!(second.message.id.starts_with("again-retry-") && second.message.id != first.message.id, "{}", second.message.id);
    assert!(context_of(&second).contains("$49"), "told it again: {:?}", second.message.context);
    end_as(&mut world, &s.page, None, limited()).await;

    let third = world.take_turn(&s.page, 3).await;
    assert!(context_of(&third).contains("$49"), "and again: {:?}", third.message.context);
    end_as(&mut world, &s.page, Some("The table shows $49."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.stop().await;
}

/// Review 1 P2-4: a thread waiting in the queue is read by its queued
/// request alone, never by the request of a turn of its that ended: its
/// old words matching a leader's drive never tell it to stand down.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_thread_is_never_read_by_its_ended_turns_request() {
    let mut world = World::start_with("reactive-queued-old-request", 1, false).await;
    let project = world.project("Launch app");
    const ASK: &str = "Speed up the iOS cold launch and write the fix plan to boot-notes.md, measuring each phase of startup";
    let lead = world.thread(&project, "iOS launch", "Launch speed", &["app/launch/boot.swift"]);
    let helper = world.thread(&project, "Helper", "Odd jobs", &["web/i18n/de.json"]);
    // The helper's earlier turn asked what the leader does now.
    world.run(&helper, ASK).await;
    world.end(&helper).await;
    world.run(&lead, ASK).await;
    // A new request of its own waits for room behind the leader.
    world.client.done("thread.send", json!({ "thread": helper, "text": "Translate the pricing page into German" }));
    world.quiet().await;
    assert_eq!(world.state(&helper), "queued", "the premise: it waits in the queue");
    assert!(world.hub.remembered_requests().get(&thread_id(&helper)).is_some_and(|request| request.contains("boot-notes.md")), "the premise: its ended turn's request is remembered");

    let (of, now, remembered, leader, queued) = (project.parse::<ProjectId>().unwrap(), world.clock.now(), world.hub.remembered_requests().clone(), thread_id(&lead), thread_id(&helper));
    let (text, targets) = world
        .hub
        .record
        .read(move |store| {
            let view = pill_hub::stale_work::drive_view(store, &remembered, &of, &leader, now)?;
            let text = view.work[&queued].text.clone();
            let targets: Vec<ThreadId> = pill_hub::stale_work::duplicate_targets(&leader, &view, &pill_hub::stale_work::project_words(&view.name), &StaleDispatchGuard::new()).into_iter().map(|(thread, _, _)| thread).collect();
            Ok((text, targets))
        })
        .await
        .unwrap();
    assert!(text.contains("German") && !text.contains("boot-notes.md"), "its queued request alone: {text}");
    assert!(!targets.contains(&thread_id(&helper)), "never told to stand down for its old words: {targets:?}");
    world.stop().await;
}

// ================================================================== HM-16

/// HM-16 (A1): a thread the planner woke keeps that wake in the record: a
/// hub started again (its guard empty) never wakes it while that wake is
/// still its last turn, and a turn-end wake reads it too. A member's turn
/// makes it wakeable again, and so does any other message of the hub's
/// after it (a job's report): only a stale wake is held.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stale_woken_thread_stays_unwakeable_across_a_restart_until_another_turn_is_its_own() {
    let mut world = World::start("reactive-stale-work-durable-wake").await;
    let p = pricing(&mut world, "Durable wake");
    woken_page(&mut world, &p).await;
    world.end(&p.page).await;
    world.end(&p.deck).await;
    world.quiet().await;

    let view = view_of(&world, &p.project).await;
    let page = candidate_of(&view, &p.page);
    assert!(page.last_turn_by_hub && page.last_turn_was_stale_wake, "the record keeps the wake: {page:?}");
    let deck = candidate_of(&view, &p.deck);
    assert!(!deck.last_turn_was_stale_wake, "a member's turn last: {deck:?}");

    // As a hub started again plans it: a guard that remembers nothing.
    let project: ProjectId = p.project.parse().unwrap();
    let changed = |rev| StaleSourceEvent::FileChanged { path: "site/pricing/table.tsx".into(), source_thread: None, rev };
    let plan_fresh = |view: &pill_hub::stale_work::ProjectView, now, rev| {
        let ctx = PlanContext { project: &project, project_folders: &view.folders, source_label: "the owner", policy: ReactivePolicy::default(), now };
        StaleWorkPlanner::plan(&ctx, &changed(rev), &view.candidates, &StaleDispatchGuard::new())
    };
    let now = world.clock.now() + 10 * MINUTE;
    let plan = plan_fresh(&view, now, 1);
    let told = plan.for_thread(&thread_id(&p.page)).expect("the page matches");
    assert!(matches!(told.action, ReactiveAction::QueueNextTurnAdvisory { .. }) && told.downgraded == Some(pill_hub::stale_work::Downgrade::NoWake), "{told:?}");
    assert_eq!(plan.woken(), 0, "{plan:?}");
    // A turn-end wake reads it as well.
    let (id, at) = (thread_id(&p.page), world.clock.now());
    let target = world.hub.record.read(move |store| turn_end_wake_target(store, &id, &[], at)).await.unwrap().expect("at rest, wakeable but for its last turn");
    assert!(target.turn_by_hub && target.last_turn_was_stale_wake, "{target:?}");

    // A member's turn: wakeable again.
    member_turn(&mut world, &p.page).await;
    world.quiet().await;
    let view = view_of(&world, &p.project).await;
    let page = candidate_of(&view, &p.page);
    assert!(!page.last_turn_by_hub && !page.last_turn_was_stale_wake, "{page:?}");
    // Its last turn the hub's again, but no stale wake (a job's report):
    // woken as before.
    world.change_thread(&p.page, |row| row.turn_by = Some(Actor::Hub)).await;
    let view = view_of(&world, &p.project).await;
    let page = candidate_of(&view, &p.page);
    assert!(page.last_turn_by_hub && !page.last_turn_was_stale_wake, "{page:?}");
    let now = world.clock.now() + 10 * MINUTE;
    assert_eq!(plan_fresh(&view, now, 2).for_thread(&thread_id(&p.page)).map(|planned| matches!(planned.action, ReactiveAction::WakeIdle { .. })), Some(true));

    world.stop().await;
}

/// HM-16 (A2): a medium change never steers a turn a stale wake started,
/// however long after the wake: told on the thread's next turn instead. A
/// running thread on a turn of its own is steered by the same change.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_medium_change_never_steers_a_woken_turn_mid_flight() {
    let mut world = World::start("reactive-stale-work-wake-turn").await;
    let p = pricing(&mut world, "Wake turn");
    woken_page(&mut world, &p).await;
    world.quiet().await;
    let page_steers = |world: &World| world.steers_of(&p.page).iter().filter(|steer| has_notice(&steer.message.text)).count();
    assert_eq!(page_steers(&world), 0);

    // Well past every cooldown, an agent's decision both running threads'
    // words match (medium at most: it replaces nothing, nor is it the
    // owner's). A plain wiki write would not do: no medium wiki match steers
    // a running turn at all (#35663).
    world.clock.advance(3 * MINUTE);
    world.as_thread(&p.auth).done(
        "decision.record",
        json!({ "project": p.project, "title": "Landing table, sales slides and Team tier", "statement": "The landing table and the sales slides quote the Team tier" }),
    );
    let deck = thread_id(&p.deck);
    world
        .until("the deck's steer of the decision", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == deck && steer.message.text.contains("Landing table") => Some(()),
            _ => None,
        })
        .await;
    world.quiet().await;
    assert_eq!(page_steers(&world), 0, "the woken turn was steered mid-flight");

    // Its next turn is told.
    world.end(&p.page).await;
    let next = member_turn(&mut world, &p.page).await;
    let context = next.message.context.clone().unwrap_or_default();
    // Told once, whichever block tells it: the stale-work advisory, or the
    // project pulse delta (which a decision's advisory then leaves out).
    assert!(context.contains("Landing table"), "told on its next turn: {context}");
    world.end(&p.deck).await;

    world.stop().await;
}

/// HM-16 (Review 1 M2): which turns are a stale wake's
/// ([`ReactiveStaleWork::is_stale_wake_running`]): one handed a wake's
/// message (and handed it again, or steered within it) until it ends; an
/// inherited first turn until a message not of the reaction is handed;
/// never a steered turn of the thread's own.
#[test]
fn a_turn_is_a_stale_wakes_from_its_message_until_it_ends() {
    let mut stale = ReactiveStaleWork::new();
    let (woken, steered, inherited) = (thread(1), thread(2), thread(3));

    stale.mark_wake(&woken, 1, "wake-1", T0);
    assert!(!stale.is_stale_wake_running(&woken), "queued, not under way");
    stale.handed(&woken, "wake-1", false, T0);
    assert!(stale.is_stale_wake_running(&woken), "handed its wake");
    stale.handed(&woken, "wake-1", false, T0 + 1);
    assert!(stale.is_stale_wake_running(&woken), "handed again");
    stale.mark_steered(&woken, 1, Some("wake-1"), T0 + 2);
    assert!(stale.is_stale_wake_running(&woken), "a steer into it keeps it a wake's");
    stale.turn_ended(&woken, T0 + 3);
    assert!(!stale.is_stale_wake_running(&woken), "ended");

    stale.mark_steered(&steered, 1, Some("member-1"), T0);
    assert!(!stale.is_stale_wake_running(&steered), "a steered turn of its own");
    stale.handed(&steered, "member-1", false, T0 + 1);
    assert!(!stale.is_stale_wake_running(&steered), "handed again, still its own");

    stale.mark_inherited(&inherited, 1, T0);
    stale.handed(&inherited, "first", false, T0);
    assert!(stale.is_stale_wake_running(&inherited), "its first turn, reacted work's");
    stale.handed(&inherited, "member-2", false, T0 + 1);
    assert!(!stale.is_stale_wake_running(&inherited), "a message not of the reaction");
}

// ====================== one project's view, read alone (itm_01MA8M4JMC4979MS45F7F0WWBG)

/// What `turn_end_wake_target` read before itm_01MA8M4JMC4979MS45F7F0WWBG:
/// the whole project's view ([`project_view`]), for one thread's place in
/// it. The reference the read of the thread alone is held to.
fn turn_end_target_by_view(store: &pill_record::SqliteStore, thread: &ThreadId, sources: &[StaleSourceEvent], now: i64) -> Result<Option<TurnEndTarget>, pill_record::StoreError> {
    let Some(row) = store.find::<pill_proto::Thread>(thread.as_str())? else { return Ok(None) };
    if !matches!(row.state, pill_proto::ThreadState::Warm | pill_proto::ThreadState::Asleep) || !row.queued.is_empty() || contact_owned(&row) || row.origin.is_hidden_hub() {
        return Ok(None);
    }
    let Some(project) = row.project.clone() else { return Ok(None) };
    let Some(project_row) = store.find::<Project>(project.as_str())? else { return Ok(None) };
    if !reactive_enabled(&project_row) {
        return Ok(None);
    }
    let view = project_view(store, &project, now)?;
    let Some(candidate) = view.candidates.iter().find(|candidate| &candidate.thread_id == thread) else { return Ok(None) };
    if candidate.is_finished || candidate.is_long_idle || candidate.is_failed_never_started || candidate.is_archived || candidate.is_hidden_check_in || !candidate.memory_enabled {
        return Ok(None);
    }
    let walled = sources.iter().enumerate().filter(|(_, source)| !sees_source(store, thread, &project, source, now)).map(|(at, _)| at).collect();
    Ok(Some(TurnEndTarget { project, turn_by_hub: row.turn_by == Some(Actor::Hub), last_turn_was_stale_wake: candidate.last_turn_was_stale_wake, walled }))
}

/// itm_01MA8M4JMC4979MS45F7F0WWBG §3.2: a turn-end wake reads its thread
/// alone, never its project's other threads, and classes it exactly as the
/// project's view does: claims ended (closed, dropped, released, lapsed),
/// live (its own, its parent's, another item's), a discussion whose last
/// turn is a member's, long idle with and without a claim, recent, never
/// turned, failed before it began and after it ran, a message queued
/// still, its last turn the hub's, the planner's own wake last, finished,
/// running and archived, now and two days on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_end_wake_reads_its_thread_alone_as_the_project_view_classes_it() {
    let mut world = World::start("reactive-turn-end-alone").await;
    let p = pricing(&mut world, "Alone");
    let project = p.project.clone();
    const PLAN: &str = "orchard/rows/plan.md";
    let thread = |world: &mut World, title: &str| world.thread(&project, title, "Working the orchard rows", &[PLAN]);
    let closed = thread(&mut world, "Closed worker");
    let dropped = thread(&mut world, "Dropped worker");
    let released = thread(&mut world, "Released worker");
    let lapsed = thread(&mut world, "Lapsed worker");
    let holder = thread(&mut world, "Holder");
    let moved_on = thread(&mut world, "Moved on");
    let chatter = thread(&mut world, "Chatter");
    let discussion = thread(&mut world, "Discussion");
    let rested = thread(&mut world, "Rested");
    let rested_holder = thread(&mut world, "Rested holder");
    let recent = thread(&mut world, "Recent");
    let never = thread(&mut world, "Never");
    let failed = thread(&mut world, "Failed");
    let ran = thread(&mut world, "Ran");
    let waiting = thread(&mut world, "Waiting");
    let hub_last = thread(&mut world, "Hub last");
    let finished = thread(&mut world, "Finished");
    let running = thread(&mut world, "Running");
    let archived = thread(&mut world, "Archived");
    let helper = world.as_thread(&holder).created("thread.create", json!({ "title": "Row tests", "project": project, "harness": "a-harness", "parent": { "thread": holder, "as": "helper" } }));
    world.change_thread(&helper, |row| row.paths = vec![PLAN.into()]).await;
    let claimed = |world: &mut World, title: &str, thread: &str, lease: i64| -> String {
        let filed = world.client.done("item.file", json!({ "project": project, "title": title, "auto_dispatch": false, "claim": { "thread": thread, "lease": lease } }));
        filed["output"]["item"].as_str().unwrap_or_else(|| panic!("{filed}")).to_owned()
    };
    let done = claimed(&mut world, "Prune row one", &closed, 3_600_000);
    world.client.done("item.close", json!({ "item": done, "proof": { "kind": "manual", "note": "Pruned." } }));
    let gone = claimed(&mut world, "Prune row two", &dropped, 3_600_000);
    world.client.done("item.drop", json!({ "item": gone, "note": "Not owed after all." }));
    let let_go = claimed(&mut world, "Prune row three", &released, 3_600_000);
    world.client.done("item.release", json!({ "item": let_go }));
    claimed(&mut world, "Prune row four", &lapsed, MINUTE);
    claimed(&mut world, "Graft row five", &holder, 10 * 3_600_000);
    let earlier = claimed(&mut world, "Prune row six", &moved_on, 3_600_000);
    world.client.done("item.close", json!({ "item": earlier, "proof": { "kind": "manual", "note": "Pruned." } }));
    claimed(&mut world, "Graft row seven", &moved_on, 10 * 3_600_000);
    let talked = claimed(&mut world, "Prune row eight", &discussion, 3_600_000);
    world.client.done("item.close", json!({ "item": talked, "proof": { "kind": "manual", "note": "Pruned." } }));
    claimed(&mut world, "Graft row nine", &rested_holder, 100 * 3_600_000);
    member_turn(&mut world, &discussion).await;
    for at_rest in [&rested, &rested_holder, &recent, &hub_last] {
        ended_turn(&mut world, at_rest).await;
    }
    world.as_thread(&finished).done("thread.register", json!({ "title": "Finished", "short_desc": "Done: the orchard rows", "focus_paths": [PLAN], "reason": "finish" }));
    world.client.done("thread.archive", json!({ "thread": archived }));
    world.quiet().await;
    let now = world.clock.now();
    for long in [&rested, &rested_holder] {
        last_turn_at(&world, long, now - DAY - MINUTE).await;
    }
    last_turn_at(&world, &recent, now - DAY + 10 * MINUTE).await;
    world.change_thread(&hub_last, |row| row.turn_by = Some(Actor::Hub)).await;
    failed_before_it_began(&world, &failed, now - MINUTE).await;
    world
        .change_thread(&ran, move |row| {
            row.last_seq = 4;
            row.last_at = Some(now - 2 * MINUTE);
            row.last_turn = Some(pill_proto::TurnOver { turn: IdGen::new().id(now - 3 * MINUTE), how: pill_proto::HowEnded::Failed, reason: Some("the harness crashed".into()), at: now - MINUTE, tried: Vec::new() });
        })
        .await;
    queued_still(&world, &waiting, "refused-1", now - MINUTE).await;
    world.clock.advance(2 * MINUTE);
    // The planner's own wake last: the page woken by the repricing.
    woken_page(&mut world, &p).await;
    world.end(&p.page).await;
    world.end(&p.deck).await;
    world.run(&running, "Keep the rows going").await;
    world.quiet().await;

    let every = [
        &closed, &dropped, &released, &lapsed, &holder, &moved_on, &chatter, &discussion, &rested, &rested_holder, &recent, &never, &failed, &ran, &waiting, &hub_last, &finished, &running, &archived, &helper, &p.page, &p.deck, &p.pricing, &p.auth,
    ];
    let sources = vec![
        StaleSourceEvent::DecisionChanged { id: "dec_x".into(), title: "Pro tier price".into(), statement: FINAL_PRICE.into(), supersedes: None, decided_by: DecidedBy::Owner, source_thread: None, rev: 1 },
        StaleSourceEvent::FileChanged { path: PLAN.into(), source_thread: Some(thread_id(&p.pricing)), rev: 2 },
    ];
    let now = world.clock.now();
    let mut woken = 0;
    for at in [now, now + 2 * DAY] {
        for thread in every {
            let (id, asked) = (thread_id(thread), sources.clone());
            let (alone, by_view) = world
                .hub
                .record
                .read(move |store| Ok((turn_end_wake_target(store, &id, &asked, at)?, turn_end_target_by_view(store, &id, &asked, at)?)))
                .await
                .unwrap();
            assert_eq!(alone, by_view, "{thread} at {at}");
            woken += usize::from(alone.is_some());
        }
    }
    // The premise: each kind is there, classed as the view classes it.
    let at_now = |thread: &str| {
        let (record, id, asked) = (world.hub.record.clone(), thread_id(thread), sources.clone());
        async move { record.read(move |store| turn_end_wake_target(store, &id, &asked, now)).await.unwrap() }
    };
    for none in [&closed, &dropped, &released, &lapsed, &rested, &failed, &waiting, &finished, &running, &archived] {
        assert_eq!(at_now(none).await, None, "{none}");
    }
    for some in [&holder, &helper, &moved_on, &chatter, &discussion, &rested_holder, &recent, &never, &ran] {
        assert!(at_now(some).await.is_some(), "{some}");
    }
    let by_hub = at_now(&hub_last).await.expect("its last turn the hub's, not the planner's wake");
    assert!(by_hub.turn_by_hub && !by_hub.last_turn_was_stale_wake, "{by_hub:?}");
    let page = at_now(&p.page).await.expect("the page, the planner's wake its last turn");
    assert!(page.turn_by_hub && page.last_turn_was_stale_wake, "{page:?}");
    assert!(woken > 0);
    world.stop().await;
}

/// The open threads of `project` as they were read before
/// itm_01MA8M4JMC4979MS45F7F0WWBG: every thread's project, then each of its
/// own found, its registration and its summary, one read at a time.
fn open_threads_one_at_a_time(store: &pill_record::SqliteStore, project: &ProjectId) -> Result<Vec<ThreadId>, pill_record::StoreError> {
    let mut out = Vec::new();
    for (id, of) in store.thread_projects()? {
        if of.as_deref() != Some(project.as_str()) {
            continue;
        }
        let Some(thread) = store.find::<pill_proto::Thread>(&id)? else { continue };
        if matches!(thread.state, pill_proto::ThreadState::Archived | pill_proto::ThreadState::Parked) {
            continue;
        }
        if store.registration(&thread.id)?.is_some() {
            store.registration_summary(&thread.id)?;
        }
        out.push(thread.id);
    }
    out.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    Ok(out)
}

/// itm_01MA8M4JMC4979MS45F7F0WWBG §4: among 2,400 other threads (1,200 of
/// its own archived or parked, 1,200 of a neighbour's at rest), a
/// project's view reads its six open threads alone: the same threads the
/// old read found one at a time, read in one indexed read that never reads
/// another thread, in a bounded time, and a turn-end wake reads its thread
/// alone among them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_view_among_thousands_of_threads_reads_its_open_threads_alone() {
    let mut world = World::start("reactive-stale-work-scale").await;
    let project = world.project("Busy");
    let other = world.project("Neighbour");
    let mut open: Vec<String> = (0..6).map(|n| world.thread(&project, &format!("Open {n}"), "Pruning the pear rows", &["orchard/pears.md"])).collect();
    let template = world.thread(&other, "Template", "Netting the cherry rows", &[]);
    world.quiet().await;
    let key = template.clone();
    let row = world.hub.record.read(move |store| store.find::<pill_proto::Thread>(&key)).await.unwrap().expect("the template's row");
    let raw = rusqlite::Connection::open(world.hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    raw.execute_batch("BEGIN IMMEDIATE").unwrap();
    let mut ids = IdGen::new();
    let (busy, neighbour): (ProjectId, ProjectId) = (project.parse().unwrap(), other.parse().unwrap());
    for n in 0..2_400i64 {
        let mut copy = row.clone();
        copy.id = ids.id(T0 + n);
        copy.title = format!("Thread {n}");
        let of = if n % 2 == 0 {
            copy.state = if n % 4 == 0 { pill_proto::ThreadState::Archived } else { pill_proto::ThreadState::Parked };
            &busy
        } else {
            copy.state = pill_proto::ThreadState::Warm;
            &neighbour
        };
        copy.project = Some(of.clone());
        raw.execute(
            "INSERT INTO r_thread (id, rev, created_rev, body, project, state) VALUES (?1, ?2, ?2, ?3, ?4, ?5)",
            rusqlite::params![copy.id.as_str(), row.rev.0 as i64, serde_json::to_string(&copy).unwrap(), of.as_str(), copy.state.as_str()],
        )
        .unwrap();
    }
    raw.execute_batch("COMMIT").unwrap();
    drop(raw);

    open.sort();
    let wanted: Vec<ThreadId> = open.iter().map(|id| thread_id(id)).collect();
    let now = world.clock.now();
    // Best of three each, timed inside the read: never a wait for a reader.
    let (of, old_of) = (busy.clone(), busy.clone());
    let (read, alone_us) = world
        .hub
        .record
        .read(move |store| {
            let mut best = u128::MAX;
            let mut read = Vec::new();
            for _ in 0..3 {
                let began = Instant::now();
                read = store.open_threads_with_registrations(&of)?;
                best = best.min(began.elapsed().as_micros());
            }
            Ok((read, best))
        })
        .await
        .unwrap();
    let (old, old_us) = world
        .hub
        .record
        .read(move |store| {
            let mut best = u128::MAX;
            let mut read = Vec::new();
            for _ in 0..3 {
                let began = Instant::now();
                read = open_threads_one_at_a_time(store, &old_of)?;
                best = best.min(began.elapsed().as_micros());
            }
            Ok((read, best))
        })
        .await
        .unwrap();
    let read_ids: Vec<ThreadId> = read.iter().map(|open| open.thread.id.clone()).collect();
    assert_eq!(read_ids, wanted, "its open threads alone, in the order of their ids");
    assert_eq!(old, wanted, "the premise: the old read finds the same threads");
    eprintln!("open threads of one project among 2,400 others: one read {alone_us}us, one at a time {old_us}us");
    assert!(alone_us < old_us, "one indexed read ({alone_us}us) is no faster than {} reads one at a time ({old_us}us)", 2_400 + 1_206);

    let of = busy.clone();
    let (view, view_ms) = world
        .hub
        .record
        .read(move |store| {
            let began = Instant::now();
            let view = project_view(store, &of, now)?;
            Ok((view, began.elapsed().as_millis()))
        })
        .await
        .unwrap();
    let mut candidates: Vec<ThreadId> = view.candidates.iter().map(|candidate| candidate.thread_id.clone()).collect();
    candidates.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    assert_eq!(candidates, wanted);
    assert!(view_ms < 2_000, "the view of six open threads took {view_ms}ms");
    let (id, asked) = (wanted[0].clone(), vec![StaleSourceEvent::FileChanged { path: "orchard/pears.md".into(), source_thread: None, rev: 1 }]);
    let (alone, by_view) = world.hub.record.read(move |store| Ok((turn_end_wake_target(store, &id, &asked, now)?, turn_end_target_by_view(store, &id, &asked, now)?))).await.unwrap();
    assert!(alone.is_some(), "an open thread at rest may be woken");
    assert_eq!(alone, by_view);
    world.stop().await;
}

/// Holds this hub's stale-work task (`Hub::stale_pause`) at its next
/// batch, once every batch handed to it before is planned: the batches
/// handed to it so far.
async fn hold(world: &World) -> u64 {
    let pause = &world.hub.stale_pause;
    tokio::time::timeout(WITHIN, pause.until(|enqueued, applied, _| enqueued == applied)).await.expect("every batch planned before holding");
    pause.hold();
    pause.enqueued()
}

/// Once the stale-work task is held with what it read (Review 2 m3): the
/// first batch handed to it after `before` (`what`), and, `alone`, the only
/// one: never another change paused in its place.
async fn held_once_read(world: &World, what: &str, before: u64, alone: bool) {
    let pause = &world.hub.stale_pause;
    tokio::time::timeout(WITHIN, pause.paused()).await.unwrap_or_else(|_| panic!("{what} was never read and held"));
    assert_eq!(pause.applied(), before, "{what}: the batch held is the first after holding");
    if alone {
        assert_eq!(pause.enqueued(), before + 1, "{what}: no other batch was handed off");
    } else {
        assert!(pause.enqueued() > before, "{what}");
    }
}

/// Once `n` batches were handed off after `before`.
async fn handed(world: &World, before: u64, n: u64) {
    tokio::time::timeout(WITHIN, world.hub.stale_pause.until(move |enqueued, _, _| enqueued >= before + n)).await.unwrap_or_else(|_| panic!("{n} batches were never handed off"));
}

/// itm_01MA8M4JMC4979MS45F7F0WWBG §3.3 (Review 1 m1): changes are read off
/// the runner's loop, by its one stale-work task: while the task is held
/// with a burst of changes, a message sent meanwhile starts its thread's
/// turn. Let go, every change is acted on as one alone would be: the
/// running deck steered, the page at rest woken once, the auth work told
/// nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_burst_of_changes_is_read_off_the_loop_while_turns_still_start() {
    let mut world = World::start("reactive-stale-work-burst").await;
    let p = pricing(&mut world, "Burst");
    world.run(&p.deck, "Build the sales deck").await;
    world.quiet().await;
    let seen = world.turns_of(&p.auth).len();
    let before = hold(&world).await;
    for n in 0..6 {
        let text = format!("Quote the Pro tier price at $39 per month on every sales slide and the landing page table, revision {n}");
        world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": p.project }, "text": text, "origin": world.said(&text) }));
    }
    held_once_read(&world, "the burst", before, false).await;
    world.client.done("thread.send", json!({ "thread": p.auth, "text": "Refresh the OAuth sessions" }));
    let auth = world.take_turn(&p.auth, seen).await;
    assert_eq!(auth.message.text, "Refresh the OAuth sessions");
    assert!(world.hub.stale_pause.is_paused(), "the auth turn started while the burst was still being read");
    assert!(world.steers_of(&p.deck).iter().all(|steer| !has_notice(&steer.message.text)) && world.turns_of(&p.page).is_empty(), "nothing acted on while held");
    world.hub.stale_pause.release();
    let deck = thread_id(&p.deck);
    world
        .until("the deck's stale-work steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == deck && has_notice(&steer.message.text) => Some(()),
            _ => None,
        })
        .await;
    let woken = world.take_turn(&p.page, 0).await;
    assert!(has_notice(&woken.message.text), "{}", woken.message.text);
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), 1, "the page is woken once for the whole burst");
    assert_eq!(world.stale_bytes(&p.auth), 0, "auth was told nothing");
    world.stop().await;
}

/// The page runs, steered for D2; within its steer cooldown D3 replaces D2
/// and is read, then held before it is planned (the running page as read).
async fn steered_then_held(world: &mut World, name: &str) -> Superseded {
    let (project, pricing, page, d2) = steered_by_d2(world, name).await;
    let before = hold(world).await;
    let d3 = record_d3(world, &project, &pricing, &d2);
    held_once_read(world, "D3", before, true).await;
    Superseded { project, pricing, page, d3 }
}

/// itm_01MA8M4JMC4979MS45F7F0WWBG Review 1 P1-1: a turn that completes
/// while a newer change is still being read waits for it. The page has D3
/// waiting for its turn's end (held back by its steer cooldown); D4
/// replaces D3 and is read, held, and the page's turn completes: the page
/// is not woken for D3 while D4 is out, and once D4 is planned it is woken
/// exactly once, told D4 alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_end_wake_waits_for_a_newer_change_still_being_read() {
    let mut world = World::start("reactive-turn-end-waits").await;
    let s = steered_then_superseded(&mut world, "Turn-end waits").await;
    let before = hold(&world).await;
    world.client.done("decision.record", json!({ "project": s.project, "title": "Pro tier price", "statement": LAST_PRICE, "supersedes": s.d3, "thread": s.pricing }));
    held_once_read(&world, "D4", before, true).await;
    end_as(&mut world, &s.page, Some("The table shows $49."), ended(TurnOutcome::Completed)).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 1, "woken for D3 while D4 was still being read");
    assert!(world.hub.stale_pause.is_paused());
    world.hub.stale_pause.release();

    let woken = world.take_turn(&s.page, 1).await;
    let text = &woken.message.text;
    assert!(has_notice(text) && text.contains("$59") && text.ends_with(WAKE_NOTICE_TAIL), "{text}");
    assert!(!text.contains("$49 per month, up from"), "never the decision D4 replaced: {text}");
    assert_eq!(text.matches(STALE).count(), 1, "D4 alone: {text}");
    end_as(&mut world, &s.page, Some("The table shows $59."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 2, "woken exactly once");
    assert_eq!(world.stale_bytes(&s.pricing), 0, "the thread it came from is told nothing");
    world.stop().await;
}

/// Review 1 P2-2, a turn that completes while the change held back by its
/// steer cooldown is still read: the change, planned once the turn's end
/// was taken up, wakes the thread once as that end would have, told it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_change_whose_turn_completes_while_it_is_read_wakes_the_thread_once() {
    let mut world = World::start("reactive-race-completed").await;
    let s = steered_then_held(&mut world, "Race completed").await;
    end_as(&mut world, &s.page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 1, "nothing woken while D3 is held");
    world.hub.stale_pause.release();
    let woken = world.take_turn(&s.page, 1).await;
    let text = &woken.message.text;
    assert!(has_notice(text) && text.contains("$49") && text.ends_with(WAKE_NOTICE_TAIL), "{text}");
    end_as(&mut world, &s.page, Some("The table shows $49."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 2, "woken once");
    world.stop().await;
}

/// Review 1 P2-2, a turn that fails while the change is read: it wakes
/// nothing, and the change is told on the thread's next turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_change_whose_turn_fails_while_it_is_read_wakes_nothing() {
    let mut world = World::start("reactive-race-failed").await;
    let s = steered_then_held(&mut world, "Race failed").await;
    end_as(&mut world, &s.page, Some("Half the table."), failed_at("invalid_request_error: the request was malformed")).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.hub.stale_pause.release();
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 1, "no wake for a turn that failed");
    let next = world.run(&s.page, "Go on").await;
    assert!(context_of(&next).contains("$49"), "told on its next turn: {:?}", next.message.context);
    world.end(&s.page).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 2);
    world.stop().await;
}

/// Review 1 P2-2, a turn still running when the change is planned: kept
/// for its end, which wakes it once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_change_planned_while_its_turn_still_runs_wakes_it_as_that_turn_completes() {
    let mut world = World::start("reactive-race-running").await;
    let s = steered_then_held(&mut world, "Race running").await;
    world.hub.stale_pause.release();
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 1, "still running: not woken");
    end_as(&mut world, &s.page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;
    let woken = world.take_turn(&s.page, 1).await;
    assert!(has_notice(&woken.message.text) && woken.message.text.contains("$49"), "{}", woken.message.text);
    world.end(&s.page).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 2, "woken once");
    world.stop().await;
}

/// Review 1 P2-1/P2-2, the `forget` invariant: a thread archived (and
/// brought back) while a change read before is still out is never told it
/// from that change: no wake, and nothing kept for its next turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_archived_while_a_change_is_read_is_never_told_it() {
    let mut world = World::start("reactive-race-archived").await;
    let s = steered_then_held(&mut world, "Race archived").await;
    // Its turn completes (no wake waits for it yet), then it is archived
    // and brought back, all while D3 is held: planned as the running page
    // it was read as, D3 would be kept to wake it, and its completed turn
    // would wake it at once.
    end_as(&mut world, &s.page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.client.done("thread.archive", json!({ "thread": s.page }));
    world.quiet().await;
    world.client.done("thread.unarchive", json!({ "thread": s.page }));
    world.quiet().await;
    world.hub.stale_pause.release();
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 1, "never woken");
    let next = world.run(&s.page, "Back to the table").await;
    assert!(!has_notice(context_of(&next)) && !has_notice(&next.message.text), "an advisory came back after the thread was archived: {:?}", next.message.context);
    world.end(&s.page).await;
    world.stop().await;
}

/// Review 1 P2-1: a thread at rest when a change is read and running by the
/// time it is planned is steered (or was told already as its turn
/// started), never woken behind its own turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_that_starts_running_while_a_change_is_read_is_steered_never_woken_behind_its_turn() {
    let mut world = World::start("reactive-race-started").await;
    let p = pricing(&mut world, "Race started");
    world.quiet().await;
    let before = hold(&world).await;
    reprice(&mut world, &p);
    held_once_read(&world, "the repricing", before, true).await;
    let turn = world.run(&p.page, "Update the pricing table").await;
    world.hub.stale_pause.release();
    world.quiet().await;
    let steered = world.steers_of(&p.page).iter().any(|steer| has_notice(&steer.message.text));
    let told_at_start = context_of(&turn).contains(REPRICED) || has_notice(context_of(&turn));
    assert!(steered || told_at_start, "the running page was told neither by a steer nor as its turn started: {:?}", turn.message.context);
    world.end(&p.page).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), 1, "woken behind its own turn");
    world.stop().await;
}

/// The owner reprices from the pricing thread (D2), answering its id.
fn record_d2(world: &mut World, p: &Pricing) -> String {
    world.client.done("decision.record", json!({ "project": p.project, "title": "Pro tier price", "statement": REPRICED, "supersedes": p.decision, "thread": p.pricing }))["output"]["id"].as_str().expect("D2's id").to_owned()
}

/// Review 2 P1-1 (a): a change read while the thread runs, a newer one
/// behind it still out, and the thread's turn completing: the older one,
/// planned first, never wakes it ahead of the newer; the thread is woken
/// once, told the newer alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_a_change_makes_waits_for_a_newer_change_still_being_read() {
    let mut world = World::start("reactive-race-a").await;
    let (project, pricing, page, d2) = steered_by_d2(&mut world, "Race a").await;
    world.quiet().await;
    let before = hold(&world).await;
    let d3 = record_d3(&mut world, &project, &pricing, &d2);
    held_once_read(&world, "D3", before, true).await;
    world.client.done("decision.record", json!({ "project": project, "title": "Pro tier price", "statement": LAST_PRICE, "supersedes": d3, "thread": pricing }));
    handed(&world, before, 2).await;
    end_as(&mut world, &page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&page).len(), 1, "woken while D3 was held");
    world.hub.stale_pause.release();

    let woken = world.take_turn(&page, 1).await;
    let text = &woken.message.text;
    assert!(has_notice(text) && text.contains("$59"), "told D4: {text}");
    assert!(!text.contains("up from $39"), "never D3, which D4 replaced: {text}");
    world.end(&page).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&page).len(), 2, "woken exactly once");
    assert!(!world.hub.stale_pause.is_paused());
    world.stop().await;
}

/// Review 2 P1-1 (b): an idle thread a change wakes while a newer change
/// that replaces it is still being read is not woken yet: once the newer
/// one is planned, it is woken once, told the newer alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_wake_waits_for_a_newer_change_that_replaces_it() {
    let mut world = World::start("reactive-race-b-supersede").await;
    let p = pricing(&mut world, "Race b");
    world.quiet().await;
    let before = hold(&world).await;
    let d2 = record_d2(&mut world, &p);
    held_once_read(&world, "D2", before, true).await;
    record_d3(&mut world, &p.project, &p.pricing, &d2);
    handed(&world, before, 2).await;
    world.hub.stale_pause.release_one();
    tokio::time::timeout(WITHIN, world.hub.stale_pause.until(move |_, applied, paused| applied > before && paused)).await.expect("D2 planned, D3 held");
    world.quiet().await;
    assert!(world.turns_of(&p.page).is_empty(), "woken for D2 while D3 was held");
    world.hub.stale_pause.release();

    let woken = world.take_turn(&p.page, 0).await;
    let text = &woken.message.text;
    assert!(has_notice(text) && text.contains("$49"), "told D3: {text}");
    assert!(!text.contains("up from $29"), "never D2, which D3 replaced: {text}");
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), 1, "woken exactly once");
    world.stop().await;
}

/// Review 2 P1-1 (b), a newer change unrelated: an idle thread that never
/// had a turn, woken by a change while another is read, is woken once the
/// other is planned, told the change: a held idle wake needs no completed
/// turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_wake_held_behind_an_unrelated_change_wakes_a_thread_that_never_ran() {
    let mut world = World::start("reactive-race-b-unrelated").await;
    let p = pricing(&mut world, "Race b2");
    let elsewhere = world.project("Elsewhere");
    world.quiet().await;
    assert!(world.row(&p.page)["last_turn"].is_null(), "the premise: the page never had a turn");
    let before = hold(&world).await;
    record_d2(&mut world, &p);
    held_once_read(&world, "D2", before, true).await;
    world.client.done("decision.record", json!({ "project": elsewhere, "title": "Office hours", "statement": "The office opens at nine on weekdays" }));
    handed(&world, before, 2).await;
    world.hub.stale_pause.release_one();
    tokio::time::timeout(WITHIN, world.hub.stale_pause.until(move |_, applied, paused| applied > before && paused)).await.expect("D2 planned, the other held");
    world.quiet().await;
    assert!(world.turns_of(&p.page).is_empty(), "woken while the other change was held");
    world.hub.stale_pause.release();

    let woken = world.take_turn(&p.page, 0).await;
    assert!(has_notice(&woken.message.text) && woken.message.text.contains("$39") && woken.message.text.ends_with(WAKE_NOTICE_TAIL), "{}", woken.message.text);
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), 1, "woken exactly once");
    world.stop().await;
}

/// The page's wake for D2 waits in the queue for room, both places taken by
/// the auth and pricing threads: D2's id.
async fn wake_waiting_for_room(world: &mut World, p: &Pricing) -> String {
    world.run(&p.auth, "Refresh the OAuth sessions").await;
    world.run(&p.pricing, "Decide the plans").await;
    world.quiet().await;
    let d2 = record_d2(world, p);
    world.quiet().await;
    let row = world.row(&p.page);
    assert!(row["state"] == "queued" || row["queued"].as_array().is_some_and(|queued| !queued.is_empty()), "the premise: its wake waits for room: {row}");
    assert!(world.turns_of(&p.page).is_empty(), "the premise: its wake has not run");
    d2
}

/// Room again: the page's waiting wake runs and ends, the hub's own, and
/// the clock is past the idle-wake cooldown.
async fn waiting_wake_runs(world: &mut World, p: &Pricing) {
    world.end(&p.auth).await;
    world.end(&p.pricing).await;
    let woken = world.take_turn(&p.page, 0).await;
    assert!(has_notice(&woken.message.text) && woken.message.text.contains("$39"), "{}", woken.message.text);
    world.end(&p.page).await;
    world.clock.advance(3 * MINUTE);
}

/// Review 2 m2 (1): a thread waiting in the queue for its stale wake when
/// a change is read, whose wake turn then runs and ends before the change
/// is planned, is never woken again for it: its last turn is the hub's,
/// as it is now, and the planner woke it (HM-16). The change, a rule that
/// wakes the page at rest otherwise, reverses nothing the page was told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_that_ran_while_a_change_was_read_is_not_woken_again() {
    let mut world = World::start_with("reactive-race-queued-wake", 2, false).await;
    let p = pricing(&mut world, "Queued wake");
    wake_waiting_for_room(&mut world, &p).await;
    let before = hold(&world).await;
    world.client.created("rule.add", json!({ "scope": { "kind": "project", "project": p.project }, "text": LANDING, "origin": world.said(LANDING) }));
    held_once_read(&world, "the rule", before, true).await;
    waiting_wake_runs(&mut world, &p).await;
    world.hub.stale_pause.release();
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), 1, "woken again right after its own stale wake");
    // The deck and the pricing thread were woken too, and hold both places:
    // their turns end, so the page's next has room.
    let mut taken = [(&p.deck, 0), (&p.pricing, 1)];
    while let Some((thread, seen)) = taken.iter_mut().find(|(thread, seen)| world.turns_of(thread).len() > *seen) {
        world.take_turn(thread, *seen).await;
        world.end(thread).await;
        *seen += 1;
        world.quiet().await;
    }
    assert_eq!(world.turns_of(&p.page).len(), 1, "nor once there is room");
    let next = member_turn(&mut world, &p.page).await;
    assert!(context_of(&next).contains(LANDING), "the premise: the rule bears on it, told on its next turn: {:?}", next.message.context);
    world.stop().await;
}

/// HiveBench `S04`, the same race with a decision that reverses the one its
/// wake told it: D3 replaces D2 while the wake for D2 waits, and is planned
/// once that wake has run. Left at rest the page would stay on D2, so it is
/// woken once more, told D3 alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wake_reversed_while_it_waited_for_room_is_followed_by_the_newer_decision() {
    let mut world = World::start_with("reactive-race-reversed-wake", 2, false).await;
    let p = pricing(&mut world, "Reversed wake");
    let d2 = wake_waiting_for_room(&mut world, &p).await;
    let before = hold(&world).await;
    record_d3(&mut world, &p.project, &p.pricing, &d2);
    held_once_read(&world, "D3", before, true).await;
    waiting_wake_runs(&mut world, &p).await;
    world.hub.stale_pause.release();
    let again = world.take_turn(&p.page, 1).await;
    let text = &again.message.text;
    assert!(has_notice(text) && text.contains("$49") && text.ends_with(WAKE_NOTICE_TAIL), "{text}");
    assert_eq!(text.matches(STALE).count(), 1, "D3 alone: {text}");
    world.end(&p.page).await;
    world.client.at_rest(&p.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&p.page).len(), 2, "once for the reversal, no more");
    world.stop().await;
}

const DUPLICATE: &str = "[System message — Duplicate work detected]";
/// The same work, asked of two threads.
const CART_FIX: &str = "Fix the checkout coupon rounding bug in the cart totals";

/// Review 2 m2 (2): a duplicate of work a thread took on, archived and
/// brought back while the claim is read, is never told to stand down for
/// it: no steer, and nothing kept for its next turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_duplicate_archived_while_a_claim_is_read_is_never_told_to_stand_down() {
    let mut world = World::start("reactive-race-duplicate").await;
    let project = world.project("Shop");
    let twin = world.client.created("thread.create", json!({ "title": "Twin", "project": project, "harness": "a-harness" }));
    let lead = world.client.created("thread.create", json!({ "title": "Lead", "project": project, "harness": "a-harness" }));
    world.run(&twin, CART_FIX).await;
    world.run(&lead, CART_FIX).await;
    world.quiet().await;
    let item = world.client.done("item.file", json!({ "project": project, "title": "Fix the checkout coupon rounding bug", "auto_dispatch": false }))["output"]["item"].as_str().expect("the item").to_owned();
    world.quiet().await;
    let before = hold(&world).await;
    world.as_thread(&lead).done("item.claim", json!({ "item": item, "lease": 3_600_000 }));
    held_once_read(&world, "the claim", before, true).await;
    end_as(&mut world, &twin, Some("Looking at the totals."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&twin, 0, WITHIN);
    world.client.done("thread.archive", json!({ "thread": twin }));
    world.quiet().await;
    world.client.done("thread.unarchive", json!({ "thread": twin }));
    world.quiet().await;
    world.hub.stale_pause.release();
    world.quiet().await;
    assert!(world.steers_of(&twin).iter().all(|steer| !steer.message.text.contains(DUPLICATE)), "steered to stand down after it was archived");
    let next = world.run(&twin, "Where were we?").await;
    assert!(!context_of(&next).contains(DUPLICATE) && !next.message.text.contains(DUPLICATE), "told to stand down after it was archived: {:?}", next.message.context);
    world.end(&twin).await;
    world.end(&lead).await;
    world.stop().await;
}

// ======================================= HM-15b Review 2 residuals (R1, R2, M2, M4)

/// The one folder, for this test process, whose files keep end marks from
/// the runner (`PILL_HUB_TEST_DROP_END_MARKS`, builds with debug
/// assertions): one named by a thread's id drops that thread's alone, so
/// tests running beside each other never drop each other's.
fn dropped_ends() -> &'static std::path::Path {
    static FOLDER: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    FOLDER.get_or_init(|| {
        let folder = std::env::temp_dir().join(format!("pill-hub-dropped-ends-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::env::set_var("PILL_HUB_TEST_DROP_END_MARKS", &folder);
        folder
    })
}

/// Ends the running turn of `thread` as `mark` says, after `words`, its
/// end mark never reaching the runner; its node's line drops and it is
/// welcomed again (no hub restart), so a reconcile reads that end first
/// (Track C). [`ends_seen_again`] lets its later marks through.
async fn end_read_by_reconcile(world: &mut World, thread: &str, words: Option<&str>, mark: TurnMark) {
    std::fs::write(dropped_ends().join(thread), b"").unwrap();
    end_as(world, thread, words, mark).await;
    world.reconnect().await;
}

/// `thread`'s end marks reach the runner again. Only once what the
/// reconcile settled is seen: the dropped mark was ahead of it.
fn ends_seen_again(thread: &str) {
    let _ = std::fs::remove_file(dropped_ends().join(thread));
}

/// A Discussion told its pulse on its first turn, at rest, with a weighty
/// change landed since: the thread and the delta's words.
async fn delta_waiting(world: &mut World) -> (String, String) {
    let (project, _) = world.client.project_with("Spring launch", json!({ "harness": "a-harness" }));
    world.client.done("board.create_channel", json!({ "project": project, "path": "waves/active" }));
    world.client.done("board.task_create", json!({ "project": project, "channel": "waves/active", "text": "Gateway handoff ready for review" }));
    let plan = world.client.created("thread.create", json!({ "title": "Launch plan", "project": project }));
    let first = world.run(&plan, "Plan the launch").await;
    assert!(context_of(&first).contains(PULSE_HEAD), "{:?}", first.message.context);
    world.end(&plan).await;
    let outcome = world.client.created("outcome.create", json!({ "project": project, "title": "Daily-Driver UX" }));
    (plan, format!("{outcome} Daily-Driver UX"))
}

/// R2: a member's message told the delta, cut under it before its harness
/// wrote anything: its carry-on (the hub's, never the member's message run
/// twice) is told the delta again, and once one ran, it is noted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_message_cut_before_writing_has_its_carry_on_told_the_delta_again() {
    let mut world = World::start_config("reactive-member-cut-unwritten", 32, false, quick_cut).await;
    let (plan, told) = delta_waiting(&mut world).await;
    let go_on = world.run(&plan, "Go on").await;
    assert!(context_of(&go_on).contains(&told), "the member's turn is told the delta: {:?}", go_on.message.context);
    end_as(&mut world, &plan, None, cut_under()).await;

    let carry = world.take_turn(&plan, 2).await;
    assert!(carry.message.id.starts_with("again-") && carry.message.text.contains("Continue where you left off"), "carried on, never the member's message again: {:?}", carry.message);
    assert!(context_of(&carry).contains(&told), "told the delta again: {:?}", carry.message.context);
    end_as(&mut world, &plan, Some("Planned."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&plan, 0, WITHIN);

    world.clock.advance(1_000);
    let after = world.run(&plan, "Thanks").await;
    assert!(!context_of(&after).contains(&told), "once one ran, it is noted: {:?}", after.message.context);
    world.stop().await;
}

/// R2: a member's message cut after its harness wrote had what it was
/// handed: its carry-on is not told the delta again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_message_cut_after_writing_has_its_carry_on_told_nothing_again() {
    let mut world = World::start_config("reactive-member-cut-written", 32, false, quick_cut).await;
    let (plan, told) = delta_waiting(&mut world).await;
    let go_on = world.run(&plan, "Go on").await;
    assert!(context_of(&go_on).contains(&told), "{:?}", go_on.message.context);
    end_as(&mut world, &plan, Some("Read the outcome; carrying on."), cut_under()).await;

    let carry = world.take_turn(&plan, 2).await;
    assert!(carry.message.id.starts_with("again-"), "{}", carry.message.id);
    assert!(!context_of(&carry).contains(&told), "told once: {:?}", carry.message.context);
    end_as(&mut world, &plan, Some("Planned."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&plan, 0, WITHIN);
    world.stop().await;
}

/// R2 (HM-9b): a queued message's turn handed a waiting stale-work
/// advisory, cut before its harness wrote: the carry-on is told it again,
/// and as it was told, the thread is never woken for it besides.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_message_cut_before_writing_has_its_carry_on_told_its_stale_work_again() {
    let mut world = World::start_config("reactive-member-cut-advisory", 32, false, quick_cut).await;
    let s = steered_then_superseded(&mut world, "Member cut advisory").await;
    world.client.done("thread.send", json!({ "thread": s.page, "text": "And the footer" }));
    end_as(&mut world, &s.page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;
    let footer = world.take_turn(&s.page, 1).await;
    assert_eq!(footer.message.text, "And the footer");
    assert!(context_of(&footer).contains("$49"), "handed the held change: {:?}", footer.message.context);
    end_as(&mut world, &s.page, None, cut_under()).await;

    let carry = world.take_turn(&s.page, 2).await;
    assert!(carry.message.id.starts_with("again-") && carry.message.text.contains("Continue where you left off"), "{:?}", carry.message);
    assert!(context_of(&carry).contains("$49"), "told it again: {:?}", carry.message.context);
    end_as(&mut world, &s.page, Some("The footer shows $49."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 3, "no turn-end wake: what waited was told");
    world.stop().await;
}

/// R1: a hub carry-on cut before its harness wrote, its cut read first by
/// a reconcile as its node is welcomed again (no hub restart): the carry-on
/// after it is told the delta again, as when the cut's end is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_cut_before_writing_read_by_a_reconcile_is_told_its_pulse_delta_again() {
    // Set before the hub's threads run (Review 1 Minor 4).
    let _ = dropped_ends();
    let mut world = World::start_config("reactive-reconcile-cut-unwritten", 32, false, quick_cut).await;
    let (plan, told, carry) = cut_carry_on(&mut world).await;
    end_read_by_reconcile(&mut world, &plan, None, cut_under()).await;
    let again = world.take_turn(&plan, 3).await;
    ends_seen_again(&plan);
    assert!(again.message.id.starts_with("again-") && again.message.id != carry.message.id, "{}", again.message.id);
    assert!(context_of(&again).contains(&told), "told the delta again: {:?}", again.message.context);
    end_as(&mut world, &plan, Some("Planned."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&plan, 0, WITHIN);
    world.stop().await;
}

/// R1: the same carry-on cut after its harness wrote, read by a reconcile:
/// it had what it was handed, and the carry-on after it is not told it
/// again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_cut_after_writing_read_by_a_reconcile_is_not_told_its_pulse_delta_again() {
    // Set before the hub's threads run (Review 1 Minor 4).
    let _ = dropped_ends();
    let mut world = World::start_config("reactive-reconcile-cut-written", 32, false, quick_cut).await;
    let (plan, told, carry) = cut_carry_on(&mut world).await;
    end_read_by_reconcile(&mut world, &plan, Some("Read the outcome; carrying on."), cut_under()).await;
    let again = world.take_turn(&plan, 3).await;
    ends_seen_again(&plan);
    assert!(again.message.id.starts_with("again-") && again.message.id != carry.message.id, "{}", again.message.id);
    assert!(!context_of(&again).contains(&told), "told once: {:?}", again.message.context);
    end_as(&mut world, &plan, Some("Planned."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&plan, 0, WITHIN);
    world.stop().await;
}

/// R1 × R2: a member's message cut before its harness wrote, its cut read
/// first by a reconcile: its carry-on is told the delta again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_message_cut_before_writing_read_by_a_reconcile_has_its_carry_on_told_the_delta_again() {
    // Set before the hub's threads run (Review 1 Minor 4).
    let _ = dropped_ends();
    let mut world = World::start_config("reactive-reconcile-member-cut", 32, false, quick_cut).await;
    let (plan, told) = delta_waiting(&mut world).await;
    let go_on = world.run(&plan, "Go on").await;
    assert!(context_of(&go_on).contains(&told), "{:?}", go_on.message.context);
    end_read_by_reconcile(&mut world, &plan, None, cut_under()).await;
    let carry = world.take_turn(&plan, 2).await;
    ends_seen_again(&plan);
    assert!(carry.message.id.starts_with("again-") && carry.message.text.contains("Continue where you left off"), "carried on, never the member's message again: {:?}", carry.message);
    assert!(context_of(&carry).contains(&told), "told the delta again: {:?}", carry.message.context);
    end_as(&mut world, &plan, Some("Planned."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&plan, 0, WITHIN);
    world.stop().await;
}

/// M4 (reconcile `end_turn_of_upto`): a hub carry-on told the delta, which
/// ran to its end while its end mark never reached the runner, is ended by
/// the reconcile that reads that end: no carry-on is kept for it. A turn
/// its node then begins by itself (no message of the hub's handed), cut
/// before writing, never takes back what that carry-on was handed: its own
/// carry-on is not told the delta again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_ended_by_a_reconcile_never_takes_back_what_it_was_handed_for_a_later_turn() {
    // Set before the hub's threads run (Review 1 Minor 4).
    let _ = dropped_ends();
    let mut world = World::start_config("reactive-reconcile-ended-carry-on", 32, false, quick_cut).await;
    let (plan, told, _) = cut_carry_on(&mut world).await;
    end_read_by_reconcile(&mut world, &plan, Some("Planned the launch."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&plan, 0, WITHIN);
    ends_seen_again(&plan);
    assert_eq!(world.row(&plan)["last_turn"]["how"], "completed", "ended by the reconcile, as its node said");
    a_later_turn_cut_before_writing_is_not_told_again(&mut world, &plan, &told).await;
    world.stop().await;
}

/// `plan`'s harness wakes itself after its carry-on's turn ended: a turn its
/// node begins, the hub handing nothing for it, cut before it wrote. Its own
/// carry-on is not told `told`, which the ended one was handed.
async fn a_later_turn_cut_before_writing_is_not_told_again(world: &mut World, plan: &str, told: &str) {
    let id = thread_id(plan);
    let seq = world.next_seq(&id);
    world.node.send(&NodeFrame::Entry(mark_piece(&id, seq, started()))).await;
    world.until("the start, acknowledged", |frame| acked(frame, &id, seq)).await;
    let deadline = Instant::now() + WITHIN;
    while world.state(plan) != "running" {
        assert!(Instant::now() < deadline, "the turn its node began was never let in: {}", world.row(plan));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let seen = world.turns_of(plan).len();
    end_as(world, plan, None, cut_under()).await;

    let again = world.take_turn(plan, seen).await;
    assert!(again.message.id.starts_with("again-"), "{}", again.message.id);
    assert!(!context_of(&again).contains(told), "the ended carry-on's delta was taken back for a later turn: {:?}", again.message.context);
    end_as(world, plan, Some("Done."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(plan, 0, WITHIN);
}

/// itm_01MAC1QZXH1DPWGNF9BSNW7DXA: a hub carry-on told the delta, taken by
/// its node and stopped before it began, is ended by the hub, its node
/// having no end to say: no carry-on is kept for it either, whichever way
/// the hub ends a turn. A later turn of its node's own, cut before writing,
/// never takes back what that carry-on was handed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_the_hub_ends_itself_never_takes_back_what_it_was_handed_for_a_later_turn() {
    let mut world = World::start_config("reactive-hub-ended-carry-on", 32, false, quick_cut).await;
    let (plan, told) = cut_as_a_delta_waits(&mut world).await;
    let carry = world.next_turn(&plan, 2).await;
    assert!(carry.message.id.starts_with("again-"), "a carry-on of the hub's own: {}", carry.message.id);
    assert!(context_of(&carry).contains(&told), "the carry-on is told the delta: {:?}", carry.message.context);
    world.node.applied(&carry.id).await;

    // Stopped, its node saying only that it did as asked.
    world.client.done("thread.interrupt", json!({ "thread": plan }));
    let id = thread_id(&plan);
    let stop = world
        .until("the stop", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread == id => Some(order.id.clone()),
            _ => None,
        })
        .await;
    world.node.applied(&stop).await;
    let deadline = Instant::now() + WITHIN;
    while world.row(&plan)["last_turn"]["reason"] != "it was stopped" {
        assert!(Instant::now() < deadline, "the hub never ended the stopped turn: {}", world.row(&plan));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    a_later_turn_cut_before_writing_is_not_told_again(&mut world, &plan, &told).await;
    world.stop().await;
}

/// The pricing page runs a member's turn (never steered yet), and the
/// owner's repricing (a high match of it) is read while it runs, then held
/// before it is planned; the page's turn ends as `end` says meanwhile, so
/// its planned steer is never sent (`steer_live` false): kept for its next
/// turn with its turn-end wake. Let go once the page is at rest: the
/// project and the page.
async fn steer_missed_as_its_turn_ended(world: &mut World, name: &str, end: TurnMark) -> (String, String) {
    let project = world.project(name);
    let first = world.client.done("decision.record", json!({ "project": project, "title": "Pro tier price", "statement": "The Pro tier is $29 per month" }))["output"]["id"].as_str().expect("the decision's id").to_owned();
    world.page(&project, "pricing", "Pricing", &["site/pricing"]);
    let pricing = world.thread(&project, "Pricing", "Decide the plans and the Pro tier price per month", &[]);
    let page = world.thread(&project, "Pricing page", "Landing page table: Free, Pro tier price $29 per month, Team $99", &["site/pricing/table.tsx"]);
    world.run(&page, "Update the pricing table").await;
    world.quiet().await;
    let before = hold(world).await;
    world.client.done("decision.record", json!({ "project": project, "title": "Pro tier price", "statement": REPRICED, "supersedes": first, "thread": pricing }));
    held_once_read(world, "the repricing", before, true).await;
    end_as(world, &page, Some("Half the table."), end).await;
    world.client.at_rest(&page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&page).len(), 1, "nothing woken while the repricing is held");
    world.hub.stale_pause.release();
    (project, page)
}

/// M2: a high match's steer of a running thread never sent, its turn
/// having completed before the change was planned, keeps its turn-end
/// wake: the thread is woken once, told the change in the woken turn's
/// words, and never again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_high_steer_missed_as_its_turn_completed_wakes_the_thread_once() {
    let mut world = World::start("reactive-missed-steer-completed").await;
    let (_, page) = steer_missed_as_its_turn_ended(&mut world, "Missed steer completed", ended(TurnOutcome::Completed)).await;
    let woken = world.take_turn(&page, 1).await;
    let text = &woken.message.text;
    assert!(has_notice(text) && text.contains("$39") && text.ends_with(WAKE_NOTICE_TAIL), "{text}");
    assert_eq!(text.matches(STALE).count(), 1, "{text}");
    assert!(world.steers_of(&page).iter().all(|steer| !has_notice(&steer.message.text)), "no steer was sent to a turn that ended");
    end_as(&mut world, &page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&page).len(), 2, "woken exactly once");
    world.stop().await;
}

/// M2: the same steer missed as its turn failed wakes nothing; the change
/// is told on the thread's next turn instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_high_steer_missed_as_its_turn_failed_wakes_nothing_and_is_told_next_turn() {
    let mut world = World::start("reactive-missed-steer-failed").await;
    let (_, page) = steer_missed_as_its_turn_ended(&mut world, "Missed steer failed", failed_at("invalid_request_error: the request was malformed")).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&page).len(), 1, "no wake for a turn that failed");
    assert!(world.steers_of(&page).iter().all(|steer| !has_notice(&steer.message.text)), "no steer was sent to a turn that ended");
    let next = world.run(&page, "Go on").await;
    assert!(context_of(&next).contains("$39"), "told on its next turn: {:?}", next.message.context);
    world.end(&page).await;
    world.quiet().await;
    assert_eq!(world.turns_of(&page).len(), 2);
    world.stop().await;
}

// ============================ HM-15b Review 2 residuals, Step 4 (Review 1 P2-1, Minor 1)

/// A held turn that wrote is run again as the hub's own carry-on, told a
/// weighty change landed during the hold (as
/// `a_carry_on_that_fails_before_writing_is_told_its_pulse_delta_again`):
/// the thread, the delta's words and that carry-on, running.
async fn held_carry_on_told_delta(world: &mut World) -> (String, String, StartTurn) {
    let (project, _) = world.client.project_with("Spring launch", json!({ "harness": "a-harness" }));
    world.client.done("board.create_channel", json!({ "project": project, "path": "waves/active" }));
    world.client.done("board.task_create", json!({ "project": project, "channel": "waves/active", "text": "Gateway handoff ready for review" }));
    let plan = world.client.created("thread.create", json!({ "title": "Launch plan", "project": project }));
    let first = world.run(&plan, "Plan the launch").await;
    assert!(context_of(&first).contains(PULSE_HEAD), "{:?}", first.message.context);
    world.end(&plan).await;
    world.run(&plan, "Go on").await;
    end_as(world, &plan, Some("Working on the plan."), limited()).await;
    let outcome = world.client.created("outcome.create", json!({ "project": project, "title": "Daily-Driver UX" }));
    let told = format!("{outcome} Daily-Driver UX");
    let carry = world.take_turn(&plan, 2).await;
    assert!(carry.message.id.starts_with("again-retry-"), "the hub's own carry-on: {}", carry.message.id);
    assert!(context_of(&carry).contains(DELTA_HEAD) && context_of(&carry).contains(&told), "{:?}", carry.message.context);
    (plan, told, carry)
}

/// Review 1 P2-1 (R1, the failed branch): a hub carry-on that fails at a
/// rate limit before its harness wrote, its end read first by a reconcile
/// as its node is welcomed again (no hub restart): the run again that
/// holds it is told the delta again, as when its end is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_that_fails_before_writing_read_by_a_reconcile_is_told_its_pulse_delta_again() {
    let _ = dropped_ends();
    let mut world = World::start_config("reactive-reconcile-failed-unwritten", 32, false, quick_retry).await;
    let (plan, told, carry) = held_carry_on_told_delta(&mut world).await;
    end_read_by_reconcile(&mut world, &plan, None, limited()).await;
    let again = world.take_turn(&plan, 3).await;
    ends_seen_again(&plan);
    assert!(again.message.id.starts_with("again-retry-") && again.message.id != carry.message.id, "{}", again.message.id);
    assert!(context_of(&again).contains(DELTA_HEAD) && context_of(&again).contains(&told), "told the delta again: {:?}", again.message.context);
    end_as(&mut world, &plan, Some("Planned."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&plan, 0, WITHIN);
    world.stop().await;
}

/// Review 1 P2-1 (R1, the failed branch): the same carry-on failing after
/// its harness wrote, read by a reconcile: it had what it was handed, and
/// the run again is not told the delta again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_that_fails_after_writing_read_by_a_reconcile_is_not_told_its_pulse_delta_again() {
    let _ = dropped_ends();
    let mut world = World::start_config("reactive-reconcile-failed-written", 32, false, quick_retry).await;
    let (plan, told, carry) = held_carry_on_told_delta(&mut world).await;
    end_read_by_reconcile(&mut world, &plan, Some("Read the outcome; carrying on."), limited()).await;
    let again = world.take_turn(&plan, 3).await;
    ends_seen_again(&plan);
    assert!(again.message.id.starts_with("again-retry-") && again.message.id != carry.message.id, "{}", again.message.id);
    assert!(!context_of(&again).contains(&told), "told once: {:?}", again.message.context);
    end_as(&mut world, &plan, Some("Planned."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&plan, 0, WITHIN);
    world.stop().await;
}

/// Review 1 Minor 1 (R1 × HM-9b, the failed branch): a hub carry-on handed
/// the held change (a waiting stale-work advisory), failing at a rate limit
/// before its harness wrote, its end read first by a reconcile: the run
/// again is told it again, and as it was told, no turn-end wake follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carry_on_that_fails_before_writing_read_by_a_reconcile_is_told_its_stale_work_again() {
    let _ = dropped_ends();
    let mut world = World::start_config("reactive-reconcile-failed-advisory", 32, false, quick_retry).await;
    let s = steered_then_superseded(&mut world, "Reconcile failed advisory").await;
    end_as(&mut world, &s.page, Some("Half the table."), limited()).await;
    let carry = world.take_turn(&s.page, 1).await;
    assert!(carry.message.id.starts_with("again-retry-"), "{}", carry.message.id);
    assert!(context_of(&carry).contains("$49"), "handed the held change: {:?}", carry.message.context);
    end_read_by_reconcile(&mut world, &s.page, None, limited()).await;

    let again = world.take_turn(&s.page, 2).await;
    ends_seen_again(&s.page);
    assert!(again.message.id.starts_with("again-retry-") && again.message.id != carry.message.id, "{}", again.message.id);
    assert!(context_of(&again).contains("$49"), "told it again: {:?}", again.message.context);
    end_as(&mut world, &s.page, Some("The table shows $49."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 3, "no turn-end wake: what waited was told");
    world.stop().await;
}

/// Review 1 Minor 1 (R1 × R2 × HM-9b, the cut branch): a queued message's
/// turn handed a waiting stale-work advisory, cut before its harness wrote,
/// its cut read first by a reconcile: the carry-on is told it again, and as
/// it was told, the thread is never woken for it besides.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_queued_message_cut_before_writing_read_by_a_reconcile_has_its_carry_on_told_its_stale_work_again() {
    let _ = dropped_ends();
    let mut world = World::start_config("reactive-reconcile-cut-advisory", 32, false, quick_cut).await;
    let s = steered_then_superseded(&mut world, "Reconcile cut advisory").await;
    world.client.done("thread.send", json!({ "thread": s.page, "text": "And the footer" }));
    end_as(&mut world, &s.page, Some("The table shows $39."), ended(TurnOutcome::Completed)).await;
    let footer = world.take_turn(&s.page, 1).await;
    assert_eq!(footer.message.text, "And the footer");
    assert!(context_of(&footer).contains("$49"), "handed the held change: {:?}", footer.message.context);
    end_read_by_reconcile(&mut world, &s.page, None, cut_under()).await;

    let carry = world.take_turn(&s.page, 2).await;
    ends_seen_again(&s.page);
    assert!(carry.message.id.starts_with("again-") && carry.message.text.contains("Continue where you left off"), "carried on, never the message again: {:?}", carry.message);
    assert!(context_of(&carry).contains("$49"), "told it again: {:?}", carry.message.context);
    end_as(&mut world, &s.page, Some("The footer shows $49."), ended(TurnOutcome::Completed)).await;
    world.client.at_rest(&s.page, 0, WITHIN);
    world.quiet().await;
    assert_eq!(world.turns_of(&s.page).len(), 3, "no turn-end wake: what waited was told");
    world.stop().await;
}

// ======================================= overlap-only idle wakes (wave A)

/// Hive cache churn (wave A): a thread's view folds in the items it holds
/// a live claim on itself: their `touches` join its focus paths and their
/// ids its claimed items. Planned with the default policy, a change to a
/// file one of them touches, or a rule naming the item, wakes it at rest
/// (concrete overlap); a rule matching its topic alone is told on its next
/// turn, never cold-waking it. The policy's `wake_idle_topic` restores the
/// topic wake.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_thread_is_woken_by_its_claimed_items_touches_and_ids_never_by_topic_alone() {
    let mut world = World::start("reactive-stale-work-overlap-only").await;
    let project = world.project("Orchard");
    let holder = world.thread(&project, "Apple grafting", "Grafting the apple rows: rootstock and scion notes", &["orchard/notes.md"]);
    let filed = world.client.done("item.file", json!({ "project": project, "title": "Graft the apple rows", "auto_dispatch": false, "touches": ["orchard/apple/rootstock.md"], "claim": { "thread": holder, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("{filed}")).to_owned();
    world.quiet().await;

    let (of, now) = (project.parse::<ProjectId>().unwrap(), world.clock.now());
    let view = world.hub.record.read(move |store| project_view(store, &of, now)).await.unwrap();
    let candidate = view.candidates.iter().find(|c| c.thread_id == thread_id(&holder)).expect("the holder is a candidate").clone();
    assert!(!candidate.is_running && !candidate.is_long_idle, "{candidate:?}");
    assert_eq!(candidate.claimed_items.iter().map(|i| i.to_string()).collect::<Vec<_>>(), std::slice::from_ref(&item));
    assert!(candidate.focus_paths.iter().any(|p| p == "orchard/apple/rootstock.md") && candidate.focus_paths.iter().any(|p| p == "orchard/notes.md"), "{:?}", candidate.focus_paths);

    let of: ProjectId = project.parse().unwrap();
    let ctx = PlanContext { project: &of, project_folders: &view.folders, source_label: "the owner", policy: ReactivePolicy::default(), now };
    let plan = |ctx: &PlanContext<'_>, source: &StaleSourceEvent| StaleWorkPlanner::plan(ctx, source, std::slice::from_ref(&candidate), &StaleDispatchGuard::new());
    // A file its item touches: woken.
    let file = StaleSourceEvent::FileChanged { path: "orchard/apple/rootstock.md".into(), source_thread: None, rev: 1 };
    let woken = plan(&ctx, &file);
    assert!(matches!(woken.for_thread(&candidate.thread_id).map(|a| &a.action), Some(ReactiveAction::WakeIdle { .. })), "{woken:?}");
    // A rule naming the item it holds: woken.
    let named = StaleSourceEvent::RuleChanged { id: "rul_item".into(), text: format!("Hold {item} until the frost passes"), source_thread: None, rev: 1 };
    let woken = plan(&ctx, &named);
    let action = woken.for_thread(&candidate.thread_id).unwrap_or_else(|| panic!("{woken:?}"));
    assert!(matches!(action.action, ReactiveAction::WakeIdle { .. }), "{woken:?}");
    assert!(matches!(&action.matched.reason, pill_hub::stale_work::MatchReason::ClaimedItem { item: named } if named.to_string() == item), "{action:?}");
    // A rule on its topic alone: told on its next turn, no wake.
    let topic = StaleSourceEvent::RuleChanged { id: "rul_topic".into(), text: "Apple grafting: rootstock and scion now pair by bloom date".into(), source_thread: None, rev: 1 };
    let told = plan(&ctx, &topic);
    let action = told.for_thread(&candidate.thread_id).unwrap_or_else(|| panic!("the premise: the topic matches: {told:?}"));
    assert_eq!(action.matched.tier, pill_hub::stale_work::MatchTier::High, "the premise: a high topic match: {action:?}");
    assert!(matches!(action.action, ReactiveAction::QueueNextTurnAdvisory { .. }), "{told:?}");
    assert_eq!(action.downgraded, Some(pill_hub::stale_work::Downgrade::TopicOnlyIdle));
    assert_eq!(told.woken(), 0);
    // The legacy policy wakes it by topic.
    let legacy = PlanContext { policy: ReactivePolicy { wake_idle_topic: true, ..ReactivePolicy::default() }, ..ctx };
    assert_eq!(plan(&legacy, &topic).woken(), 1);

    world.stop().await;
}

/// Step 3 audit (S3-1): the project's live claims are read whenever it has
/// an open thread, not only when one is at rest: a running thread with no
/// sibling at rest still folds in the items it holds (their `touches` among
/// its focus paths, their ids among its claimed items), so a change to
/// them steers it as concrete overlap.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_running_thread_with_no_sibling_at_rest_still_folds_in_its_claimed_items() {
    let mut world = World::start("reactive-stale-work-running-claims").await;
    let project = world.project("Vineyard");
    let holder = world.thread(&project, "Vine pruning", "Pruning the vine rows", &["vineyard/notes.md"]);
    let filed = world.client.done("item.file", json!({ "project": project, "title": "Prune the north rows", "auto_dispatch": false, "touches": ["vineyard/north/rows.md"], "claim": { "thread": holder, "lease": 3_600_000 } }));
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("{filed}")).to_owned();
    world.quiet().await;
    world.run(&holder, "Start on the north rows").await;

    let (of, now) = (project.parse::<ProjectId>().unwrap(), world.clock.now());
    let view = world.hub.record.read(move |store| project_view(store, &of, now)).await.unwrap();
    assert!(view.candidates.iter().all(|c| c.is_running), "the premise: no thread at rest: {:?}", view.candidates);
    let candidate = view.candidates.iter().find(|c| c.thread_id == thread_id(&holder)).expect("the holder is a candidate");
    assert_eq!(candidate.claimed_items.iter().map(|i| i.to_string()).collect::<Vec<_>>(), [item], "{candidate:?}");
    assert!(candidate.focus_paths.iter().any(|p| p == "vineyard/north/rows.md"), "{:?}", candidate.focus_paths);

    world.end(&holder).await;
    world.stop().await;
}

/// The hub's default (wave A): a repricing (an owner's superseding
/// decision, matched by topic alone) steers the running deck while its
/// cache is hot, but never cold-wakes the pricing page at rest: the page
/// is told on its next turn instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn overlap_only_by_default_a_topic_match_never_wakes_a_thread_at_rest() {
    let mut world = World::start_config("reactive-stale-work-overlap-only-e2e", 32, false, |config| config.stale_wake_idle_topic = false).await;
    let p = pricing(&mut world, "Launch");
    world.run(&p.deck, "Build the sales deck").await;
    world.quiet().await;
    reprice(&mut world, &p);

    // The deck, running, is steered.
    let deck = thread_id(&p.deck);
    world
        .until("the deck's stale-work steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == deck && has_notice(&steer.message.text) => Some(()),
            _ => None,
        })
        .await;
    world.quiet().await;
    // The page, at rest, is not woken by the topic alone.
    world.clock.advance(MINUTE);
    world.quiet().await;
    assert!(world.turns_of(&p.page).is_empty(), "a topic match cold-woke the page");
    // Told on its next turn instead.
    let next = member_turn(&mut world, &p.page).await;
    assert!(has_notice(next.message.context.as_deref().unwrap_or_default()), "{:?}", next.message.context);
    world.end(&p.deck).await;
    world.stop().await;
}

/// A project whose policy says `all` (`check_in_policy.stale_work_idle_wakes`)
/// wakes the page at rest for a change on its topic, on a hub that does not
/// by default; read as each change is planned, with no restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_policy_wakes_a_thread_at_rest_for_its_topic() {
    let mut world = World::start_config("reactive-stale-work-policy-all-e2e", 32, false, |config| config.stale_wake_idle_topic = false).await;
    let p = pricing(&mut world, "Launch");
    assert!(!view_of(&world, &p.project).await.wake_idle_topic, "by default only an overlap wakes one");
    world.client.done("project.set_check_in_policy", json!({ "project": p.project, "stale_work_idle_wakes": "all" }));
    assert!(view_of(&world, &p.project).await.wake_idle_topic);
    world.quiet().await;
    reprice(&mut world, &p);
    let page = thread_id(&p.page);
    world
        .until("the page's stale-work wake", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == page && has_notice(&turn.message.text) => Some(()),
            _ => None,
        })
        .await;
    world.stop().await;
}

// ======================================= bursts (itm_01MAFXSKHYD5857DZAHBZ40MCM)

fn many(n: usize, from: i64) -> Vec<ThreadId> {
    let mut made = IdGen::new();
    (0..n as i64).map(|n| made.id(from + n)).collect()
}

/// Advisories, turn-start duplicate blocks and requests past the threads
/// each is kept for let the oldest alone go, one for each put in: when every
/// one of them copied and sorted every thread kept, this took minutes of the
/// runner's loop.
#[test]
fn advisories_past_their_most_threads_let_only_the_oldest_go_and_fast() {
    const OVER: usize = 20_000;
    let t = many(ADVISORY_THREADS_MOST + OVER, T0);
    let leader = thread(1);
    let mut kept = ReactiveStaleWork::new();
    let began = Instant::now();
    for (n, thread) in t.iter().enumerate() {
        kept.queue_advisory(thread, advisory("one", 1, T0 + n as i64, "One change."));
        kept.told_duplicate(thread, "msg", "Told.", &leader, T0 + n as i64);
        kept.remembered.remember(thread, "Prune the pears", T0 + n as i64);
    }
    let took = began.elapsed();
    assert!(took < Duration::from_secs(2), "{} threads took {took:?}", t.len());
    assert_eq!((kept.sizes().0, kept.remembered.len()), (ADVISORY_THREADS_MOST, ADVISORY_THREADS_MOST));
    for (n, thread) in t.iter().enumerate() {
        let newest = n >= OVER;
        assert_eq!((!kept.pending_for(thread).is_empty(), kept.duplicate_told(thread, "msg").is_some(), kept.remembered.get(thread).is_some()), (newest, newest, newest), "{n}");
    }

    // A thread is as old as its newest advisory: told of something newer it
    // outlasts the one after it, and left with an older one alone it goes
    // before it.
    let (first, second, third) = (&t[OVER], &t[OVER + 1], &t[OVER + 2]);
    let now = T0 + t.len() as i64;
    kept.queue_advisory(first, advisory("two", 2, now, "Another."));
    let fresh = many(2, T0 + 1_000_000);
    kept.queue_advisory(&fresh[0], advisory("one", 1, now, "One change."));
    assert!(!kept.pending_for(first).is_empty() && kept.pending_for(second).is_empty());
    kept.told_now(first, StaleSourceKind::Decision, "two");
    assert_eq!(kept.pending_for(first).len(), 1, "the older one waits still");
    kept.queue_advisory(&fresh[1], advisory("one", 1, now, "One change."));
    assert!(kept.pending_for(first).is_empty() && !kept.pending_for(third).is_empty());

    // Taken and put back, dropped and forgotten, a thread is counted once.
    let list = kept.take_pending(third);
    assert_eq!((list.len(), kept.sizes().0), (1, ADVISORY_THREADS_MOST - 1));
    kept.restore_pending(third, list);
    assert_eq!(kept.sizes().0, ADVISORY_THREADS_MOST);
    kept.drop_walled(third, &[(StaleSourceKind::Decision, "one".into())]);
    kept.forget(&fresh[0]);
    assert_eq!(kept.sizes().0, ADVISORY_THREADS_MOST - 2);
    // Pruned, only what is within its day waits, list by list.
    kept.queue_advisory(&fresh[1], advisory("late", 3, now + MINUTE, "Late."));
    kept.prune(now + DELIVERED_KEPT_MS, true);
    assert_eq!((kept.sizes().0, ids(kept.pending_for(&fresh[1]))), (1, vec!["late"]));
}

/// The burst that froze the hub (bugs/triage #53575), as its runner plans
/// it: sixty pages flagged at once, each matching a hundred other threads
/// long at rest among thousands, with the guard and the advisories full.
/// Every thread running, or waiting to run after a long rest, keeps its
/// advisory, neither goes past its most, and planning it all takes no time
/// to speak of.
#[test]
fn a_burst_of_flags_keeps_the_running_threads_advisories_and_takes_no_time() {
    const PAGES: usize = 60;
    const RUNNING: usize = 50;
    const RECENT: usize = 200;
    const RESTING: usize = 6_000;
    let project: ProjectId = IdGen::new().id(T0);
    let t = many(RUNNING + RECENT + RESTING, T0);
    // Ones running work on every page's folder, ones lately run on some,
    // and each long at rest on one page's alone.
    let candidates: Vec<StaleCandidateThread> = t
        .iter()
        .enumerate()
        .map(|(n, thread)| StaleCandidateThread {
            thread_id: thread.clone(),
            project_id: Some(project.clone()),
            title: format!("Row {n}"),
            short_desc: String::new(),
            short_desc_from_prompt: false,
            is_finished: false,
            is_long_idle: n >= RUNNING + RECENT,
            is_failed_never_started: false,
            last_turn_by_hub: false,
            last_turn_was_stale_wake: false,
            focus_paths: if n < RUNNING { vec!["orchard".into()] } else { vec![format!("orchard/{}/rows.md", n % PAGES)] },
            linked_deliverables: Vec::new(),
            claimed_items: Vec::new(),
            recent_terms: Vec::new(),
            is_running: n < RUNNING,
            memory_enabled: true,
            is_archived: false,
            is_hidden_check_in: false,
            viewer_can_see_source: true,
        })
        .collect();
    let running = &t[..RUNNING];
    // The last ranked of all: long at rest, and written to just now.
    let queued: HashSet<ThreadId> = t[t.len() - PAGES..].iter().cloned().collect();

    // Full of what came before.
    let mut kept = ReactiveStaleWork::new();
    let before = many(DELIVERED_MOST, T0 + 1_000_000);
    let old = StaleSourceEvent::FileChanged { path: "old.md".into(), source_thread: None, rev: 1 };
    for (n, thread) in before.iter().enumerate() {
        kept.guard.record_dispatched(&old, &ReactiveAction::QueueNextTurnAdvisory { thread: thread.clone(), notice: String::new() }, T0);
        if n < ADVISORY_THREADS_MOST {
            kept.queue_advisory(thread, advisory("old", 1, T0, "Old."));
        }
    }
    assert_eq!((kept.guard.delivered_len(), kept.sizes().0), (DELIVERED_MOST, ADVISORY_THREADS_MOST), "the premise: both are full");

    let ranking = ProjectRanking::new(&project, &[], &candidates, &Default::default());
    let standing = Standing { queued: &queued, resting: ranking.resting() };
    assert_eq!(standing.resting.len(), RESTING);
    let flags: Vec<StaleSourceEvent> = (0..PAGES)
        .map(|n| StaleSourceEvent::WikiChanged { slug: format!("orchard/{n}"), title: format!("Row {n}"), stale_reason: Some("files it watches changed".into()), watch_triggered: true, watch_paths: vec![format!("orchard/{n}/rows.md")], source_thread: None, rev: 2 + n as u64 })
        .collect();
    let mut prepared: Vec<_> = flags.iter().map(|flag| ranking.rank(flag, &[], None)).collect();
    for ranked in &mut prepared {
        hold_change(ranked, &standing, MAX_PREPARED_MATCHES_PER_CHANGE);
    }
    let mut batch: Vec<BatchChange<'_>> = prepared.iter_mut().map(|ranked| BatchChange { project: &project, standing: &standing, ranked }).collect();
    assert!(hold_batch(&mut batch) > 0, "the premise: more than one batch tells");
    let matched: usize = flags.iter().map(|flag| ranking.rank(flag, &[], None).len()).sum();
    assert!(matched > RESTING + PAGES * RUNNING, "the premise: every thread matches some page ({matched})");

    let now = T0 + MINUTE;
    let ctx = PlanContext { project: &project, project_folders: &[], source_label: "the hub", policy: ReactivePolicy::default(), now };
    let began = Instant::now();
    for (flag, ranked) in flags.iter().zip(prepared) {
        for thread in running {
            assert!(ranked.iter().any(|(found, running)| *running && found.thread_id == *thread), "a running thread is always prepared");
        }
        let plan = StaleWorkPlanner::plan_ranked(&ctx, flag, ranked, &kept.guard, false, &|_| true);
        for planned in plan.actions {
            let (thread, told) = (planned.action.thread().clone(), PendingAdvisory::of(flag, planned.action.notice(), now));
            if planned.action.is_reactive() {
                kept.told_change(&thread, &told);
            } else {
                kept.queue_advisory(&thread, told);
            }
            kept.guard.record_dispatched_in(Some(&project), flag, &planned.action, now);
        }
        assert!(kept.sizes().0 <= ADVISORY_THREADS_MOST && kept.guard.delivered_len() <= DELIVERED_MOST);
    }
    let took = began.elapsed();
    assert!(took < Duration::from_secs(2), "planning the burst took {took:?}");
    for thread in running {
        assert!(!kept.pending_for(thread).is_empty(), "{thread} lost its advisories");
        assert!(kept.guard.delivered(&flags[PAGES - 1], thread));
    }
    assert!(queued.iter().all(|thread| !kept.pending_for(thread).is_empty()), "one about to run lost its advisory");
    let told = t[RUNNING + RECENT..].iter().filter(|thread| !kept.pending_for(thread).is_empty()).count();
    assert_eq!(told, queued.len() + MAX_OTHER_THREADS_PER_BATCH, "of those long at rest, only so many");
    assert!(t[RUNNING..RUNNING + RECENT].iter().all(|thread| !kept.pending_for(thread).is_empty()), "every one lately run is told");
}

/// A steer sent again as the same message takes its own place: past the
/// most that are kept, no other goes for it.
#[test]
fn a_steer_sent_again_lets_no_other_go() {
    let t = thread(1);
    let mut kept = ReactiveStaleWork::new();
    for n in 0..STALE_STEERS_MOST as i64 {
        kept.steer_sent(&t, &format!("msg_{n}"), advisory("one", 1, T0 + n, "One."));
    }
    kept.steer_sent(&t, "msg_9", advisory("one", 2, T0 + MINUTE, "One, again."));
    assert_eq!(kept.sizes().3, STALE_STEERS_MOST);
    kept.steer_sent(&t, "msg_new", advisory("one", 3, T0 + MINUTE, "Another."));
    assert_eq!(kept.sizes().3, STALE_STEERS_MOST);
    assert_eq!(kept.fold_out(&t, &["msg_0".into(), "msg_1".into(), "msg_9".into()]), [false, true, true], "the oldest alone went, for the new one");
}

/// The same burst through a hub: sixty pages flagged by one check of the
/// paths they watch, in a project of 1,200 threads long at rest on the very
/// file. The runner is done with it within 4 s, the running thread is
/// steered and has the rest on its next turn, and no thread at rest is
/// woken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_burst_of_flags_among_a_thousand_threads_at_rest_never_holds_the_runner() {
    const PAGES: usize = 60;
    const RESTING: i64 = 1_200;
    let mut world = World::start("reactive-stale-work-flag-burst").await;
    let project = world.project("Orchard");
    for n in 0..PAGES {
        world.page(&project, &format!("rows/{n}"), &format!("Row {n}"), &["orchard/pears"]);
    }
    let pears = world.thread(&project, "Pears", "Pruning the pear rows", &["orchard/pears/rows.md"]);
    world.run(&pears, "Prune the pears").await;
    world.quiet().await;
    let key = world.thread(&project, "Template", "Netting the cherry rows", &[]);
    let row = world.hub.record.read(move |store| store.find::<pill_proto::Thread>(&key)).await.unwrap().expect("the template's row");
    let raw = rusqlite::Connection::open(world.hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(10)).unwrap();
    raw.execute_batch("BEGIN IMMEDIATE").unwrap();
    // Made three days ago and never run since.
    for (n, id) in many(RESTING as usize, T0 - 3 * 24 * 60 * MINUTE).into_iter().enumerate() {
        let mut copy = row.clone();
        copy.id = id;
        copy.title = format!("Thread {n}");
        copy.state = pill_proto::ThreadState::Warm;
        copy.paths = vec!["orchard/pears/rows.md".into()];
        raw.execute(
            "INSERT INTO r_thread (id, rev, created_rev, body, project, state) VALUES (?1, ?2, ?2, ?3, ?4, ?5)",
            rusqlite::params![copy.id.as_str(), row.rev.0 as i64, serde_json::to_string(&copy).unwrap(), project, copy.state.as_str()],
        )
        .unwrap();
    }
    raw.execute_batch("COMMIT").unwrap();
    drop(raw);
    let view = view_of(&world, &project).await;
    assert_eq!(view.candidates.iter().filter(|c| c.is_long_idle).count(), RESTING as usize, "the premise: each is long at rest");

    world.clock.advance(10 * MINUTE);
    let before = world.hub.stale_pause.enqueued();
    let began = Instant::now();
    world.client.done("wiki.check_watch_paths", json!({ "project": project, "paths": ["orchard/pears/rows.md"] }));
    tokio::time::timeout(WITHIN, world.hub.stale_pause.until(move |enqueued, applied, _| enqueued > before && applied == enqueued)).await.expect("the burst was never planned");
    let took = began.elapsed();
    eprintln!("{PAGES} flagged pages against {RESTING} threads at rest: planned in {took:?}");
    // Some 0.35 s in a debug build alone on 16 CPUs, 0.43 s beside the rest
    // of the suite: room for a machine many times slower, never for a stall.
    assert!(took < Duration::from_secs(4), "planning the burst took {took:?}");
    world.quiet().await;

    assert!(world.steers_of(&pears).iter().any(|steer| has_notice(&steer.message.text)), "the running thread was not steered");
    let started = world.frames.iter().filter(|frame| matches!(frame, HubFrame::StartTurn(_))).count();
    assert_eq!(started, 1, "a thread at rest was woken");
    world.end(&pears).await;
    let next = member_turn(&mut world, &pears).await;
    assert!(has_notice(next.message.context.as_deref().unwrap_or_default()), "the running thread lost its advisories: {:?}", next.message.context);
    world.stop().await;
}

/// The walls of a whole batch, read together, are the walls of each change
/// and thread read alone, whoever asks and whatever of: sealed on either
/// side, straddling, a contact's, archived or gone; of a page, a deliverable
/// or neither, there or not, in one project or the other, from a thread
/// each sees or not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batchs_walls_are_each_threads_own() {
    let mut world = World::start("reactive-stale-work-batch-walls").await;
    let open = world.project("Orchard");
    let vault = world.project("Vault");
    let wall = world.client.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
    world.client.done("project.set_compartment", json!({ "project": vault, "compartment": wall }));
    for project in [&open, &vault] {
        world.page(project, "prices", "Prices", &[]);
        world.page(project, "rows/pears", "Pears", &[]);
    }
    world.page(&vault, "escrow", "Escrow", &[]);
    let root = world.thread(&open, "Root", "Pruning", &[]);
    let sealed = world.thread(&vault, "Sealed", "Clauses", &[]);
    let helper = child(&mut world, &open, &root, "helper", "Helper", "Netting", &[]);
    let sealed_under_open = child(&mut world, &vault, &root, "helper", "Escrow", "Clauses", &[]);
    let open_under_sealed = child(&mut world, &open, &sealed, "helper", "Table", "Netting", &[]);
    let gone = world.thread(&open, "Archived", "Netting", &[]);
    world.client.done("thread.archive", json!({ "thread": gone }));
    let customer: pill_proto::ContactId = world.client.created("contact.add", json!({ "name": "A grower" })).parse().unwrap();
    let chat = world.thread(&open, "Grower chat", "A grower's questions", &[]);
    world.change_thread(&chat, move |row| row.origin = pill_proto::ThreadOrigin::Channel { channel: "WhatsApp".into(), contact: customer }).await;
    let outside = world.client.created("thread.create", json!({ "title": "Outside", "harness": "a-harness" }));
    let mut sheets = Vec::new();
    for (project, name) in [(&open, "a"), (&open, "b"), (&vault, "c")] {
        let made = world.client.done("deliverable.register", json!({ "project": project, "name": name, "media_type": "application/pdf", "source": { "kind": "node", "node": world.node_id, "path": format!("/srv/{name}.pdf") } }));
        sheets.push(made["output"]["deliverable"]["deliverable"].as_str().expect("the deliverable's id").to_owned());
    }
    sheets.push("dlv_01JD0000000000000000000001".into());
    sheets.push("no id at all".into());

    let ghost: ThreadId = IdGen::new().id(9);
    let mut targets: Vec<ThreadId> = [&root, &sealed, &helper, &sealed_under_open, &open_under_sealed, &gone, &chat, &outside].into_iter().map(|t| thread_id(t)).collect();
    targets.push(ghost.clone());
    let froms: Vec<Option<ThreadId>> = std::iter::once(None).chain(targets.iter().cloned().map(Some)).collect();
    let mut sources = Vec::new();
    for source_thread in &froms {
        let from = || source_thread.clone();
        sources.push(StaleSourceEvent::RuleChanged { id: "rul_x".into(), text: "Prune".into(), source_thread: from(), rev: 1 });
        for slug in ["prices", "rows/pears", "escrow", "rows/none", "Not A Slug!"] {
            sources.push(StaleSourceEvent::WikiChanged { slug: slug.into(), title: String::new(), stale_reason: None, watch_triggered: false, watch_paths: Vec::new(), source_thread: from(), rev: 1 });
        }
        for id in &sheets {
            sources.push(StaleSourceEvent::DeliverableChanged { id: id.clone(), path: None, title: String::new(), source_thread: from(), rev: 1 });
        }
    }
    let missing: ProjectId = IdGen::new().id(7);
    let projects: Vec<ProjectId> = vec![open.parse().unwrap(), vault.parse().unwrap(), missing];
    let asks: Vec<WallAsk> = projects.iter().flat_map(|project| sources.iter().map(|source| WallAsk { project: project.clone(), source: source.clone(), targets: targets.clone() })).collect();
    let now = world.clock.now();
    let asked = asks.clone();
    let (together, alone, backwards) = world
        .hub
        .record
        .read(move |store| {
            let alone: Vec<HashSet<ThreadId>> = asked.iter().map(|ask| walled_targets(store, &ask.project, &ask.source, &ask.targets, now)).collect();
            // Whichever change is read first, the answers are the same.
            let back: Vec<WallAsk> = asked.iter().rev().cloned().collect();
            let mut backwards = walled_batch(store, &back, now);
            backwards.reverse();
            Ok((walled_batch(store, &asked, now), alone, backwards))
        })
        .await
        .unwrap();
    assert_eq!(together.len(), asks.len());
    for (at, ask) in asks.iter().enumerate() {
        assert_eq!(together[at], alone[at], "{} of {:?}", ask.project, ask.source);
        assert_eq!(backwards[at], alone[at], "read last first: {} of {:?}", ask.project, ask.source);
    }
    // The premise: each kind of change is seen by some and walled from
    // others, and those who may see nothing see nothing.
    for kind in [StaleSourceKind::Rule, StaleSourceKind::Wiki, StaleSourceKind::Deliverable] {
        let of = || asks.iter().zip(&alone).filter(move |(ask, _)| ask.source.kind() == kind);
        assert!(of().any(|(_, walled)| walled.len() < targets.len()), "{kind:?} seen by none");
        assert!(of().all(|(_, walled)| walled.contains(&ghost) && walled.contains(&thread_id(&sealed_under_open)) && walled.contains(&thread_id(&open_under_sealed))), "{kind:?} seen by one that may see nothing");
    }
    world.stop().await;
}
