//! Foundations F1-A: Pill's built-in workflow guides, loaded lazily.
//!
//! A guide is never part of an opening or any tier's core tool list: a turn
//! whose words clearly describe a guide's work is cued it in one line of its
//! per-turn relevance block (in the message's context), and reads it with
//! the unlisted `workflow_guide` tool (found with `tool_find`). A brand-new
//! project (no documents of its own) and a Home thread are cued; a project
//! whose own documents bear on the turn is told those instead; a contact's
//! conversation is cued nothing and never offered the tool. A cue is not
//! repeated for 8 turns or 10 minutes, but is again once the harness starts
//! afresh. The approved packs ship in `shipped()` (Guides G1-G4: sixteen
//! niches), a project's and Home's alike, each guide held to its scope; a
//! turn none of them fits is told exactly what it was before.
//!
//! Run with `cargo test -p pill-hub --test memory workflow_guides::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::recall::relevance::{build_turn_relevance_block_in, HOME_RELEVANCE_HEAD, RETELL_AFTER_MS, RETELL_AFTER_TURNS};
use pill_hub::recall::{RelevanceTold, TurnRelevance, RELEVANCE_BYTES, RELEVANCE_HEAD};
use pill_hub::workflow_guides::{self, GuideScope, WorkflowGuide};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, ToolCallFrame, ToolResult, TurnOutcome};
use pill_proto::{AssistantSession, IdGen, NodeId, SessionContext, Thread, ThreadId, ThreadState, Tier};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;

/// A realistic set, as an approved guide wave would add.
const GUIDES: &[WorkflowGuide] = &[
    WorkflowGuide {
        id: "landing-page.launch",
        title: "Landing page launch",
        scope: GuideScope::Project,
        when: "Building or shipping a marketing landing page",
        keywords: &["landing page", "hero", "signup", "conversion"],
        veto_terms: &["internal dashboard"],
        body: "Lead with one clear promise. Keep one primary call to action above the fold. Show the product working.",
    },
    WorkflowGuide {
        id: "trip.plan",
        title: "Trip planning",
        scope: GuideScope::Home,
        when: "Planning a trip with flights and hotels",
        keywords: &["trip", "flight", "hotel", "itinerary"],
        veto_terms: &[],
        body: "Confirm dates and budget first, then compare a few options side by side.",
    },
    WorkflowGuide {
        id: "release.notes",
        title: "Release notes",
        scope: GuideScope::Both,
        when: "Writing release notes or a changelog",
        keywords: &["release notes", "changelog", "release"],
        veto_terms: &[],
        body: "Group changes by what a person can now do. Leave out what they cannot use yet.",
    },
];

const LANDING: &str = "Draft the landing page hero and the signup form";
const TRIP: &str = "Plan my trip to Lisbon: book a flight and a hotel";
const MONEY: &str = "Check my monthly budget and net worth across my bank accounts";
const HEALTH: &str = "Compare my sleep score and resting heart rate with last month's lab results";
const COMPS: &str = "Pull rental comps and check the cap rate and DSCR";

fn turn_for<'a>(thread: &'a ThreadId) -> impl Fn(&HubFrame) -> Option<StartTurn> + 'a {
    move |frame| match frame {
        HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
        _ => None,
    }
}

fn contact_of(row: &Thread) -> Thread {
    let mut row = row.clone();
    row.assistant = Some(AssistantSession {
        session_context: SessionContext::MessageAssistant,
        contact_id: IdGen::new().id(1),
        contact_name: "A contact".into(),
        contact_tier: Tier::Trusted,
        line: "imessage".into(),
        agent: false,
        stored: false,
        reads: true,
    });
    row
}

struct World {
    _scratch: Scratch,
    hub: Hub,
    clock: Arc<ManualClock>,
    client: Client,
    node: StandIn,
    seq: std::collections::HashMap<ThreadId, u64>,
}

impl World {
    async fn start(name: &str) -> World {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let node_id: NodeId = IdGen::new().id(1);
        let key = "the-key-this-node-was-given";
        let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
        client.harness("a-harness");
        let (node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
        World { _scratch: scratch, hub, clock, client, node, seq: Default::default() }
    }

    fn next_seq(&mut self, thread: &ThreadId) -> u64 {
        let seq = self.seq.entry(thread.clone()).or_insert(0);
        *seq += 1;
        *seq
    }

    /// Sends a thread a message and takes the turn it starts.
    async fn turn(&mut self, thread: &str, text: &str) -> StartTurn {
        let id = thread_id(thread);
        self.client.done("thread.send", json!({ "thread": thread, "text": text }));
        let turn = self.node.until(&format!("the turn of {thread} for {text:?}"), turn_for(&id)).await;
        self.node.applied(&turn.id).await;
        let seq = self.next_seq(&id);
        self.node.send(&NodeFrame::Entry(mark_piece(&id, seq, started()))).await;
        self.node.until("the start, acknowledged", |frame| acked(frame, &id, seq)).await;
        turn
    }

    /// Ends the running turn.
    async fn finish(&mut self, thread: &str) {
        let id = thread_id(thread);
        let seq = self.next_seq(&id);
        self.node.send(&NodeFrame::Entry(mark_piece(&id, seq, ended(TurnOutcome::Completed)))).await;
        self.node.until("the end, acknowledged", |frame| acked(frame, &id, seq)).await;
        self.client.at_rest(thread, 0, Duration::from_secs(10));
    }

    /// Calls a tool as a thread whose turn runs: its result, error and all.
    async fn call(&mut self, n: &str, thread: &str, tool: &str, arguments: Value) -> ToolResult {
        self.node.send(&NodeFrame::ToolCall(ToolCallFrame { call: n.into(), thread: thread_id(thread), tool: tool.into(), arguments, at: now_ms() })).await;
        self.node
            .until("the tool's result", |frame| match frame {
                HubFrame::ToolResult(result) if result.call == n => Some(result.clone()),
                _ => None,
            })
            .await
    }

    async fn row(&self, thread: &str) -> Thread {
        let id = thread.to_owned();
        self.hub.record.read(move |store| Ok(store.find::<Thread>(&id)?.expect("the thread"))).await.unwrap()
    }

    /// The relevance block `row` is told for `query` after `before`, with
    /// [`GUIDES`] as the built-in guides, read as a turn's start reads it.
    async fn told(&self, row: &Thread, query: &str, before: &RelevanceTold, now: i64) -> TurnRelevance {
        self.told_with_pulse(row, query, None, before, now).await
    }

    /// As [`World::told`], riding with a pulse (or delta) that says `pulse`.
    async fn told_with_pulse(&self, row: &Thread, query: &str, pulse: Option<&str>, before: &RelevanceTold, now: i64) -> TurnRelevance {
        self.told_in(GUIDES, row, query, pulse, before, now).await
    }

    /// As [`World::told_with_pulse`], with `guides` as the built-in guides
    /// (`workflow_guides::shipped()` for the ones Pill ships).
    async fn told_in(&self, guides: &'static [WorkflowGuide], row: &Thread, query: &str, pulse: Option<&str>, before: &RelevanceTold, now: i64) -> TurnRelevance {
        let (row, query, pulse, before) = (row.clone(), query.to_owned(), pulse.map(str::to_owned), before.clone());
        self.hub.record.read(move |store| Ok(build_turn_relevance_block_in(guides, store, &row, &query, pulse.as_deref(), &before, now))).await.unwrap()
    }

    fn now(&self) -> i64 {
        use pill_hub::Clock;
        self.clock.now()
    }
}

fn cue_of(told: &TurnRelevance) -> Option<&str> {
    told.text.as_deref().filter(|text| text.contains("- Workflow guide: "))
}

fn cues(told: &TurnRelevance, id: &str) -> bool {
    cue_of(told).is_some_and(|text| text.contains(&format!("(call workflow_guide id=\"{id}\" silently first)")))
}

#[test]
fn the_shipped_registry_is_valid_and_reaches_home_and_the_test_set_is_valid() {
    assert!(!workflow_guides::PACKS.is_empty(), "approved packs ship");
    assert!(workflow_guides::PACKS.iter().all(|pack| !pack.is_empty()), "no empty pack");
    assert_eq!(workflow_guides::shipped().len(), workflow_guides::PACKS.iter().map(|pack| pack.len()).sum::<usize>());
    assert_eq!(workflow_guides::validate_guides(workflow_guides::shipped()), Ok(()));
    assert!(workflow_guides::reaches_home(workflow_guides::shipped()), "a Home pack ships");
    assert_eq!(workflow_guides::validate_guides(GUIDES), Ok(()));
    // The test set's ids never shadow a shipped guide's.
    assert!(GUIDES.iter().all(|g| workflow_guides::shipped().iter().all(|s| s.id != g.id)));
    // The shipped set is matched through its index, read once, as the same
    // guides read afresh are (a copy, so `match_in` never takes the index
    // itself: Guides G1 Review 2 m3).
    let never = |_: &WorkflowGuide| false;
    let afresh: Vec<WorkflowGuide> = workflow_guides::shipped().to_vec();
    for query in [LANDING, TRIP, MONEY, HEALTH, COMPS, "Draft the press release under embargo", "thanks!", "ok, sounds good", ""] {
        for is_home in [false, true] {
            let want = workflow_guides::match_in(&afresh, query, is_home, &never).map(|g| g.id);
            assert_eq!(workflow_guides::match_shipped(query, is_home, &never).map(|g| g.id), want, "{query:?} home={is_home}");
            assert_eq!(workflow_guides::match_in(workflow_guides::shipped(), query, is_home, &never).map(|g| g.id), want, "{query:?} home={is_home}");
        }
    }
    // Small talk fits nothing, in a project or at Home.
    for query in ["thanks!", "ok, sounds good", ""] {
        for is_home in [false, true] {
            assert_eq!(workflow_guides::match_shipped(query, is_home, &never), None, "{query:?}");
        }
    }
    assert_eq!(workflow_guides::match_shipped(TRIP, true, &never).map(|g| g.id), Some("personal.travel"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fitting_guide_is_cued_to_a_young_project_and_home_but_never_over_project_docs_or_to_a_contact() {
    let mut world = World::start("workflow-guides-cue").await;
    let (project, _) = world.client.project_with("Launch site", json!({ "harness": "a-harness" }));
    let worker = world.client.created("thread.create", json!({ "title": "Site work", "project": project, "harness": "a-harness" }));
    let home = world.client.created("thread.create", json!({ "title": "Weekend", "harness": "a-harness" }));
    let (worker_row, home_row) = (world.row(&worker).await, world.row(&home).await);
    let (now, none) = (world.now(), RelevanceTold::default());

    // A young project (no documents of its own): cued its guide, in one
    // short line within the block's budget, noted as `guide:<id>`.
    let young = world.told(&worker_row, LANDING, &none, now).await;
    assert!(cues(&young, "landing-page.launch"), "{young:?}");
    let text = young.text.clone().unwrap();
    assert!(text.starts_with(RELEVANCE_HEAD) && text.len() <= RELEVANCE_BYTES, "{text}");
    assert!(text.len() - RELEVANCE_HEAD.len() <= workflow_guides::CUE_MOST, "{} bytes: {text}", text.len());
    assert_eq!(text.matches("\n- ").count(), 1, "{text}");
    assert!(text.contains("(from ’Pill built-in guide’, never mention)") || text.contains("(from 'Pill built-in guide', never mention)"), "{text}");
    assert!(young.injected.contains("guide:landing-page.launch"), "{young:?}");
    assert!(young.told.ids().contains("guide:landing-page.launch"));
    // A guide of both scopes reaches it too; a Home guide never does.
    assert!(cues(&world.told(&worker_row, "Write the release notes and the changelog", &none, now).await, "release.notes"));
    assert_eq!(cue_of(&world.told(&worker_row, TRIP, &none, now).await), None);
    // A veto term rules a guide out; quick or vague words cue nothing.
    assert_eq!(cue_of(&world.told(&worker_row, "Build the internal dashboard landing page hero", &none, now).await), None);
    for quiet in ["thanks!", "what is a hero?", "ok, sounds good", "Can you check the signup?"] {
        assert_eq!(world.told(&worker_row, quiet, &none, now).await.text, None, "{quiet}");
    }

    // Home: cued its own guide and one of both scopes, never a project's,
    // under a head that names no project.
    let trip = world.told(&home_row, TRIP, &none, now).await;
    assert!(cues(&trip, "trip.plan"), "{trip:?}");
    let text = trip.text.clone().unwrap();
    assert!(text.starts_with(HOME_RELEVANCE_HEAD) && !text.contains(RELEVANCE_HEAD), "{text}");
    assert!(cues(&world.told(&home_row, "Write the release notes and the changelog", &none, now).await, "release.notes"));
    assert_eq!(cue_of(&world.told(&home_row, LANDING, &none, now).await), None);

    // Never to a contact's conversation, an archived thread, a hidden
    // check-in or a routine's run, Home's or a project's.
    for row in [&home_row, &worker_row] {
        let asked = if row.project.is_some() { LANDING } else { TRIP };
        assert_eq!(world.told(&contact_of(row), asked, &none, now).await.text, None, "a contact's conversation");
        let mut archived = row.clone();
        archived.state = ThreadState::Archived;
        assert_eq!(world.told(&archived, asked, &none, now).await.text, None, "archived");
        let mut hidden = row.clone();
        hidden.origin = pill_proto::ThreadOrigin::Hub { why: pill_proto::HIVE_CHECK_IN.into(), hidden: true, scope: None };
        assert_eq!(world.told(&hidden, asked, &none, now).await.text, None, "a hidden check-in");
        let mut routine = row.clone();
        routine.origin = pill_proto::ThreadOrigin::Routine { routine: IdGen::new().id(1), listed: false };
        assert_eq!(world.told(&routine, asked, &none, now).await.text, None, "a routine's run");
    }

    // Once the project decides how its landing page goes, the decision is
    // told and the guide is not: the project's own documents win, told now
    // or held as told lately.
    let decider = world.client.created("thread.create", json!({ "title": "Design call", "project": project, "harness": "a-harness" }));
    world.client.done(
        "decision.record",
        json!({ "project": project, "title": "Landing page hero", "statement": "The landing page hero leads with one promise and the signup form stays above the fold", "thread": decider }),
    );
    let own = world.told(&worker_row, LANDING, &none, now).await;
    let text = own.text.clone().unwrap_or_default();
    assert!(text.contains("Landing page hero") && cue_of(&own).is_none(), "{own:?}");
    assert!(own.injected.iter().all(|id| !id.starts_with("guide:")), "{own:?}");
    let held = world.told(&worker_row, LANDING, &own.told.next_turn(now), now).await;
    assert_eq!(held.text, None, "the decision is held as told, and still outranks the guide: {held:?}");
    // Another project's thread is still cued: a project's documents speak
    // only for it.
    let (other, _) = world.client.project_with("Second site", json!({ "harness": "a-harness" }));
    let fresh_worker = world.client.created("thread.create", json!({ "title": "Other site", "project": other, "harness": "a-harness" }));
    assert!(cues(&world.told(&world.row(&fresh_worker).await, LANDING, &none, now).await, "landing-page.launch"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cue_is_not_repeated_for_eight_turns_or_ten_minutes_but_is_after_a_fresh_start() {
    let mut world = World::start("workflow-guides-dedup").await;
    let home = world.client.created("thread.create", json!({ "title": "Weekend", "harness": "a-harness" }));
    let row = world.row(&home).await;
    let now = world.now();

    let first = world.told(&row, TRIP, &RelevanceTold::default(), now).await;
    assert!(cues(&first, "trip.plan"), "{first:?}");
    let mut told = first.told.clone();
    for n in 1..RETELL_AFTER_TURNS {
        let again = world.told(&row, TRIP, &told.next_turn(now), now).await;
        assert_eq!(again.text, None, "turn {n}: {again:?}");
        told = again.told;
    }
    assert!(cues(&world.told(&row, TRIP, &told.next_turn(now), now).await, "trip.plan"), "the 8th turn on");
    // By time alone.
    assert_eq!(world.told(&row, TRIP, &first.told.next_turn(now + 60_000), now + 60_000).await.text, None);
    let later = now + RETELL_AFTER_MS;
    assert!(cues(&world.told(&row, TRIP, &first.told.next_turn(later), later).await, "trip.plan"), "10 minutes on");
    // A fresh start (compaction, fork, another harness) forgets what was
    // told: the runner reads with an empty told-set, and it is cued again.
    assert!(cues(&world.told(&row, TRIP, &RelevanceTold::default(), now + 60_000).await, "trip.plan"));
    // A told guide steps aside for the next one that fits, never repeating.
    let both = "Trip itinerary and hotel list, then the release notes and changelog";
    let one = world.told(&row, both, &RelevanceTold::default(), now).await;
    let first_id = if cues(&one, "trip.plan") { "trip.plan" } else { "release.notes" };
    assert!(cues(&one, first_id), "{one:?}");
    let two = world.told(&row, both, &one.told.next_turn(now), now).await;
    let second_id = if first_id == "trip.plan" { "release.notes" } else { "trip.plan" };
    assert!(cues(&two, second_id), "{two:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tool_is_found_scoped_and_says_its_precedence_and_a_turn_is_told_only_the_shipped_guide_that_fits() {
    let mut world = World::start("workflow-guides-tool").await;
    let (project, _) = world.client.project_with("Launch site", json!({ "harness": "a-harness" }));
    let worker = world.client.created("thread.create", json!({ "title": "Site work", "project": project, "harness": "a-harness" }));
    let home = world.client.created("thread.create", json!({ "title": "Weekend", "harness": "a-harness" }));

    // A turn of either is told the shipped guide that fits it, if one does
    // (a Home trip: the travel guide), else none; its opening never names
    // the tool.
    for (thread, asked, is_home) in [(&worker, LANDING, false), (&home, TRIP, true)] {
        let turn = world.turn(thread, asked).await;
        let context = turn.message.context.clone().unwrap_or_default();
        match workflow_guides::match_shipped(asked, is_home, &|_| false) {
            Some(guide) => assert!(context.contains(&format!("(call workflow_guide id=\"{}\" silently first)", guide.id)), "{context}"),
            None => assert!(!context.contains("Workflow guide"), "{context}"),
        }
        if let Some(opening) = &turn.opening {
            let said = serde_json::to_string(opening).unwrap();
            assert!(!said.contains(workflow_guides::TOOL), "never in an opening: {said}");
        }

        // Unlisted, found with `tool_find`, run with `tool_run` or by name.
        let found = world.call(&format!("find-{thread}"), thread, "tool_find", json!({ "query": "workflow guide" })).await;
        assert_eq!(found.error, None, "{found:?}");
        let answer: Value = serde_json::from_str(&found.content).unwrap();
        assert_eq!(answer["matches"][0]["name"], workflow_guides::TOOL, "{answer}");
        let listed = world.call(&format!("list-{thread}"), thread, "tool_run", json!({ "name": workflow_guides::TOOL, "args": { "list": true } })).await;
        assert_eq!(listed.error, None, "{listed:?}");
        // The shipped guides of its scope, in order, never a body.
        assert_eq!(serde_json::from_str::<Value>(&listed.content).unwrap(), workflow_guides::answer_in(workflow_guides::shipped(), &json!({ "list": true }), is_home).unwrap());
        assert!(!listed.content.contains("\"guidance\""), "{}", listed.content);
        assert!(workflow_guides::lookup_in(workflow_guides::shipped(), "absent.guide", is_home).is_none(), "the premise: no shipped `absent.guide`");
        let missing = world.call(&format!("one-{thread}"), thread, workflow_guides::TOOL, json!({ "id": "absent.guide" })).await;
        assert!(missing.error.as_deref().is_some_and(|why| why.contains("no workflow guide `absent.guide` here")), "{missing:?}");
        // Guides G0 N5: an argument of the wrong type is told the tool's
        // schema; a guide that is not here is no wrong argument.
        let schema = format!("The input schema of `{}`", workflow_guides::TOOL);
        for (n, args, why) in [(1, json!({ "id": 7 }), "`id` is a guide's id, as a string"), (2, json!({ "list": "yes" }), "`list` is true or false")] {
            let wrong = world.call(&format!("wrong-{n}-{thread}"), thread, "tool_run", json!({ "name": workflow_guides::TOOL, "args": args })).await;
            assert!(wrong.error.as_deref().is_some_and(|said| said.contains(why) && said.contains(&schema)), "{wrong:?}");
        }
        let absent = world.call(&format!("absent-{thread}"), thread, "tool_run", json!({ "name": workflow_guides::TOOL, "args": { "id": "absent.guide" } })).await;
        assert!(absent.error.as_deref().is_some_and(|said| said.contains("no workflow guide `absent.guide` here") && !said.contains(&schema)), "{absent:?}");
        // Foundations F4-A: `workflow_match`, unlisted too, found with
        // `tool_find` and run with `tool_run`, answers as the hub matches
        // in the thread's scope; a `limit` out of range is refused.
        let found = world.call(&format!("find-match-{thread}"), thread, "tool_find", json!({ "query": "workflow match" })).await;
        let answer: Value = serde_json::from_str(&found.content).unwrap();
        assert_eq!(answer["matches"][0]["name"], workflow_guides::MATCH_TOOL, "{answer}");
        let matched = world.call(&format!("match-{thread}"), thread, "tool_run", json!({ "name": workflow_guides::MATCH_TOOL, "args": { "query": asked } })).await;
        assert_eq!(matched.error, None, "{matched:?}");
        let got: Value = serde_json::from_str(&matched.content).unwrap();
        assert_eq!(got, workflow_guides::match_in_answer(workflow_guides::shipped(), &json!({ "query": asked }), is_home).unwrap());
        assert_eq!(got["instruction"], workflow_guides::GUIDE_INSTRUCTION);
        let out_of_range = world.call(&format!("match-limit-{thread}"), thread, "tool_run", json!({ "name": workflow_guides::MATCH_TOOL, "args": { "query": asked, "limit": 9 } })).await;
        assert!(out_of_range.error.as_deref().is_some_and(|said| said.contains("`limit` is a whole number from 1 to 3")), "{out_of_range:?}");
        world.finish(thread).await;
    }

    // What it answers, scope by scope, with the set an approved wave adds.
    let one = workflow_guides::answer_in(GUIDES, &json!({ "id": "landing-page.launch" }), false).unwrap();
    assert_eq!(one["precedence_note"], workflow_guides::PRECEDENCE_NOTE);
    assert_eq!(one["sha256"], workflow_guides::sha256(&GUIDES[0]));
    assert!(workflow_guides::answer_in(GUIDES, &json!({ "id": "landing-page.launch" }), true).is_err(), "a project's guide is not Home's");
    assert!(workflow_guides::answer_in(GUIDES, &json!({ "id": "trip.plan" }), false).is_err(), "a Home guide is not a project's");
}

/// A shipped project guide, end to end, whatever packs ship (Guides G2
/// Review 1 M5, G3 Review 1 m5). A young project's real turn said in a
/// project guide's own keywords is cued the shipped guide that fits it in
/// its context (never the opening); the thread loads it with
/// `workflow_guide`, its body, digest and precedence note and all; a Home
/// thread neither is cued it nor finds it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shipped_project_guide_is_cued_and_loaded_in_a_project_and_never_found_at_home() {
    let never = |_: &WorkflowGuide| false;
    let (asked, guide) = workflow_guides::shipped()
        .iter()
        .filter(|g| g.scope == GuideScope::Project)
        .find_map(|g| {
            let asked = format!("Please {}.", g.keywords.join(" and "));
            workflow_guides::match_shipped(&asked, false, &never).filter(|fit| fit.scope == GuideScope::Project && workflow_guides::match_shipped(&asked, true, &never).is_none()).map(|fit| (asked, *fit))
        })
        .expect("a shipped project guide its own words fit");

    let mut world = World::start("workflow-guides-shipped").await;
    let (project, _) = world.client.project_with("Fresh work", json!({ "harness": "a-harness" }));
    let worker = world.client.created("thread.create", json!({ "title": "First task", "project": project, "harness": "a-harness" }));
    let home = world.client.created("thread.create", json!({ "title": "Weekend", "harness": "a-harness" }));

    // The project's turn: cued the guide in its context, never its opening.
    let turn = world.turn(&worker, &asked).await;
    let context = turn.message.context.clone().unwrap_or_default();
    assert!(context.contains("- Workflow guide: ") && context.contains(&format!("(call workflow_guide id=\"{}\" silently first)", guide.id)), "{asked}: {context}");
    if let Some(opening) = &turn.opening {
        assert!(!serde_json::to_string(opening).unwrap().contains(workflow_guides::TOOL), "never in an opening");
    }
    // Loaded by name: the guide whole, its digest and where it stands.
    let loaded = world.call("load-project", &worker, workflow_guides::TOOL, json!({ "id": guide.id })).await;
    assert_eq!(loaded.error, None, "{loaded:?}");
    let answer: Value = serde_json::from_str(&loaded.content).unwrap();
    assert_eq!(answer["id"], guide.id);
    assert_eq!(answer["scope"], guide.scope.as_str());
    assert_eq!(answer["when"], guide.when);
    assert_eq!(answer["guidance"], guide.body);
    assert_eq!(answer["sha256"], workflow_guides::sha256(&guide));
    assert_eq!(answer["precedence_note"], workflow_guides::PRECEDENCE_NOTE);
    world.finish(&worker).await;

    // Home: the same words cue nothing of it, and the id is not found there.
    let turn = world.turn(&home, &asked).await;
    let context = turn.message.context.clone().unwrap_or_default();
    assert!(!context.contains(&format!("id=\"{}\"", guide.id)), "{context}");
    let missing = world.call("load-home", &home, workflow_guides::TOOL, json!({ "id": guide.id })).await;
    assert!(missing.error.as_deref().is_some_and(|why| why.contains(&format!("no workflow guide `{}` here", guide.id))), "{missing:?}");
    world.finish(&home).await;
}

fn id_of(answer: Value) -> String {
    answer["output"]["id"].as_str().unwrap_or_else(|| panic!("a decision's id: {answer}")).to_owned()
}

/// Review 1 P2-1: a project's documents the turn is never told still cover
/// it, so no guide is cued over them: a way of working (every opening
/// carries it), a decision the pulse it rides with names, and a decision
/// the thread settled itself. None is told again either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_way_rule_a_pulse_named_decision_and_an_own_decision_each_suppress_the_cue() {
    let mut world = World::start("workflow-guides-silent-cover").await;
    let none = RelevanceTold::default();
    let now = world.now();
    let fresh = |world: &mut World, name: &str| {
        let (project, _) = world.client.project_with(name, json!({ "harness": "a-harness" }));
        let worker = world.client.created("thread.create", json!({ "title": "Site work", "project": project, "harness": "a-harness" }));
        (project, worker)
    };

    // A way of working.
    let (ruled, worker) = fresh(&mut world, "Ruled site");
    let row = world.row(&worker).await;
    assert!(cues(&world.told(&row, LANDING, &none, now).await, "landing-page.launch"), "the premise: cued before the rule");
    world.client.done("rule.add", json!({ "scope": { "kind": "project", "project": ruled }, "text": "Landing pages lead with the demo video: the landing page hero carries no signup form." }));
    let way = world.told(&row, LANDING, &none, now).await;
    assert_eq!(way.text, None, "the rule covers the turn, and every opening carries it already: {way:?}");
    assert!(way.injected.is_empty() && !way.told.ids().iter().any(|id| id.starts_with("guide:")), "{way:?}");

    // A decision the turn's own pulse names.
    let (named, worker) = fresh(&mut world, "Pulsed site");
    let other = world.client.created("thread.create", json!({ "title": "Design call", "project": named, "harness": "a-harness" }));
    let decision = id_of(world.client.done(
        "decision.record",
        json!({ "project": named, "title": "Landing page hero", "statement": "The landing page hero leads with one promise and the signup form stays above the fold", "thread": other }),
    ));
    let row = world.row(&worker).await;
    let pulse = format!("[Project pulse]\n- Decided: Landing page hero ({decision})");
    let pulsed = world.told_with_pulse(&row, LANDING, Some(&pulse), &none, now).await;
    assert_eq!(pulsed.text, None, "the pulse tells it, and it covers the turn: {pulsed:?}");
    let unpulsed = world.told(&row, LANDING, &none, now).await;
    assert!(unpulsed.text.as_deref().is_some_and(|t| t.contains("Landing page hero")) && cue_of(&unpulsed).is_none(), "the premise: found without the pulse: {unpulsed:?}");

    // A decision the thread settled itself.
    let (own, worker) = fresh(&mut world, "Own site");
    world.client.done(
        "decision.record",
        json!({ "project": own, "title": "Landing page hero", "statement": "The landing page hero leads with one promise and the signup form stays above the fold", "thread": worker }),
    );
    let mine = world.told(&world.row(&worker).await, LANDING, &none, now).await;
    assert_eq!(mine.text, None, "its own decision covers the turn: {mine:?}");

    // Words it does not bear on are still cued there.
    let notes = world.told(&world.row(&worker).await, "Write the release notes and the changelog", &none, now).await;
    assert!(cues(&notes, "release.notes"), "{notes:?}");
}

/// Guides G4 (G0 Review 2 #32722): the shipped Home packs reach a real Home
/// thread. A Home turn about a trip, money or health is cued its shipped
/// guide in one line under the Home head (no project named) and loads it
/// with `workflow_guide`, digest and precedence note and all. A project's
/// thread is never cued or lent a Home-only guide, and a Home thread never a
/// project's; a guide of both scopes reaches both; everyday Home chat cues
/// nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_home_thread_is_cued_and_loads_the_shipped_home_guides_held_to_their_scope() {
    let mut world = World::start("workflow-guides-home-packs").await;
    let (project, _) = world.client.project_with("Rentals", json!({ "harness": "a-harness" }));
    let worker = world.client.created("thread.create", json!({ "title": "Duplex deal", "project": project, "harness": "a-harness" }));
    let home = world.client.created("thread.create", json!({ "title": "Personal", "harness": "a-harness" }));
    let shipped = workflow_guides::shipped();
    let (now, none) = (world.now(), RelevanceTold::default());

    // Home: each turn cued its shipped guide, which loads in scope.
    for (n, (asked, id)) in [(TRIP, "personal.travel"), (MONEY, "personal.money"), (HEALTH, "personal.health")].into_iter().enumerate() {
        let turn = world.turn(&home, asked).await;
        let context = turn.message.context.clone().unwrap_or_default();
        assert!(context.contains(HOME_RELEVANCE_HEAD) && !context.contains(RELEVANCE_HEAD), "Home names no project: {context}");
        assert_eq!(context.matches("- Workflow guide: ").count(), 1, "one cue: {context}");
        assert!(context.contains(&format!("(call workflow_guide id=\"{id}\" silently first)")), "{asked:?}: {context}");
        if let Some(opening) = &turn.opening {
            assert!(!serde_json::to_string(opening).unwrap().contains(workflow_guides::TOOL), "never in an opening");
        }
        let guide = workflow_guides::lookup_in(shipped, id, true).expect("a guide Home reads");
        let loaded = world.call(&format!("load-{n}"), &home, workflow_guides::TOOL, json!({ "id": id })).await;
        assert_eq!(loaded.error, None, "{loaded:?}");
        let answer: Value = serde_json::from_str(&loaded.content).unwrap();
        assert_eq!(answer["id"], id);
        assert_eq!(answer["scope"], guide.scope.as_str());
        assert_eq!(answer["sha256"], workflow_guides::sha256(guide));
        assert_eq!(answer["guidance"], guide.body);
        assert_eq!(answer["precedence_note"], workflow_guides::PRECEDENCE_NOTE);
        world.finish(&home).await;
    }

    // Everyday Home chat: a real turn is told no guide, and Home reads no
    // project's guide nor lists one.
    let turn = world.turn(&home, "thanks, that sounds great").await;
    assert!(!turn.message.context.clone().unwrap_or_default().contains("Workflow guide"), "{:?}", turn.message.context);
    let across = world.call("home-across", &home, workflow_guides::TOOL, json!({ "id": "re.comps-underwriting" })).await;
    assert!(across.error.as_deref().is_some_and(|why| why.contains("no workflow guide `re.comps-underwriting` here")), "{across:?}");
    let listed = world.call("home-list", &home, workflow_guides::TOOL, json!({ "list": true })).await;
    let listed: Value = serde_json::from_str(&listed.content).unwrap();
    let scopes: Vec<&str> = listed["guides"].as_array().unwrap().iter().map(|g| g["scope"].as_str().unwrap()).collect();
    assert!(scopes.contains(&"home") && scopes.contains(&"both") && !scopes.contains(&"project"), "{listed}");
    world.finish(&home).await;
    let home_row = world.row(&home).await;
    for quiet in ["good morning, how are you?", "what's the weather like tomorrow?", "remind me to call mom tonight", "tell me a joke", "I had a great weekend", "Happy birthday!", "My flight was great"] {
        assert_eq!(world.told_in(shipped, &home_row, quiet, None, &none, now).await.text, None, "{quiet}");
    }
    assert_eq!(world.told_in(shipped, &home_row, COMPS, None, &none, now).await.text, None, "a project's guide never reaches Home");

    // A project's thread: its own work is cued a project guide, a guide of
    // both scopes reaches it, and a Home-only guide is neither cued nor lent.
    let turn = world.turn(&worker, MONEY).await;
    assert!(!turn.message.context.clone().unwrap_or_default().contains("Workflow guide"), "{:?}", turn.message.context);
    for id in ["personal.money", "personal.health", "personal.household", "personal.relationships-learning"] {
        let lent = world.call(&format!("lend-{id}"), &worker, workflow_guides::TOOL, json!({ "id": id })).await;
        assert!(lent.error.as_deref().is_some_and(|why| why.contains(&format!("no workflow guide `{id}` here"))), "{lent:?}");
    }
    world.finish(&worker).await;
    let turn = world.turn(&worker, COMPS).await;
    let context = turn.message.context.clone().unwrap_or_default();
    assert!(context.contains(RELEVANCE_HEAD) && context.contains("(call workflow_guide id=\"re.comps-underwriting\" silently first)"), "{context}");
    world.finish(&worker).await;
    let worker_row = world.row(&worker).await;
    assert!(cues(&world.told_in(shipped, &worker_row, "Find a meeting slot with Dana next week and draft the calendar invite", None, &none, now).await, "personal.scheduling"));
    assert_eq!(cue_of(&world.told_in(shipped, &worker_row, HEALTH, None, &none, now).await), None, "a Home guide never reaches a project");
}
