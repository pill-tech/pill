//! Wave HM-7: write-time collision advisories. A thread's successful
//! `ask_raise`, `item_file`, `item_claim`, `outcome_propose`,
//! `outcome_create` or `rule_add` is answered with an `advisories` array
//! naming what its project already holds that looks like it (an open ask,
//! an open item, an open outcome, an active rule) and the working threads
//! whose registered focus paths overlap the item's paths. At most three,
//! best first. Never a refusal: the write is done whatever is found. With
//! nothing found the answer has no `advisories` key at all, so it is what
//! it was before. Read as the calling thread reads: a sealed compartment's
//! rows and threads never reach a thread outside it.
//!
//! The lookup is held to 350 ms in a release build; these tests run a
//! debug build and give it [`LOOKUP_MS`] (`PILL_HUB_COLLISION_READ_MS`), so
//! a machine loaded by a parallel run never drops an advisory they wait
//! for.
//!
//! Run with `cargo test -p pill-hub --test duplicate_work collision_advisories::`.

use crate::common;

use std::sync::Arc;

use common::*;
use pill_hub::tools::ASK_RAISED_NOTE;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{HubFrame, NodeFrame};
use pill_proto::{IdGen, NodeId, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
/// How long the lookup may hold an answer in these tests.
const LOOKUP_MS: &str = "10000";

/// Gives the lookup [`LOOKUP_MS`], once for the whole run (every test sets
/// the same value).
fn generous_lookup() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| std::env::set_var("PILL_HUB_COLLISION_READ_MS", LOOKUP_MS));
}
const HOUR: i64 = 3_600_000;

struct World {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    /// The node the open projects' working threads run their turns on.
    node: StandIn,
}

impl World {
    async fn start(name: &str) -> World {
        generous_lookup();
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        // An item filed for Hive to place opens a hidden worker for it, which
        // gathers what it is told for this long (real time, whatever the
        // manual clock says) before it takes a turn. Running, it is placing
        // the item, and no other thread may start a worker on it: a test
        // slower than the window was refused. Longer than any test runs, so
        // the workers are told and never run.
        config.gather_ms = 3_600_000;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock).await.unwrap();
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        let node_id: NodeId = IdGen::new().id(1);
        let key = "the-key-this-node-was-given";
        member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
        member.harness("a-harness");
        let (node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
        World { _scratch: scratch, hub, member, node }
    }

    fn project(&mut self, name: &str) -> String {
        self.member.project_with(name, json!({ "harness": "a-harness" })).0
    }

    /// A project in a sealed compartment of its own.
    fn sealed_project(&mut self, name: &str) -> String {
        let project = self.project(name);
        let sealed = self.member.created("compartment.create", json!({ "name": format!("{name} compartment"), "sealed": true }));
        self.member.done("project.set_compartment", json!({ "project": project, "compartment": sealed }));
        project
    }

    /// A Discussion of the project, the member's, as its Hive.
    fn discussion(&mut self, project: &str, title: &str) -> String {
        self.member.created("thread.create", json!({ "project": project, "title": title }))
    }

    fn as_thread(&self, thread: &str) -> Client {
        connect_thread(&self.hub, &ThreadId::parse(thread).unwrap(), T0)
    }

    /// A thread that is working now (its turn runs on the node: started,
    /// and the start acknowledged), registered as touching `paths`.
    async fn working(&mut self, project: &str, title: &str, paths: &[&str]) -> String {
        let thread = self.discussion(project, title);
        self.as_thread(&thread).done("thread.register", json!({ "title": title, "short_desc": format!("{title}, now"), "focus_paths": paths }));
        self.member.done("thread.send", json!({ "thread": thread, "text": format!("Go on with {title}") }));
        let id = ThreadId::parse(&thread).unwrap();
        let turn = self
            .node
            .until(&format!("the turn of {title}"), |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.clone()),
                _ => None,
            })
            .await;
        self.node.applied(&turn.id).await;
        self.node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
        self.node.until("the start, acknowledged", |frame| acked(frame, &id, 1)).await;
        self.is_working(&thread, title);
        thread
    }

    fn is_working(&mut self, thread: &str, title: &str) {
        let index = self.member.ask(json!({ "do": "read", "name": "threads.index", "args": { "status": "working", "all_projects": true } }));
        assert!(index.to_string().contains(thread), "{title} is working: {index}");
    }

    /// A thread of the project registered as touching `paths`, between turns.
    fn idle(&mut self, project: &str, title: &str, paths: &[&str]) -> String {
        let thread = self.discussion(project, title);
        self.as_thread(&thread).done("thread.register", json!({ "title": title, "short_desc": format!("{title}, later"), "focus_paths": paths }));
        thread
    }

    /// An item the member files, left for Hive to place.
    fn item(&mut self, project: &str, title: &str, paths: &[&str]) -> String {
        let mut args = json!({ "project": project, "title": title, "auto_dispatch": false });
        if !paths.is_empty() {
            args["paths"] = json!(paths);
        }
        let answer = self.member.done("item.file", args);
        answer["output"]["item"].as_str().unwrap_or_else(|| panic!("no item: {answer}")).to_owned()
    }
}

fn choice(question: &str) -> Value {
    json!([{ "id": "d", "kind": "choice", "question": question, "required": true, "options": [{ "id": "a", "label": "Yes", "consequence": "." }, { "id": "b", "label": "No", "consequence": "." }] }])
}

/// Raises a non-blocking ask as the thread, and gives the whole answer.
fn raise(client: &mut Client, title: &str, question: &str) -> Value {
    client.done("ask.raise", json!({ "title": title, "context": "Context for the member.", "blocking": false, "parts": choice(question) }))
}

fn ask_id(answer: &Value) -> String {
    answer["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {answer}")).to_owned()
}

/// The answer's advisories; none when it has no `advisories` key, which
/// it never has empty.
fn advisories(answer: &Value) -> Vec<Value> {
    match answer.get("advisories") {
        None => Vec::new(),
        Some(Value::Array(list)) => {
            assert!(!list.is_empty() && list.len() <= 3, "1 to 3 advisories, never an empty list: {answer}");
            for advisory in list {
                let title = advisory["title"].as_str().unwrap_or_else(|| panic!("a title: {advisory}"));
                assert!(title.chars().count() <= 120 && !title.contains('\n'), "{advisory}");
                assert!(advisory["match_reason"].as_str().is_some_and(|r| !r.is_empty()), "{advisory}");
                assert!(advisory["id"].as_str().is_some_and(|id| !id.is_empty()), "{advisory}");
            }
            list.clone()
        }
        Some(other) => panic!("`advisories` is a list: {other}"),
    }
}

/// An answer with nothing found is exactly what it was before advisories:
/// its output and its revision, and on an ask raised to the member's Inbox
/// the one note every such ask's answer carries ([`ASK_RAISED_NOTE`]),
/// word for word: any other note is refused.
fn untouched(answer: &Value) {
    let keys: Vec<&String> = answer.as_object().unwrap_or_else(|| panic!("an object: {answer}")).keys().collect();
    assert!(answer.get("advisories").is_none(), "nothing collides: {answer}");
    assert!(keys.iter().all(|k| ["output", "revision", "replayed", "note"].contains(&k.as_str())), "{keys:?}: {answer}");
    if let Some(note) = answer.get("note") {
        assert_eq!(note, ASK_RAISED_NOTE, "only the raised ask's own note: {answer}");
    }
}

fn names(list: &[Value], kind: &str, id: &str) -> bool {
    list.iter().any(|a| a["kind"] == kind && a["id"] == id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_raised_ask_is_told_of_a_similar_open_ask_and_an_unrelated_one_is_told_nothing() {
    let mut world = World::start("collision-asks").await;
    let project = world.project("Engineering");
    let d1 = world.discussion(&project, "Event store");
    let d2 = world.discussion(&project, "Storage plan");
    let d3 = world.discussion(&project, "Ops budget");

    let first = raise(&mut world.as_thread(&d1), "Choose the database for the event store", "Postgres or SQLite for the event store?");
    untouched(&first);
    let first_id = ask_id(&first);

    // The same question from a sibling Discussion: told, and raised all the same.
    let second = raise(&mut world.as_thread(&d2), "Database choice for the event store", "Which database backs the event store?");
    let found = advisories(&second);
    assert_eq!(found.len(), 1, "{second}");
    assert_eq!(found[0]["kind"], "similar_open_ask", "{second}");
    assert_eq!(found[0]["id"], first_id.as_str(), "{second}");
    assert_eq!(found[0]["title"], "Choose the database for the event store");
    assert_eq!(found[0]["thread"], d1.as_str(), "the thread it came from: {second}");
    let second_id = ask_id(&second);
    assert_ne!(second_id, first_id, "the ask is raised, never merged or refused");
    assert!(!names(&found, "similar_open_ask", &second_id), "never itself");

    // An unrelated topic: no advisories at all.
    let third = raise(&mut world.as_thread(&d3), "Approve the Hetzner server spend", "Spend 40 EUR a month on a bigger box?");
    untouched(&third);

    // A withdrawn ask is not open: never named.
    world.member.done("ask.withdraw", json!({ "ask": first_id, "note": "Asked again." }));
    world.member.done("ask.withdraw", json!({ "ask": second_id, "note": "Asked again." }));
    let again = raise(&mut world.as_thread(&d3), "Event store database choice", "Postgres or SQLite?");
    untouched(&again);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_filed_item_is_told_of_a_similar_open_item_and_working_threads_touching_its_paths() {
    let mut world = World::start("collision-items").await;
    let project = world.project("Engineering");
    let hive = world.discussion(&project, "Plan the week");
    let existing = world.item(&project, "Wire the gateway retry budget", &[]);
    let gateway = world.working(&project, "Gateway work", &["pill/crates/hub/src/gateway/", "pill/crates/hub/src/runner.rs"]).await;
    // Near misses: a sibling folder sharing a name's start, and a thread
    // touching the same folder that is not working now.
    let _hubbub = world.working(&project, "Hubbub work", &["pill/crates/hub/src/gatewayish"]).await;
    let _resting = world.idle(&project, "Resting gateway work", &["pill/crates/hub/src/gateway"]);

    let mut client = world.as_thread(&hive);
    let answer = client.done(
        "item.file",
        json!({ "project": project, "title": "Gateway retry budget wiring", "paths": ["/srv/pill/pill/crates/hub/src/gateway/retry.rs"], "auto_dispatch": false }),
    );
    let made = answer["output"]["item"].as_str().unwrap().to_owned();
    assert_eq!(answer["output"]["how"], "new", "filed as a new item all the same: {answer}");
    let found = advisories(&answer);
    assert!(names(&found, "similar_open_item", &existing), "{answer}");
    assert!(names(&found, "focus_path_overlap", &gateway), "{answer}");
    assert_eq!(found.len(), 2, "never a sibling folder, an idle thread or itself: {answer}");
    let overlap = found.iter().find(|a| a["kind"] == "focus_path_overlap").unwrap();
    assert_eq!(overlap["thread"], gateway.as_str());
    assert_eq!(overlap["title"], "Gateway work");
    assert!(overlap["match_reason"].as_str().unwrap().contains("pill/crates/hub/src/gateway"), "{overlap}");
    assert!(!names(&found, "similar_open_item", &made), "never itself");

    // Unrelated, and touching nothing anyone works on: nothing.
    let quiet = client.done("item.file", json!({ "project": project, "title": "Refresh the pricing page copy", "paths": ["/srv/pill/site/pricing.md"], "auto_dispatch": false }));
    untouched(&quiet);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claimed_item_is_told_of_working_threads_touching_its_paths_never_the_claimer() {
    let mut world = World::start("collision-claims").await;
    let project = world.project("Engineering");
    let runner = world.working(&project, "Runner hot lane", &["pill/crates/hub/src/runner.rs"]).await;
    let me = world.working(&project, "Backoff tuning", &["pill/crates/hub/src/runner.rs"]).await;
    let item = world.item(&project, "Tune the runner backoff", &["/srv/pill/pill/crates/hub/src/runner.rs"]);
    let other = world.item(&project, "Tidy the docs index", &["/srv/pill/docs/index.md"]);

    let mut client = world.as_thread(&me);
    let claimed = client.done("item.claim", json!({ "item": item, "lease": HOUR }));
    let found = advisories(&claimed);
    assert_eq!(found.len(), 1, "{claimed}");
    assert_eq!(found[0]["kind"], "focus_path_overlap");
    assert_eq!(found[0]["id"], runner.as_str());
    assert!(found[0]["match_reason"].as_str().unwrap().contains("runner.rs"), "{claimed}");

    let quiet = client.done("item.claim", json!({ "item": other, "lease": HOUR }));
    untouched(&quiet);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_proposed_or_created_outcome_is_told_of_a_similar_open_outcome() {
    let mut world = World::start("collision-outcomes").await;
    let project = world.project("Engineering");
    let existing = world.member.created("outcome.create", json!({ "project": project, "title": "Daily-Driver UX polish" }));
    let _unrelated = world.member.created("outcome.create", json!({ "project": project, "title": "Billing exports" }));
    let hive = world.discussion(&project, "UX review");
    let mut client = world.as_thread(&hive);

    let proposed = client.done("outcome.propose", json!({ "title": "Polish the daily-driver UX", "statement": "Make the app feel finished every day." }));
    let found = advisories(&proposed);
    assert_eq!(found.len(), 1, "{proposed}");
    assert_eq!(found[0]["kind"], "similar_open_outcome");
    assert_eq!(found[0]["id"], existing.as_str());

    let quiet = client.done("outcome.propose", json!({ "title": "Hetzner server spend audit", "statement": "Know what each box costs." }));
    untouched(&quiet);

    // The same outcome proposed from a sibling discussion while the first
    // proposal waits: told of the outcome and of the proposal, never of
    // its own.
    let pending = proposed["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("a proposal is an ask: {proposed}")).to_owned();
    let sibling = world.discussion(&project, "Daily use");
    let again = world.as_thread(&sibling).done("outcome.propose", json!({ "title": "Polish the daily-driver UX", "statement": "Every day." }));
    let found = advisories(&again);
    assert!(names(&found, "similar_open_outcome", &existing), "{again}");
    assert!(names(&found, "similar_open_ask", &pending), "{again}");
    let told = found.iter().find(|a| a["id"] == pending.as_str()).unwrap();
    assert_eq!(told["thread"], hive.as_str(), "{again}");
    let own = again["output"]["ask"]["id"].as_str().unwrap();
    assert!(!again["advisories"].to_string().contains(own), "never itself: {again}");

    // A part of an open outcome, named like a sibling part.
    let part = world.member.created("outcome.create", json!({ "project": project, "parent": existing, "title": "Mobile composer keyboard handling" }));
    let created = client.done("outcome.create", json!({ "project": project, "parent": existing, "title": "Composer keyboard handling on mobile" }));
    let made = created["output"]["row"]["id"].as_str().unwrap().to_owned();
    let found = advisories(&created);
    assert!(names(&found, "similar_open_outcome", &part), "{created}");
    assert!(!names(&found, "similar_open_outcome", &made), "never itself: {created}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_added_rule_is_told_of_an_active_rule_worded_alike() {
    let mut world = World::start("collision-rules").await;
    let project = world.project("Engineering");
    let hive = world.discussion(&project, "Ways of working");
    let mut client = world.as_thread(&hive);
    let scope = json!({ "kind": "project", "project": project });

    let first = client.done("rule.add", json!({ "scope": scope, "text": "Run every cargo build and test suite on the cloud sandbox, never locally on the Mac." }));
    untouched(&first);
    let first_id = first["output"]["row"]["id"].as_str().expect("the rule made").to_owned();

    let second = client.done("rule.add", json!({ "scope": scope, "text": "Cargo test suites run on the cloud sandbox only." }));
    let found = advisories(&second);
    assert_eq!(found.len(), 1, "{second}");
    assert_eq!(found[0]["kind"], "similar_active_rule");
    assert_eq!(found[0]["id"], first_id.as_str(), "{second}");

    let quiet = client.done("rule.add", json!({ "scope": scope, "text": "Write release notes in plain words with no commit hashes." }));
    untouched(&quiet);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn at_most_three_advisories_best_first() {
    let mut world = World::start("collision-cap").await;
    let project = world.project("Engineering");
    let mut ids = Vec::new();
    for (n, title) in [
        "Choose the database for the event store",
        "Event store database: Postgres or SQLite",
        "Database for the event store and its backups",
        "Event store database migration plan",
        "Event store database hosting choice",
    ]
    .into_iter()
    .enumerate()
    {
        let thread = world.discussion(&project, &format!("Discussion {n}"));
        ids.push(ask_id(&raise(&mut world.as_thread(&thread), title, "Which database for the event store?")));
    }
    let last = world.discussion(&project, "The last word");
    let mut client = world.as_thread(&last);
    let answer = raise(&mut client, "Pick the event store database", "Which database for the event store?");
    let found = advisories(&answer);
    assert_eq!(found.len(), 3, "five alike, three told: {answer}");
    assert!(found.iter().all(|a| a["kind"] == "similar_open_ask" && ids.iter().any(|id| a["id"] == id.as_str())), "{answer}");
    let distinct: std::collections::HashSet<&str> = found.iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(distinct.len(), 3, "one per row: {answer}");
    // Best first: the two that share three of four words with the fewest
    // others ("choose", "backups") lead, newest first; then the newest of
    // the three that bring two more words each.
    let order: Vec<&str> = found.iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(order, [ids[2].as_str(), ids[0].as_str(), ids[4].as_str()], "{answer}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_compartments_asks_items_outcomes_rules_and_threads_never_reach_a_thread_outside_it() {
    let mut world = World::start("collision-sealed").await;
    let open = world.project("Engineering");
    let sealed = world.sealed_project("Client A");

    // Everything the sealed project holds is worded as the open project's
    // writes will be, and touches the same paths.
    let sealed_hive = world.discussion(&sealed, "Client A storage");
    let sealed_ask = ask_id(&raise(&mut world.as_thread(&sealed_hive), "Choose the database for the event store", "Postgres or SQLite?"));
    let sealed_item = world.item(&sealed, "Wire the gateway retry budget", &[]);
    let sealed_outcome = world.member.created("outcome.create", json!({ "project": sealed, "title": "Daily-Driver UX polish" }));
    // Registered as touching the same folder, but idle: it is never sent
    // a turn here, and no place in this harness reaches the sealed
    // compartment. A sealed thread is in another project, so a focus
    // overlap (working threads of the item's own project only) never
    // names it. That a *working* thread the caller may not see is never
    // told, inside the caller's own project, is proven where a working
    // one can be made: `collision::tests::
    // a_working_straddler_under_a_sealed_parent_is_never_told_and_a_working_peer_is`.
    let sealed_worker = world.idle(&sealed, "Client A gateway work", &["pill/crates/hub/src/gateway/"]);
    let sealed_rule = world.as_thread(&sealed_hive).done("rule.add", json!({ "scope": { "kind": "project", "project": sealed }, "text": "Run every cargo build and test suite on the cloud sandbox." }));
    let secrets: Vec<String> = [sealed_ask.clone(), sealed_item.clone(), sealed_outcome.clone(), sealed_worker.clone(), sealed_hive.clone(), sealed.clone()]
        .into_iter()
        .chain(sealed_rule["output"]["row"]["id"].as_str().map(str::to_owned))
        .collect();
    let never = |answer: &Value| {
        let text = answer.to_string();
        for secret in &secrets {
            assert!(!text.contains(secret.as_str()), "{secret} leaked: {text}");
        }
        assert!(!text.contains("Client A"), "{text}");
    };

    let hive = world.discussion(&open, "Engineering storage");
    let mut client = world.as_thread(&hive);
    let asked = raise(&mut client, "Database choice for the event store", "Which database backs the event store?");
    never(&asked);
    untouched(&asked);
    let filed = client.done("item.file", json!({ "project": open, "title": "Gateway retry budget wiring", "paths": ["/srv/pill/pill/crates/hub/src/gateway/retry.rs"], "auto_dispatch": false }));
    never(&filed);
    untouched(&filed);
    let item = filed["output"]["item"].as_str().unwrap().to_owned();
    let claimed = client.done("item.claim", json!({ "item": item, "lease": HOUR }));
    never(&claimed);
    untouched(&claimed);
    let proposed = client.done("outcome.propose", json!({ "title": "Polish the daily-driver UX", "statement": "Make it feel finished." }));
    never(&proposed);
    untouched(&proposed);
    let ruled = client.done("rule.add", json!({ "scope": { "kind": "project", "project": open }, "text": "Cargo test suites run on the cloud sandbox only." }));
    never(&ruled);
    untouched(&ruled);

    // Inside the compartment, its own rows are told: the lookup works there.
    let sealed_sibling = world.discussion(&sealed, "Client A planning");
    let inside = raise(&mut world.as_thread(&sealed_sibling), "Database choice for the event store", "Which database backs the event store?");
    let found = advisories(&inside);
    assert!(names(&found, "similar_open_ask", &sealed_ask), "{inside}");
    // And nothing of the open project reaches it.
    let open_ask = ask_id(&asked);
    assert!(!inside.to_string().contains(&open_ask), "{inside}");
    assert!(!inside.to_string().contains(&hive), "{inside}");
}

/// HM-15b (Review 1 P2-1): a thread registering what it does is told of a
/// thread working now on the same request, read by the whole request that
/// thread's turn started with (the hub's own ledger of them), past what its
/// registration says: here the request alone names the work, its
/// registration nothing of it, and the file it names comes after the first
/// 180 characters.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_registration_is_told_of_a_working_thread_by_its_whole_running_request() {
    let mut world = World::start("collision-long-request").await;
    let project = world.project("Mobile");
    let lead = world.discussion(&project, "Launch work");
    world.as_thread(&lead).done("thread.register", json!({ "title": "Launch work", "short_desc": "Launch work, now", "focus_paths": ["app/launch/boot.swift"] }));
    let request = "Speed up the iOS cold launch sync. Measure the cold launch sync on a real device first, then speed up the iOS cold launch sync again and measure the cold launch sync once more, and then write the plan for the iOS cold launch sync to boot-notes.md";
    assert!(request.len() > 180 && request.find("boot-notes.md").is_some_and(|at| at > 180), "the premise: the file is named past 180 characters");
    world.member.done("thread.send", json!({ "thread": lead, "text": request }));
    let id = ThreadId::parse(&lead).unwrap();
    let turn = world
        .node
        .until("the leader's turn", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.clone()),
            _ => None,
        })
        .await;
    world.node.applied(&turn.id).await;
    world.node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
    world.node.until("the start, acknowledged", |frame| acked(frame, &id, 1)).await;
    world.is_working(&lead, "Launch work");
    assert!(world.hub.remembered_requests().get(&id).is_some_and(|kept| kept.contains("boot-notes.md")), "the hub's ledger keeps its whole request");

    let second = world.discussion(&project, "Cold launch sync");
    let registered = world.as_thread(&second).done("thread.register", json!({ "title": "Cold launch sync", "short_desc": "Speed up the iOS cold launch sync and write the plan to boot-notes.md", "focus_paths": ["docs/notes/sync.md"] }));
    let found = advisories(&registered);
    assert!(names(&found, "similar_working_thread", &lead), "told of the leader by its running request: {registered}");
}

// ================================================================== HM-16

impl World {
    /// A role of `project`, on the harness.
    fn role(&mut self, project: &str, name: &str) -> String {
        self.member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": name, "harness": "a-harness" }))
    }

    /// A thread of `role`, made by the coordinator `by` (a member starts
    /// only discussions), registered with no paths as `desc`, its turn on
    /// `request` running now.
    async fn working_as(&mut self, project: &str, by: &str, role: &str, title: &str, desc: &str, request: &str) -> String {
        let thread = self.as_thread(by).created("thread.create", json!({ "project": project, "title": title, "role": role, "harness": "a-harness" }));
        self.as_thread(&thread).done("thread.register", json!({ "title": title, "short_desc": desc, "focus_paths": [] }));
        self.member.done("thread.send", json!({ "thread": thread, "text": request }));
        let id = ThreadId::parse(&thread).unwrap();
        let turn = self
            .node
            .until(&format!("the turn of {title}"), |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.clone()),
                _ => None,
            })
            .await;
        self.node.applied(&turn.id).await;
        self.node.send(&NodeFrame::Entry(mark_piece(&id, 1, started()))).await;
        self.node.until("the start, acknowledged", |frame| acked(frame, &id, 1)).await;
        self.is_working(&thread, title);
        thread
    }
}

/// HM-16 (B2, #31740): a coordinator making a thread of a role with no
/// paths on a task is told of the threads of that role already working on
/// it: one another coordinator started, and its own other worker (a
/// sibling). Never one of another role, nor one on another task.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_made_thread_is_told_of_a_pathless_peer_of_its_role_on_its_task() {
    let mut world = World::start("collision-thread-create").await;
    let project = world.project("Gate");
    let reviewer = world.role(&project, "Reviewer");
    let auditor = world.role(&project, "Auditor");
    let task = world.item(&project, "Durable zombie-wake prevention", &[]);
    let other_task = world.item(&project, "Rotate the signing keys", &[]);
    let hive = world.discussion(&project, "Coordinator");
    let elsewhere = world.discussion(&project, "Another coordinator");

    let cousin = world.working_as(&project, &elsewhere, &reviewer, "Review 1", &format!("Adversarial review of {task}"), "Go on with the review").await;
    let sibling = world.working_as(&project, &hive, &reviewer, "Review 1 bis", &format!("Adversarial review of {task}"), "Go on with the review").await;
    let auditing = world.working_as(&project, &elsewhere, &auditor, "Audit", &format!("Adversarial review of {task}"), "Go on with the audit").await;

    let made = world.as_thread(&hive).done("thread.create", json!({ "project": project, "title": "Review 1 again", "role": reviewer, "harness": "a-harness", "claim_item": task }));
    let found = advisories(&made);
    assert!(names(&found, "similar_working_thread", &cousin), "another coordinator's: {made}");
    assert!(names(&found, "similar_working_thread", &sibling), "its own other worker: {made}");
    assert!(!names(&found, "similar_working_thread", &auditing), "another role: {made}");
    let told = found.iter().find(|a| a["id"] == cousin.as_str()).unwrap();
    assert!(told["match_reason"].as_str().unwrap().contains("it holds the same task"), "{told}");
    let text = made["advisories"].to_string();
    assert!(!text.contains(&task) && !text.contains("zombie"), "no item id or title said: {text}");

    // On another task: nothing of them.
    let quiet = world.as_thread(&hive).done("thread.create", json!({ "project": project, "title": "Review 2", "role": reviewer, "harness": "a-harness", "claim_item": other_task }));
    let found = advisories(&quiet);
    assert!(!found.iter().any(|a| a["kind"] == "similar_working_thread"), "{quiet}");
}

/// HM-16 (B2): a thread of a role with no paths claiming a task is told of
/// a thread of its role already working on it, beside any focus overlap.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claim_is_told_of_a_pathless_peer_of_its_role_working_on_the_task() {
    let mut world = World::start("collision-claim-peer").await;
    let project = world.project("Gate");
    let reviewer = world.role(&project, "Reviewer");
    let task = world.item(&project, "Durable zombie-wake prevention", &[]);
    let other_task = world.item(&project, "Rotate the signing keys", &[]);
    let hive = world.discussion(&project, "Coordinator");
    let elsewhere = world.discussion(&project, "Another coordinator");
    let first = world.working_as(&project, &elsewhere, &reviewer, "Review 1", &format!("Adversarial review of {task}"), "Go on with the review").await;

    let second = world.as_thread(&hive).created("thread.create", json!({ "project": project, "title": "Review 1 again", "role": reviewer, "harness": "a-harness" }));
    let mut client = world.as_thread(&second);
    client.done("thread.register", json!({ "title": "Review 1 again", "short_desc": "Adversarial review of the wave", "focus_paths": [] }));
    let claimed = client.done("item.claim", json!({ "item": task, "lease": HOUR }));
    let found = advisories(&claimed);
    assert!(names(&found, "similar_working_thread", &first), "{claimed}");

    // A third of the role claiming another task: nothing of them.
    let third = world.as_thread(&hive).created("thread.create", json!({ "project": project, "title": "Review 2", "role": reviewer, "harness": "a-harness" }));
    let mut client = world.as_thread(&third);
    client.done("thread.register", json!({ "title": "Review 2", "short_desc": "Adversarial review of the keys", "focus_paths": [] }));
    let quiet = client.done("item.claim", json!({ "item": other_task, "lease": HOUR }));
    assert!(!advisories(&quiet).iter().any(|a| a["kind"] == "similar_working_thread"), "{quiet}");
}

/// HM-16 Review 1 P1-1: a reviewer registering a brief from the same
/// template as a working peer of its role, for another task, is told
/// nothing of it; nor is a thread made on that other task.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn templated_briefs_on_two_tasks_are_never_told_as_the_same_work() {
    let mut world = World::start("collision-templated").await;
    let project = world.project("Gate");
    let reviewer = world.role(&project, "Reviewer");
    let task = world.item(&project, "Durable zombie-wake prevention", &[]);
    let other_task = world.item(&project, "Rotate the signing keys", &[]);
    let hive = world.discussion(&project, "Coordinator");
    let elsewhere = world.discussion(&project, "Another coordinator");
    let brief = |item: &str| format!("Step 2 Review 1 for {item}: adversarial audit of the wave diff against the locked spec; fetch the branch, run the checks, post the verdict");
    let working = world.working_as(&project, &elsewhere, &reviewer, "Review 1", &brief(&task), "Go on with the review").await;

    let made = world.as_thread(&hive).done("thread.create", json!({ "project": project, "title": "Review 1", "role": reviewer, "harness": "a-harness", "claim_item": other_task }));
    assert!(!names(&advisories(&made), "similar_working_thread", &working), "{made}");
    let id = made["output"]["row"]["id"].as_str().unwrap().to_owned();
    let registered = world.as_thread(&id).done("thread.register", json!({ "title": "Review 1", "short_desc": brief(&other_task), "focus_paths": [] }));
    assert!(!names(&advisories(&registered), "similar_working_thread", &working), "{registered}");
}
