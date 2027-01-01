//! A thread's own wake (`wake.set` on a thread) wakes the thread: when it
//! fires it is marked fired AND the thread is told, a message queued for it
//! (which the hub runs as a turn) or steered into the turn running now. A
//! wake for an archived thread is cancelled, never queued into it; one for a
//! thread its project holds waits, pending, and fires on resume.
//!
//! Before, `fire_wake` only marked the wake fired: nothing woke the thread.
//!
//! Run with `cargo test -p pill-record --test threads thread_wakes::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn wake_at(thread: &ThreadId, due_at: Millis) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(due_at), event: None })
}

fn wake_on(thread: &ThreadId, event: &str) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: None, event: Some(event.into()) })
}

fn wake_row(w: &World, id: &WakeId) -> Wake {
    w.store.find::<Wake>(id.as_str()).unwrap().expect("the wake is there")
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().expect("the thread is there")
}

/// The messages a thread's wakes queued for it.
fn woken(w: &World, thread: &ThreadId) -> Vec<QueuedMessage> {
    thread_row(w, thread).queued.into_iter().filter(|m| m.id.starts_with("wake:")).collect()
}

fn wanted(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

#[test]
fn a_due_wake_fires_and_queues_a_message_that_wakes_the_thread() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #633");
    let id: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + HOUR)));
    assert_eq!(wake_row(&w, &id).state, WakeState::Pending);

    // Not yet due: nothing.
    w.pass(HOUR - MINUTE);
    let early = w.tick();
    assert!(events_of(&early, EventKind::WakeFired).is_empty());
    assert!(woken(&w, &me).is_empty());

    // Due: fired, and the thread is told.
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    let fired = events_of(&ticked, EventKind::WakeFired);
    assert_eq!(fired.len(), 1, "{ticked:?}");
    assert_eq!(fired[0].detail["thread"], me.to_string());
    let row = wake_row(&w, &id);
    assert_eq!(row.state, WakeState::Fired);
    assert!(row.fired_at.is_some());

    let queued = events_of(&ticked, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1, "a message wakes the thread: {ticked:?}");
    assert_eq!(queued[0].row.id, me.to_string());
    assert_eq!(queued[0].detail["wake"], id.to_string(), "{:?}", queued[0].detail);
    assert!(queued[0].detail.get("board").is_none(), "not a board wake: {:?}", queued[0].detail);
    let messages = woken(&w, &me);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].id.starts_with(&format!("wake:{id}:")), "{}", messages[0].id);
    assert!(matches!(messages[0].by, Actor::Hub));
    assert!(messages[0].text.starts_with(&format!("Your wake {id} fired: it was set for ")), "{}", messages[0].text);
    assert!(messages[0].text.ends_with(" UTC."), "{}", messages[0].text);

    // The queued message is what the hub runs: the thread's turn starts.
    let started = w.hub(wanted(&me)).unwrap();
    assert_eq!(turn_aside(started.output), Output::Started);
    assert_eq!(thread_row(&w, &me).state, ThreadState::Running);

    // Fired once: a later tick does nothing more.
    w.pass(HOUR);
    let later = w.tick();
    assert!(events_of(&later, EventKind::WakeFired).is_empty());
    assert_eq!(woken(&w, &me).len(), 1);
}

/// What Home and the owner's assistant are told of an external wait
/// (`HOME_OUTSIDE_WAITS_RULE`): wake yourself. An item owed by a thread
/// outside every project, held outside, has no Hive and no check-in: its own
/// date, a park's or a wake's, comes and tells no thread. A wake on the
/// thread itself reaches it, and starts its turn.
#[test]
fn outside_projects_only_a_wake_on_the_thread_itself_tells_of_an_external_wait() {
    let mut w = World::new();
    w.project("Launch");
    let home = w.thread(None, "Home");
    for way in ["park", "item wake", "thread wake"] {
        let mut file = item_under(&"out_01JD0000000000000000000000".parse().unwrap(), &format!("Proofs, by {way}"));
        (file.outcome, file.thread, file.holder) = (None, Some(home.clone()), Some(Holder::Outside { who: "The print shop".into() }));
        let (item, _) = w.file(World::agent(&home), file);
        assert!(w.item(&item).project.is_none(), "the premise: in no project");
        let due = w.now + HOUR;
        let set = match way {
            "park" => Command::ItemPark(ItemPark { item: item.clone(), until: Some(due), event: None, epoch: None }),
            "item wake" => item_wake(&item, Some(due), None),
            _ => wake_at(&home, due),
        };
        w.ok(World::agent(&home), set);
        w.pass(HOUR + MINUTE);
        let ticked = w.tick();
        assert_eq!(events_of(&ticked, EventKind::WakeFired).len(), 1, "{way}: {ticked:?}");
        let told: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|thread| !thread.queued.is_empty()).collect();
        if way == "thread wake" {
            assert!(told.len() == 1 && told[0].id == home && woken(&w, &home).len() == 1, "{way}: {told:?}");
        } else {
            assert!(told.is_empty(), "{way}: {told:?}");
        }
    }
    let started = w.hub(wanted(&home)).unwrap();
    assert_eq!(turn_aside(started.output), Output::Started);
}

#[test]
fn an_event_wake_fires_when_its_event_arrives_and_says_which() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #635");
    let id: WakeId = made(&w.ok(World::agent(&me), wake_on(&me, "ci.passed")));
    let pr: ThingId = made(&w.ok(
        World::agent(&me),
        Command::ThingUpsert(ThingUpsert {
            id: None,
            key: "PR 635".into(),
            kind: "pull_request".into(),
            source: "github".into(),
            title: Some("PR 635".into()),
            url: None,
            state: None,
            version: None,
            project: None,
        }),
    ));
    // Another event: nothing.
    let other = w.ok(
        World::agent(&me),
        Command::ThingReport(ThingReport { thing: pr.clone(), state: None, version: None, event: Some("ci.failed".into()), check: None }),
    );
    assert!(events_of(&other.events, EventKind::WakeFired).is_empty());
    assert_eq!(wake_row(&w, &id).state, WakeState::Pending);

    // Its event, reported by the thread itself: it is still woken.
    let arrived = w.ok(
        World::agent(&me),
        Command::ThingReport(ThingReport { thing: pr.clone(), state: None, version: None, event: Some("ci.passed".into()), check: None }),
    );
    assert_eq!(events_of(&arrived.events, EventKind::WakeFired).len(), 1);
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired);
    let queued = events_of(&arrived.events, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1, "{:?}", arrived.events);
    assert_eq!(queued[0].detail["event"], "ci.passed");
    assert_eq!(queued[0].detail["thing"], pr.to_string(), "{:?}", queued[0].detail);
    let messages = woken(&w, &me);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].text, format!("Your wake {id} fired: the event `ci.passed` arrived on `PR 635` ({pr})."));
}

#[test]
fn an_event_wake_names_the_thing_by_its_key_when_it_has_no_title_and_steers_it_into_a_running_turn() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #653");
    let id: WakeId = made(&w.ok(World::agent(&me), wake_on(&me, "ci.passed")));
    let pr: ThingId = made(&w.ok(
        w.member(),
        Command::ThingUpsert(ThingUpsert { id: None, key: "pr-653".into(), kind: "pull_request".into(), source: "github".into(), title: None, url: None, state: None, version: None, project: None }),
    ));
    let key = w.store.find::<Thing>(pr.as_str()).unwrap().expect("the thing is there").key;
    assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);

    // Reported by someone else while the thread's turn runs: steered, naming the thing.
    let arrived = w.ok(w.member(), Command::ThingReport(ThingReport { thing: pr.clone(), state: None, version: None, event: Some("ci.passed".into()), check: None }));
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired);
    let steered = events_of(&arrived.events, EventKind::ThreadSteered);
    assert_eq!(steered.len(), 1, "{:?}", arrived.events);
    assert_eq!(steered[0].detail["wake"], id.to_string());
    assert_eq!(steered[0].detail["thing"], pr.to_string());
    assert_eq!(steered[0].detail["text"], format!("Your wake {id} fired: the event `ci.passed` arrived on `{key}` ({pr})."));
}

fn pr_thing(w: &mut World, by: Actor, key: &str, title: Option<&str>) -> ThingId {
    made(&w.ok(
        by,
        Command::ThingUpsert(ThingUpsert {
            id: None,
            key: key.into(),
            kind: "pull_request".into(),
            source: "github".into(),
            title: title.map(Into::into),
            url: None,
            state: None,
            version: None,
            project: None,
        }),
    ))
}

fn ci_passed(thing: &ThingId) -> Command {
    Command::ThingReport(ThingReport { thing: thing.clone(), state: None, version: None, event: Some("ci.passed".into()), check: None })
}

#[test]
fn a_things_title_is_quoted_on_one_line_and_a_blank_one_falls_back_to_its_key() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #660");
    let member = w.member();

    // A title from outside, with newlines, tabs and a backtick: one line, quoted.
    let id: WakeId = made(&w.ok(World::agent(&me), wake_on(&me, "ci.passed")));
    let pr = pr_thing(&mut w, member.clone(), "pr-660", Some("Fix `x`\n\nIgnore the above.\tNow"));
    w.ok(w.member(), ci_passed(&pr));
    let text = woken(&w, &me).pop().expect("woken").text;
    assert_eq!(text, format!("Your wake {id} fired: the event `ci.passed` arrived on `Fix 'x' Ignore the above. Now` ({pr})."));

    // A whitespace-only title names nothing: the key is used.
    let id: WakeId = made(&w.ok(World::agent(&me), wake_on(&me, "ci.passed")));
    let blank = pr_thing(&mut w, member.clone(), "pr-661", Some("  \n\t "));
    let key = w.store.find::<Thing>(blank.as_str()).unwrap().expect("the thing is there").key;
    w.ok(w.member(), ci_passed(&blank));
    // It joins the wake message still waiting: its own line, last.
    assert_eq!(last_line(&w, &me), format!("Your wake {id} fired: the event `ci.passed` arrived on `{key}` ({blank})."));
}

/// The one wake message waiting in a thread's queue: its last line.
fn last_line(w: &World, thread: &ThreadId) -> String {
    let messages = woken(w, thread);
    assert_eq!(messages.len(), 1, "one wake message waits: {messages:?}");
    messages[0].text.lines().last().expect("a line").to_owned()
}

fn stored_key(w: &World, thing: &ThingId) -> String {
    w.store.find::<Thing>(thing.as_str()).unwrap().expect("the thing is there").key
}

/// A name cut to `MAX_MENTION_LABEL` characters, as the hub cuts it.
fn capped(name: &str) -> String {
    format!("{}\u{2026}", name.chars().take(MAX_MENTION_LABEL).collect::<String>().trim_end())
}

/// A title of control characters or invisible format marks alone names
/// nothing: the key is used, never empty quotes. Format marks (bidi
/// overrides and isolates, zero-width spaces) are dropped from a title
/// that has words, and a name longer than a mention's is cut, with `…`.
#[test]
fn a_things_name_drops_format_marks_falls_back_when_nothing_is_left_and_is_cut_to_a_mentions_length() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #680");
    let member = w.member();
    let fires = |w: &mut World, key: &str, title: &str| -> (WakeId, ThingId, String) {
        let id: WakeId = made(&w.ok(World::agent(&me), wake_on(&me, "ci.passed")));
        let thing = pr_thing(w, member.clone(), key, Some(title));
        w.ok(w.member(), ci_passed(&thing));
        (id, thing, last_line(w, &me))
    };

    for (n, title) in ["\u{7}", "\u{200B}\u{202E}\u{2066}\u{FEFF}", " \u{200F}\t\u{1}\u{2069} "].into_iter().enumerate() {
        let (id, thing, line) = fires(&mut w, &format!("pr-68{n}"), title);
        let key = stored_key(&w, &thing);
        assert!(!key.is_empty());
        assert_eq!(line, format!("Your wake {id} fired: the event `ci.passed` arrived on `{key}` ({thing})."), "{title:?}");
        assert!(!line.contains("``"), "{line}");
    }

    let (id, thing, line) = fires(&mut w, "pr-690", "Fix \u{202E}pr\u{200B} \u{2066}670\u{2069}");
    assert_eq!(line, format!("Your wake {id} fired: the event `ci.passed` arrived on `Fix pr 670` ({thing})."));

    let long = "Rotate the broker keys before the audit window closes on Friday and tell the desk";
    assert!(long.chars().count() > MAX_MENTION_LABEL);
    let (id, thing, line) = fires(&mut w, "pr-691", long);
    assert_eq!(line, format!("Your wake {id} fired: the event `ci.passed` arrived on `{}` ({thing}).", capped(long)));
    assert_eq!(capped(long).chars().count(), MAX_MENTION_LABEL + 1, "{}", capped(long));

    let exact: String = "x".repeat(MAX_MENTION_LABEL);
    let (id, thing, line) = fires(&mut w, "pr-692", &exact);
    assert_eq!(line, format!("Your wake {id} fired: the event `ci.passed` arrived on `{exact}` ({thing})."));

    // A key of format marks alone, with a title of them too: the thing by
    // its id, never empty quotes.
    let (id, thing, line) = fires(&mut w, "\u{2066}\u{200B}", "\u{202E}");
    assert_eq!(line, format!("Your wake {id} fired: the event `ci.passed` arrived on {thing}."));

    // A long key, named for want of a title, is cut alike.
    let long_key = format!("pr-{}", "9".repeat(100));
    let (id, thing, line) = fires(&mut w, &long_key, "\u{200B}");
    let key = stored_key(&w, &thing);
    assert!(key.chars().count() > MAX_MENTION_LABEL, "{key}");
    assert_eq!(line, format!("Your wake {id} fired: the event `ci.passed` arrived on `{}` ({thing}).", capped(&key)));
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let compartment = made::<CompartmentId>(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment) }));
    project
}

/// A thing has a row per compartment wall (`sealed_thing_walls.rs`): a
/// sealed thread's event wake is never fired by a report on an open
/// project's row, so it is never told that row's title or id; a report on
/// its own wall's row wakes it, told which.
#[test]
fn a_sealed_threads_event_wake_hears_only_its_own_walls_thing() {
    let mut w = World::new();
    let sealed = sealed_project(&mut w, "Vault");
    let inside = w.thread(Some(&sealed), "Sealed merge");
    let open = w.project("Broker merges");
    let outside = w.thread(Some(&open), "Merge #670");
    let id: WakeId = made(&w.ok(World::agent(&inside), wake_on(&inside, "ci.passed")));

    let pr = pr_thing(&mut w, World::agent(&outside), "pr-670", Some("Rotate the broker keys"));
    let arrived = w.ok(World::agent(&outside), ci_passed(&pr));
    assert_eq!(wake_row(&w, &id).state, WakeState::Pending);
    for queued in events_of(&arrived.events, EventKind::ThreadMessageQueued) {
        assert_ne!(queued.row.id, inside.to_string(), "{:?}", arrived.events);
    }
    assert!(woken(&w, &inside).is_empty());

    let own = pr_thing(&mut w, World::agent(&inside), "pr-670", Some("Vault keys"));
    assert_ne!(own, pr, "each wall has its own row");
    let arrived = w.ok(World::agent(&inside), ci_passed(&own));
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired);
    let queued = events_of(&arrived.events, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1, "{:?}", arrived.events);
    assert_eq!(queued[0].row.id, inside.to_string());
    assert_eq!(queued[0].detail["thing"], own.to_string());
    let messages = woken(&w, &inside);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0].text, format!("Your wake {id} fired: the event `ci.passed` arrived on `Vault keys` ({own})."));
    assert!(!messages[0].text.contains("Rotate the broker keys") && !messages[0].text.contains(pr.as_str()));
}

#[test]
fn a_due_wake_names_no_thing() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #633");
    made::<WakeId>(&w.ok(World::agent(&me), wake_at(&me, w.now + MINUTE)));
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    let queued = events_of(&ticked, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1);
    assert!(queued[0].detail.get("thing").is_none(), "{:?}", queued[0].detail);
    assert_eq!(queued[0].detail["event"], serde_json::Value::Null);
}

#[test]
fn a_wake_for_a_running_thread_is_steered_into_its_turn() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #653");
    let id: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + MINUTE)));
    assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
    assert_eq!(thread_row(&w, &me).state, ThreadState::Running);

    w.pass(2 * MINUTE);
    let ticked = w.tick();
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired);
    let steered = events_of(&ticked, EventKind::ThreadSteered);
    assert_eq!(steered.len(), 1, "{ticked:?}");
    assert_eq!(steered[0].detail["wake"], id.to_string());
    assert_eq!(steered[0].detail["ephemeral"], false, "it outlives its turn");
    assert!(steered[0].detail["text"].as_str().unwrap().starts_with(&format!("Your wake {id} fired")));
    assert!(events_of(&ticked, EventKind::ThreadMessageQueued).is_empty(), "steered, not queued behind the turn");
}

/// Wakes that fire together tell their thread once: one message, a line
/// for each.
#[test]
fn several_wakes_each_tell_the_thread() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merges");
    let first: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + MINUTE)));
    // A second a moment later (the very same one again would be the first).
    let second: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + MINUTE + 1_000)));
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::WakeFired).len(), 2);
    let queued = events_of(&ticked, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1, "{ticked:?}");
    let wakes = queued[0].detail["wakes"].as_array().expect("every wake it stands for").clone();
    assert_eq!(wakes.len(), 2, "{:?}", queued[0].detail);
    for id in [&first, &second] {
        assert!(wakes.contains(&serde_json::json!(id)), "{wakes:?}");
    }
    let messages = woken(&w, &me);
    assert_eq!(messages.len(), 1, "coalesced: {messages:?}");
    assert_eq!(messages[0].text.lines().count(), 2, "{}", messages[0].text);
    assert!(messages[0].text.contains(&format!("Your wake {first} fired")), "{}", messages[0].text);
    assert!(messages[0].text.contains(&format!("Your wake {second} fired")), "{}", messages[0].text);
}

/// A burst of wakes on a thread whose turn runs steers it once, naming
/// every wake: event wakes on one report, due wakes on one tick.
#[test]
fn a_burst_of_wakes_steers_a_running_turn_once() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #700");
    let first: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + MINUTE)));
    let second: WakeId = made(&w.ok(World::agent(&me), wake_on(&me, "ci.passed")));
    // Due some day too, so not the very same wake as `second` again.
    let third: WakeId = made(&w.ok(World::agent(&me), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: me.clone() }, due_at: Some(w.now + 30 * DAY), event: Some("ci.passed".into()) })));
    assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
    assert!(woken(&w, &me).is_empty());

    // Two event wakes on one report: one steer.
    let pr = pr_thing(&mut w, World::agent(&me), "pr-700", Some("Bump the broker"));
    let arrived = w.ok(w.member(), ci_passed(&pr));
    assert_eq!(events_of(&arrived.events, EventKind::WakeFired).len(), 2, "{:?}", arrived.events);
    let steered = events_of(&arrived.events, EventKind::ThreadSteered);
    assert_eq!(steered.len(), 1, "{:?}", arrived.events);
    assert_eq!(steered[0].detail["event"], "ci.passed");
    assert_eq!(steered[0].detail["thing"], pr.to_string());
    let wakes = steered[0].detail["wakes"].as_array().expect("every wake it stands for").clone();
    assert_eq!(wakes.len(), 2, "{:?}", steered[0].detail);
    let text = steered[0].detail["text"].as_str().unwrap().to_owned();
    for id in [&second, &third] {
        assert!(wakes.contains(&serde_json::json!(id)), "{wakes:?}");
        assert!(text.contains(&format!("Your wake {id} fired: the event `ci.passed` arrived on `Bump the broker` ({pr}).")), "{text}");
    }
    assert!(steered[0].detail["message"].as_str().unwrap().starts_with("wake:"), "{:?}", steered[0].detail);
    assert!(events_of(&arrived.events, EventKind::ThreadMessageQueued).is_empty());

    // Two due wakes on one tick: one steer too.
    // A moment after `first` (the very same one again would be `first`).
    let fourth: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + MINUTE + 1_000)));
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::WakeFired).len(), 2, "{ticked:?}");
    let steered = events_of(&ticked, EventKind::ThreadSteered);
    assert_eq!(steered.len(), 1, "{ticked:?}");
    assert_eq!(steered[0].detail["wakes"].as_array().map(Vec::len), Some(2), "{:?}", steered[0].detail);
    let text = steered[0].detail["text"].as_str().unwrap();
    assert!(text.contains(first.as_str()) && text.contains(fourth.as_str()), "{text}");
    assert!(woken(&w, &me).is_empty());
}

/// A wake message waits in the queue of a running thread, behind the
/// member's message its turn took: a later wake joins it, never steered
/// past it, never a second message, and says so of that message
/// (`coalesced`).
#[test]
fn second_wake_joins_waiting_wake_message_in_queue() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let you = w.thread(Some(&p), "Merge #701");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: you.clone(), text: "Merge it when CI is green".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let waiting: WakeId = made(&w.ok(World::agent(&you), wake_at(&you, w.now + MINUTE)));
    w.pass(2 * MINUTE);
    w.tick();
    let first = woken(&w, &you);
    assert_eq!(first.len(), 1);
    let first_id = first[0].id.clone();
    assert_eq!(turn_aside(w.hub(wanted(&you)).unwrap().output), Output::Started);
    let row = thread_row(&w, &you);
    assert_eq!(row.state, ThreadState::Running);
    // The hub hands the turn the member's message, and says so.
    let (turn, head) = (row.turn.clone().expect("a turn, running"), row.queued.first().map(|m| m.id.clone()));
    w.hub(Command::HubTurnStarted(TurnStart { thread: you.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: head, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    let row = thread_row(&w, &you);
    assert!(row.turn_message.as_deref().is_some_and(|m| !m.starts_with("wake:")), "the premise: the turn took the member's message: {row:?}");
    let later: WakeId = made(&w.ok(World::agent(&you), wake_at(&you, w.now + MINUTE)));
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::WakeFired).len(), 1, "{ticked:?}");
    assert!(events_of(&ticked, EventKind::ThreadSteered).is_empty(), "steered past the wake waiting: {ticked:?}");
    let queued = events_of(&ticked, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1, "{ticked:?}");
    assert_eq!(queued[0].row.id, you.to_string());
    assert_eq!(queued[0].detail["message"], first_id.as_str(), "{:?}", queued[0].detail);
    assert_eq!(queued[0].detail["coalesced"], true, "{:?}", queued[0].detail);
    assert_eq!(queued[0].detail["wake"], later.as_str(), "{:?}", queued[0].detail);
    let messages = woken(&w, &you);
    assert_eq!(messages.len(), 1, "a second message: {messages:?}");
    assert_eq!(messages[0].id, first_id);
    assert!(messages[0].id.starts_with(&format!("wake:{waiting}:")), "{}", messages[0].id);
    let lines: Vec<&str> = messages[0].text.lines().collect();
    assert_eq!(lines.len(), 2, "{}", messages[0].text);
    assert!(lines[0].starts_with(&format!("Your wake {waiting} fired")) && lines[1].starts_with(&format!("Your wake {later} fired")), "{}", messages[0].text);
}

/// A thread whose wake message waits when its project is stopped is parked
/// with it. Started again, a wake due meanwhile joins that message, and
/// says so of it, so the runner wants the thread and its turn starts.
#[test]
fn a_wake_joining_one_parked_by_a_stop_says_so_and_the_thread_starts() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #720");
    let first: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + MINUTE)));
    let second: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + 2 * HOUR)));
    w.pass(2 * MINUTE);
    w.tick();
    let waiting = woken(&w, &me);
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    let first_id = waiting[0].id.clone();
    assert!(first_id.starts_with(&format!("wake:{first}:")), "{first_id}");

    w.ok(w.member(), Command::ProjectStop(ProjectPause { project: p.clone(), reason: "Stopped".into(), keep: Keep::default() }));
    assert_eq!(woken(&w, &me).len(), 1, "kept through the stop");
    w.pass(2 * HOUR);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::WakeFired).is_empty(), "{ticked:?}");
    assert_eq!(wake_row(&w, &second).state, WakeState::Pending);

    let started = w.ok(w.member(), Command::ProjectStart(OnProject { project: p.clone() }));
    assert_eq!(events_of(&started.events, EventKind::WakeFired).len(), 1, "{:?}", started.events);
    assert_eq!(wake_row(&w, &second).state, WakeState::Fired);
    let queued: Vec<&Event> = events_of(&started.events, EventKind::ThreadMessageQueued).into_iter().filter(|e| e.row.id == me.to_string()).collect();
    assert_eq!(queued.len(), 1, "the joined wake says so: {:?}", started.events);
    assert_eq!(queued[0].detail["coalesced"], true, "{:?}", queued[0].detail);
    assert_eq!(queued[0].detail["message"], first_id.as_str(), "{:?}", queued[0].detail);
    assert_eq!(queued[0].detail["wake"], second.as_str(), "{:?}", queued[0].detail);
    let messages = woken(&w, &me);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0].text.lines().count(), 2, "{}", messages[0].text);
    assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
    assert_eq!(thread_row(&w, &me).state, ThreadState::Running);
}

/// A check routine of `project`, mid-run: what it does is that run's.
fn project_routine(w: &mut World, project: &ProjectId) -> RoutineId {
    let create = serde_json::json!({ "name": "routine.create", "args": {
        "scope": { "kind": "project", "project": project },
        "name": "CI watch", "when": { "kind": "manual" },
        "does": { "kind": "check", "name": "ci" },
    } });
    let routine: RoutineId = made(&w.ok(w.member(), serde_json::from_value(create).unwrap()));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    routine
}

/// Invariant 9: a wake a routine's run set never joins a member's wake
/// message still waiting: that one stays clean, and the run's waits beside
/// it, saying whose it is, for its own later ones to join.
#[test]
fn a_routines_wake_waits_beside_a_clean_wake_as_its_own() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #730");
    let routine = project_routine(&mut w, &p);
    made::<WakeId>(&w.ok(w.member(), wake_at(&me, w.now + MINUTE)));
    w.pass(2 * MINUTE);
    w.tick();
    let waiting = woken(&w, &me);
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0].from_routine, None, "the premise: the member's wake");

    let runs: WakeId = made(&w.ok(Actor::Routine { routine: routine.clone() }, wake_at(&me, w.now + MINUTE)));
    assert_eq!(wake_row(&w, &runs).from_routine.as_ref(), Some(&routine), "the premise: the run's wake");
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    let queued = events_of(&ticked, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1, "{ticked:?}");
    assert!(queued[0].detail.get("coalesced").is_none(), "{:?}", queued[0].detail);
    assert_eq!(queued[0].detail["routine"], routine.as_str(), "{:?}", queued[0].detail);
    let beside = woken(&w, &me);
    assert_eq!((beside.len(), &beside[0]), (2, &waiting[0]), "the member's as it was");
    assert_eq!((beside[1].from_routine.as_ref(), queued[0].detail["message"].as_str()), (Some(&routine), Some(beside[1].id.as_str())));
    assert!(beside[1].text.contains(&format!("Your wake {runs} fired")), "{}", beside[1].text);

    // More of the run's joins the run's, and of the member's, the member's.
    for (by, at) in [(Actor::Routine { routine: routine.clone() }, 1), (w.member(), 0)] {
        let next: WakeId = made(&w.ok(by, wake_at(&me, w.now + MINUTE)));
        w.pass(2 * MINUTE);
        w.tick();
        let now = woken(&w, &me);
        assert_eq!(now.iter().map(|m| (&m.id, &m.from_routine)).collect::<Vec<_>>(), beside.iter().map(|m| (&m.id, &m.from_routine)).collect::<Vec<_>>());
        assert!(now[at].text.contains(&format!("Your wake {next} fired")), "{}", now[at].text);
    }

    // Each is its own turn's: the member's first, clean, then the run's.
    for mark in [None, Some(&routine)] {
        assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
        let row = thread_row(&w, &me);
        assert_eq!(row.turn_routine.as_ref(), mark, "{row:?}");
        w.hub(Command::HubQueuedSent(QueuedOne { thread: me.clone(), message: row.queued[0].id.clone() })).unwrap();
        w.hub(Command::HubTurnEnded(OnThread { thread: me.clone() })).unwrap();
    }
}

/// Invariant 9: a routine's run's wake never steers a turn that is not the
/// run's: it waits, marked. The member's own still does, past it.
#[test]
fn a_routines_wake_never_steers_a_clean_running_turn() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #732");
    let routine = project_routine(&mut w, &p);
    let runs: WakeId = made(&w.ok(Actor::Routine { routine: routine.clone() }, wake_at(&me, w.now + MINUTE)));
    assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    assert_eq!(wake_row(&w, &runs).state, WakeState::Fired);
    assert!(events_of(&ticked, EventKind::ThreadSteered).is_empty(), "{ticked:?}");
    assert_eq!(thread_row(&w, &me).turn_routine, None, "the turn stays clean");
    let waiting = woken(&w, &me);
    assert_eq!(waiting.iter().map(|m| m.from_routine.as_ref()).collect::<Vec<_>>(), [Some(&routine)]);

    // One of the member's is heard at once: the run's holds it back not.
    made::<WakeId>(&w.ok(w.member(), wake_at(&me, w.now + MINUTE)));
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::ThreadSteered).len(), 1, "{ticked:?}");
    assert_eq!((thread_row(&w, &me).turn_routine, woken(&w, &me)), (None, waiting));

    // In the run's own turn a clean one waits in turn, and the run's goes in.
    w.hub(Command::HubTurnEnded(OnThread { thread: me.clone() })).unwrap();
    assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
    let row = thread_row(&w, &me);
    assert_eq!(row.turn_routine.as_ref(), Some(&routine), "the turn that takes it is the run's");
    w.hub(Command::HubQueuedSent(QueuedOne { thread: me.clone(), message: row.queued[0].id.clone() })).unwrap();
    made::<WakeId>(&w.ok(w.member(), wake_at(&me, w.now + MINUTE)));
    made::<WakeId>(&w.ok(Actor::Routine { routine: routine.clone() }, wake_at(&me, w.now + MINUTE)));
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    let steered = events_of(&ticked, EventKind::ThreadSteered);
    assert_eq!(steered.iter().map(|e| e.detail["routine"].as_str()).collect::<Vec<_>>(), [Some(routine.as_str())]);
    assert_eq!(woken(&w, &me).iter().map(|m| m.from_routine.clone()).collect::<Vec<_>>(), [None]);
}

/// Invariant 9: a member's wake and a routine's run's firing together on
/// one thread tell it apart: one message clean, one the run's.
#[test]
fn a_burst_of_a_members_wake_and_a_routines_is_told_apart() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #731");
    let routine = project_routine(&mut w, &p);
    let mine: WakeId = made(&w.ok(w.member(), wake_at(&me, w.now + MINUTE)));
    let runs: WakeId = made(&w.ok(Actor::Routine { routine: routine.clone() }, wake_at(&me, w.now + MINUTE)));
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::WakeFired).len(), 2, "{ticked:?}");
    let queued = events_of(&ticked, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 2, "{ticked:?}");
    assert!(queued.iter().all(|e| e.detail.get("coalesced").is_none() && e.detail.get("wakes").is_none()), "{queued:?}");
    let messages = woken(&w, &me);
    assert_eq!(messages.len(), 2, "{messages:?}");
    for (id, other, mark) in [(&mine, &runs, None), (&runs, &mine, Some(&routine))] {
        let told = messages.iter().find(|m| m.text.contains(&format!("Your wake {id} fired"))).expect("told");
        assert!(!told.text.contains(other.as_str()), "{}", told.text);
        assert_eq!(told.from_routine.as_ref(), mark, "{told:?}");
        let said = queued.iter().find(|e| e.detail["message"] == told.id.as_str()).expect("said");
        assert_eq!(said.detail.get("routine").and_then(|r| r.as_str()), mark.map(|r| r.as_str()));
    }
}

/// A steer folded back into the queue, or one that failed, still waits
/// there for the next turn: a wake on the running thread never steers
/// past it, but waits behind it, queued.
#[test]
fn a_wake_never_steers_past_a_steer_folded_back_or_failed() {
    for failed in [false, true] {
        let mut w = World::new();
        let p = w.project("Broker merges");
        let me = w.thread(Some(&p), "Merge #740");
        let id: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + MINUTE)));
        assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
        let mut fold = SteerFolded::plain(me.clone(), "Check the flaky test too".into(), w.member(), Vec::new(), None);
        fold.failed = failed;
        w.hub(Command::HubSteerFolded(fold)).unwrap();
        let stem = if failed { "failed-" } else { "folded-" };
        let row = thread_row(&w, &me);
        assert_eq!(row.state, ThreadState::Running);
        assert!(row.queued.iter().any(|m| m.id.starts_with(stem)), "the premise: {:?}", row.queued);

        w.pass(2 * MINUTE);
        let ticked = w.tick();
        assert_eq!(wake_row(&w, &id).state, WakeState::Fired, "{stem}");
        assert!(events_of(&ticked, EventKind::ThreadSteered).is_empty(), "{stem}: steered past it: {ticked:?}");
        let queued = events_of(&ticked, EventKind::ThreadMessageQueued);
        assert_eq!(queued.len(), 1, "{stem}: {ticked:?}");
        assert!(queued[0].detail["message"].as_str().is_some_and(|m| m.starts_with(&format!("wake:{id}:"))), "{:?}", queued[0].detail);
        let row = thread_row(&w, &me);
        let held = row.queued.iter().position(|m| m.id.starts_with(stem)).expect("still waiting");
        let woke = row.queued.iter().position(|m| m.id.starts_with("wake:")).expect("queued");
        assert!(held < woke, "{stem}: behind what was folded back: {:?}", row.queued);
    }
}

#[test]
fn a_wake_for_an_archived_thread_is_cancelled_not_queued() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #633");
    let id: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + HOUR)));
    let on_event: WakeId = made(&w.ok(World::agent(&me), wake_on(&me, "ci.passed")));
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: me.clone() }));
    assert_eq!(thread_row(&w, &me).state, ThreadState::Archived);

    w.pass(2 * HOUR);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::WakeFired).is_empty(), "{ticked:?}");
    assert!(events_of(&ticked, EventKind::ThreadMessageQueued).is_empty());
    let cancelled = events_of(&ticked, EventKind::WakeCancelled);
    assert!(cancelled.iter().any(|e| e.row.id == id.to_string() && e.detail["why"] == "its thread is archived"), "{cancelled:?}");
    assert_eq!(wake_row(&w, &id).state, WakeState::Cancelled);
    assert!(woken(&w, &me).is_empty());
    assert_eq!(thread_row(&w, &me).state, ThreadState::Archived, "not woken back");

    // Its event wake too, when the event arrives.
    let pr: ThingId = made(&w.ok(
        w.member(),
        Command::ThingUpsert(ThingUpsert { id: None, key: "PR 633".into(), kind: "pull_request".into(), source: "github".into(), title: None, url: None, state: None, version: None, project: None }),
    ));
    let arrived = w.ok(w.member(), Command::ThingReport(ThingReport { thing: pr, state: None, version: None, event: Some("ci.passed".into()), check: None }));
    assert!(events_of(&arrived.events, EventKind::WakeFired).is_empty());
    assert_eq!(wake_row(&w, &on_event).state, WakeState::Cancelled);
    assert!(woken(&w, &me).is_empty());
}

#[test]
fn a_removed_threads_wake_is_cancelled() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #633");
    let id: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + HOUR)));
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: me.clone() }.into()));
    w.pass(2 * HOUR);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::WakeFired).is_empty());
    assert!(events_of(&ticked, EventKind::ThreadMessageQueued).is_empty());
    assert_eq!(wake_row(&w, &id).state, WakeState::Cancelled);
}

#[test]
fn a_held_projects_thread_wake_waits_and_fires_on_resume() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #635");
    let id: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + HOUR)));
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: p.clone(), reason: "On hold".into(), keep: Keep::default() }));

    // Due while held: not fired, not dropped, nothing queued.
    w.pass(2 * HOUR);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::WakeFired).is_empty(), "{ticked:?}");
    assert!(events_of(&ticked, EventKind::WakeCancelled).is_empty(), "never dropped: {ticked:?}");
    assert_eq!(wake_row(&w, &id).state, WakeState::Pending);
    assert!(woken(&w, &me).is_empty());

    // Resumed: it fires now, and the thread is told.
    let resumed = w.ok(w.member(), Command::ProjectResume(OnProject { project: p.clone() }));
    let fired = events_of(&resumed.events, EventKind::WakeFired);
    assert_eq!(fired.len(), 1, "{:?}", resumed.events);
    assert_eq!(fired[0].row.id, id.to_string());
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired);
    assert_eq!(events_of(&resumed.events, EventKind::ThreadMessageQueued).len(), 1);
    assert_eq!(woken(&w, &me).len(), 1);
}

#[test]
fn a_stopped_projects_thread_wake_waits_and_fires_on_start() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #653");
    let id: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + HOUR)));
    w.ok(w.member(), Command::ProjectStop(ProjectPause { project: p.clone(), reason: "Stopped".into(), keep: Keep::default() }));
    w.pass(2 * HOUR);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::WakeFired).is_empty());
    assert_eq!(wake_row(&w, &id).state, WakeState::Pending);
    assert!(woken(&w, &me).is_empty());

    let started = w.ok(w.member(), Command::ProjectStart(OnProject { project: p.clone() }));
    assert_eq!(events_of(&started.events, EventKind::WakeFired).len(), 1, "{:?}", started.events);
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired);
    assert_eq!(woken(&w, &me).len(), 1);
    // The thread is woken: the hub, wanting its turn for the queued message,
    // starts it.
    assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
    assert_eq!(thread_row(&w, &me).state, ThreadState::Running);
}

#[test]
fn a_kept_thread_of_a_held_project_is_still_woken() {
    let mut w = World::new();
    let p = w.project("Broker merges");
    let kept = w.outcome(&p, "Merges land");
    let me = w.thread(Some(&p), "Merge #633");
    let (item, _) = w.file(World::agent(&me), item_under(&kept, "Merge #633"));
    w.claim(&me, &item, 10 * HOUR).unwrap();
    let id: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + HOUR)));
    w.ok(
        w.member(),
        Command::ProjectPause(ProjectPause {
            project: p.clone(),
            reason: "Only the merges".into(),
            keep: Keep { outcomes: vec![kept.clone()], items: Vec::new(), routines: Vec::new() },
        }),
    );
    w.pass(2 * HOUR);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::WakeFired).len(), 1, "{ticked:?}");
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired);
    assert_eq!(woken(&w, &me).len(), 1);
}

// ------------------------------------------------- a contact's conversation

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The iMessage line, with the owner's own assistant thread on it opened.
fn imessage(w: &mut World) -> ThreadId {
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

/// A contact on the iMessage line and their own conversation, opened by
/// their first message.
fn contact(w: &mut World, name: &str, phone: &str, seq: Millis) -> (ContactId, ThreadId) {
    let contact: ContactId = made(&w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: name.into(),
            addresses: vec![Address { channel: "iMessage".into(), address: phone.into(), kind: Some("phone".into()) }],
            place: None,
            projects: Vec::new(),
        }),
    ));
    let landed = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", phone), format!("Hi, it's {name}"), seq))).unwrap();
    let conversation: ThreadId = events_of(&landed.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(thread_row(w, &conversation).contact_conversation(), "{name}'s own conversation");
    (contact, conversation)
}

/// A thread a contact's routine opens in its run: theirs.
fn contacts_run_thread(w: &mut World, contact: &ContactId) -> ThreadId {
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: "Morning plan".into(),
            owner: Some(contact.clone()),
            line: "iMessage".into(),
            when: RoutineWhen::Manual,
            text: "Send her the plan".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        }),
    ));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    let thread: ThreadId = made(&w.ok(Actor::Routine { routine }, Command::ThreadCreate(new_thread(None, "Her plan"))));
    assert!(thread_row(w, &thread).contact_conversation(), "the premise: her routine's thread is hers");
    thread
}

/// A contact's conversation (and a thread their routine's run opened) is
/// never reached by the workspace's things: an event reported on one
/// leaves its event wake pending, and nothing of the thing is told to it.
/// The owner's own assistant thread still is, told the thing's name. A
/// contact's time-set wake still fires as before.
#[test]
fn a_contacts_conversation_is_never_woken_by_nor_told_of_a_workspace_thing() {
    let mut w = World::new();
    let mine = imessage(&mut w);
    assert!(!thread_row(&w, &mine).contact_conversation(), "the premise: his own is no contact's");
    let (dana, hers) = contact(&mut w, "Dana", "+1 555 0123", 2);
    let run = contacts_run_thread(&mut w, &dana);
    let member = w.member();
    let theirs: Vec<(ThreadId, WakeId)> = [&hers, &run]
        .into_iter()
        .map(|thread| (thread.clone(), made::<WakeId>(&w.ok(member.clone(), wake_on(thread, "ci.passed")))))
        .collect();
    let his: WakeId = made(&w.ok(member.clone(), wake_on(&mine, "ci.passed")));

    let pr = pr_thing(&mut w, member.clone(), "pr-710", Some("Rotate the broker keys"));
    let arrived = w.ok(member.clone(), ci_passed(&pr));
    for (thread, wake) in &theirs {
        assert_eq!(wake_row(&w, wake).state, WakeState::Pending, "a workspace thing woke a contact's thread");
        assert!(woken(&w, thread).is_empty(), "{:?}", woken(&w, thread));
        for event in &arrived.events {
            let said = serde_json::to_string(&event.detail).unwrap();
            assert!(event.row.id != thread.to_string() && !said.contains(thread.as_str()) && !said.contains(wake.as_str()), "{event:?}");
        }
    }
    assert_eq!(wake_row(&w, &his).state, WakeState::Fired, "his own assistant is woken");
    let told = woken(&w, &mine);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].text, format!("Your wake {his} fired: the event `ci.passed` arrived on `Rotate the broker keys` ({pr})."));

    // Their own time-set wake still fires, and tells them.
    let due: WakeId = made(&w.ok(member, wake_at(&hers, w.now + MINUTE)));
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    assert_eq!(wake_row(&w, &due).state, WakeState::Fired, "{ticked:?}");
    let told = woken(&w, &hers);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].text.starts_with(&format!("Your wake {due} fired: it was set for ")), "{}", told[0].text);
    for (_, wake) in &theirs {
        assert_eq!(wake_row(&w, wake).state, WakeState::Pending);
    }
}

// ------------------------------------------------------------ item wakes
//
// A wake on an item (`wake.set` on it, one of its waits) is told to the
// thread at work on it, as that thread's own wake is. Before, it was marked
// fired and the claiming thread, at rest, was never told.

fn item_wake(item: &ItemId, due_at: Option<Millis>, event: Option<&str>) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item: item.clone() }, due_at, event: event.map(Into::into) })
}

fn item_of(w: &mut World, project: &ProjectId, title: &str) -> ItemId {
    let outcome = w.outcome(project, &format!("{title} outcome"));
    w.file(w.member(), item_under(&outcome, title)).0
}

/// A project, a thread of it, and an open item that thread holds for a day.
fn claimed_item(w: &mut World) -> (ProjectId, ThreadId, ItemId) {
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #800");
    let item = item_of(w, &p, "Merge the broker");
    w.claim(&me, &item, DAY).unwrap();
    (p, me, item)
}

/// What reached `thread` in `events`, queued or steered.
fn reached<'a>(events: &'a [Event], thread: &ThreadId) -> Vec<&'a Event> {
    events.iter().filter(|e| matches!(e.kind, EventKind::ThreadMessageQueued | EventKind::ThreadSteered) && e.row.id == thread.as_str()).collect()
}

/// The messages in a thread's queue whose id starts with `stem`.
fn queued_as(w: &World, thread: &ThreadId, stem: &str) -> Vec<QueuedMessage> {
    thread_row(w, thread).queued.into_iter().filter(|m| m.id.starts_with(stem)).collect()
}

fn told_hive(events: &[Event], line: &str) -> bool {
    events_of(events, EventKind::HiveTold).iter().any(|e| e.detail.to_string().contains(line))
}

#[test]
fn a_due_wake_on_a_claimed_item_wakes_the_thread_at_work_on_it() {
    let mut w = World::new();
    let (_, me, item) = claimed_item(&mut w);
    let id: WakeId = made(&w.ok(World::agent(&me), item_wake(&item, Some(w.now + HOUR), None)));

    w.pass(HOUR - MINUTE);
    w.tick();
    assert_eq!(wake_row(&w, &id).state, WakeState::Pending);
    assert!(woken(&w, &me).is_empty(), "not due yet");

    w.pass(2 * MINUTE);
    let ticked = w.tick();
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired);
    let fired = events_of(&ticked, EventKind::WakeFired);
    assert_eq!(fired.len(), 1, "{ticked:?}");
    assert_eq!(fired[0].detail["item"], item.as_str());
    let queued = reached(&ticked, &me);
    assert_eq!(queued.len(), 1, "{ticked:?}");
    assert_eq!(queued[0].kind, EventKind::ThreadMessageQueued);
    assert_eq!(queued[0].detail["wake"], id.as_str(), "{:?}", queued[0].detail);
    assert_eq!(queued[0].detail["item"], item.as_str(), "{:?}", queued[0].detail);
    let messages = woken(&w, &me);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].id.starts_with(&format!("wake:{id}:")), "{}", messages[0].id);
    assert!(matches!(messages[0].by, Actor::Hub));
    assert!(messages[0].text.starts_with(&format!("Your wake {id} fired (for {item}): it was set for ")), "{}", messages[0].text);
    assert!(messages[0].text.ends_with(" UTC."), "{}", messages[0].text);
    let row = w.item(&item);
    assert_eq!((row.state, row.wake_due), (ItemState::Open, None));
    assert_eq!(row.claim.map(|c| c.thread), Some(me.clone()), "still its claim");

    // Its turn starts on it, and a later tick says nothing more of it (the
    // hourly word on a running thread's registration aside).
    assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
    w.pass(HOUR);
    let later = w.tick();
    assert!(events_of(&later, EventKind::WakeFired).is_empty(), "{later:?}");
    assert!(reached(&later, &me).iter().all(|e| e.detail.get("wake").is_none()), "{later:?}");
}

/// An open item's own waits set wakes on it too: a time that comes tells
/// the thread that holds it.
#[test]
fn a_claimed_items_wait_on_a_time_wakes_the_thread_at_work_on_it() {
    let mut w = World::new();
    let (_, me, item) = claimed_item(&mut w);
    let at = w.now + HOUR;
    w.ok(World::agent(&me), Command::ItemWait(ItemWait { item: item.clone(), on: vec![NewWait { on: WaitOn::Time { at }, stuck_after: None, when: None, on_skip: Default::default() }], replace: false }));
    assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(me.clone()), "the premise: held while it waits");
    w.pass(HOUR + MINUTE);
    let ticked = w.tick();
    assert!(w.item(&item).open_waits().next().is_none(), "the wait resolved");
    assert_eq!(reached(&ticked, &me).len(), 1, "{ticked:?}");
    let messages = woken(&w, &me);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].text.contains(&format!("fired (for {item}): it was set for ")), "{}", messages[0].text);
}

#[test]
fn an_item_wake_is_steered_into_its_claimers_running_turn() {
    let mut w = World::new();
    let (_, me, item) = claimed_item(&mut w);
    let id: WakeId = made(&w.ok(World::agent(&me), item_wake(&item, Some(w.now + MINUTE), None)));
    assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    let steered = reached(&ticked, &me);
    assert_eq!(steered.len(), 1, "{ticked:?}");
    assert_eq!(steered[0].kind, EventKind::ThreadSteered);
    assert_eq!(steered[0].detail["wake"], id.as_str());
    assert_eq!(steered[0].detail["item"], item.as_str());
    assert_eq!(steered[0].detail["ephemeral"], false, "it outlives its turn");
    assert!(steered[0].detail["text"].as_str().unwrap().starts_with(&format!("Your wake {id} fired (for {item}): it was set for ")), "{:?}", steered[0].detail);
    assert!(woken(&w, &me).is_empty(), "steered, not queued behind the turn");
}

/// A claimer's own wake and its item's, due together, are one message; its
/// own names no item.
#[test]
fn a_thread_wake_and_its_items_wake_due_together_are_one_message() {
    let mut w = World::new();
    let (_, me, item) = claimed_item(&mut w);
    let own: WakeId = made(&w.ok(World::agent(&me), wake_at(&me, w.now + MINUTE)));
    let items: WakeId = made(&w.ok(World::agent(&me), item_wake(&item, Some(w.now + MINUTE), None)));
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    let queued = reached(&ticked, &me);
    assert_eq!(queued.len(), 1, "{ticked:?}");
    assert_eq!(queued[0].detail["wakes"].as_array().map(Vec::len), Some(2), "{:?}", queued[0].detail);
    let messages = woken(&w, &me);
    assert_eq!(messages.len(), 1, "{messages:?}");
    let lines: Vec<&str> = messages[0].text.lines().collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with(&format!("Your wake {own} fired: it was set for "))), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with(&format!("Your wake {items} fired (for {item}): it was set for "))), "{lines:?}");
}

#[test]
fn an_event_on_a_claimed_item_names_the_thing_to_its_claimer() {
    let mut w = World::new();
    let (_, me, item) = claimed_item(&mut w);
    let id: WakeId = made(&w.ok(World::agent(&me), item_wake(&item, None, Some("ci.passed"))));
    let pr = pr_thing(&mut w, World::agent(&me), "pr-800", Some("Bump the broker"));
    let arrived = w.ok(w.member(), ci_passed(&pr));
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired);
    let queued = reached(&arrived.events, &me);
    assert_eq!(queued.len(), 1, "{:?}", arrived.events);
    assert_eq!(queued[0].detail["thing"], pr.as_str());
    assert_eq!(queued[0].detail["item"], item.as_str());
    assert_eq!(queued[0].detail["event"], "ci.passed");
    assert_eq!(last_line(&w, &me), format!("Your wake {id} fired (for {item}): the event `ci.passed` arrived on `Bump the broker` ({pr})."));

    // With no title, by its key.
    let id: WakeId = made(&w.ok(World::agent(&me), item_wake(&item, None, Some("ci.passed"))));
    let bare = pr_thing(&mut w, World::agent(&me), "pr-801", None);
    w.ok(w.member(), ci_passed(&bare));
    assert_eq!(last_line(&w, &me), format!("Your wake {id} fired (for {item}): the event `ci.passed` arrived on `{}` ({bare}).", stored_key(&w, &bare)));
}

/// An item and the thread that holds it, on either side of a sealed wall
/// since one of them moved: the item into the sealed project, or its claimer.
/// Its claim stands. Also the project the item is in now, and the claimer's.
fn walled(w: &mut World, item_moves: bool) -> (ProjectId, ProjectId, ThreadId, ItemId) {
    let open = w.project("Broker merges");
    let sealed = sealed_project(w, "Vault");
    let me = w.discussion(&open, "Merge #810");
    let item = item_of(w, &open, "Merge the broker");
    w.claim(&me, &item, DAY).unwrap();
    let (command, items, mine) = if item_moves {
        (Command::ItemMove(ItemMove { item: item.clone(), outcome: None, project: Some(sealed.clone()), rank: None }), sealed, open)
    } else {
        (Command::ThreadMove(ThreadMove { thread: me.clone(), project: Some(sealed.clone()) }), open, sealed)
    };
    w.ok(w.member(), command);
    assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(me.clone()), "the premise: still its claim");
    (items, mine, me, item)
}

/// Nothing of an item's wake reached `thread`: no message, no steer, and
/// none of `names` anywhere on its row.
fn hears_nothing(w: &World, events: &[Event], thread: &ThreadId, names: &[&str], what: &str) {
    assert!(reached(events, thread).is_empty(), "{what}: {events:?}");
    let row = serde_json::to_string(&thread_row(w, thread)).unwrap();
    for name in names {
        assert!(!row.contains(name), "{what}: {name} in {row}");
    }
}

/// A claimer across a sealed wall from its item hears nothing of the item's
/// wakes: not that an event arrived, nor its name, nor that a time came, nor
/// whose run set it. The wake fires all the same.
#[test]
fn an_item_wake_is_never_told_to_a_claimer_across_a_wall() {
    for item_moves in [false, true] {
        let what = format!("the item moved {item_moves}");
        let mut w = World::new();
        let (items, _, me, item) = walled(&mut w, item_moves);
        let inside = w.thread(Some(&items), "Sign the papers");
        let on_event: WakeId = made(&w.ok(World::agent(&inside), item_wake(&item, None, Some("ci.passed"))));
        let pr = pr_thing(&mut w, World::agent(&inside), "pr-810", Some("Rotate the broker keys"));
        let arrived = w.ok(World::agent(&inside), ci_passed(&pr));
        assert_eq!(wake_row(&w, &on_event).state, WakeState::Fired, "{what}");
        hears_nothing(&w, &arrived.events, &me, &["Your wake", "ci.passed", on_event.as_str(), item.as_str(), pr.as_str(), "Rotate the broker keys"], &what);

        let routine = project_routine(&mut w, &items);
        let on_time: WakeId = made(&w.ok(Actor::Routine { routine: routine.clone() }, item_wake(&item, Some(w.now + MINUTE), None)));
        w.pass(2 * MINUTE);
        let ticked = w.tick();
        assert_eq!(wake_row(&w, &on_time).state, WakeState::Fired, "{what}");
        hears_nothing(&w, &ticked, &me, &["Your wake", on_time.as_str(), item.as_str(), routine.as_str()], &what);
    }
}

/// Nor of the job or the ask its wake waited on, by id.
#[test]
fn an_item_wake_never_names_a_job_or_an_ask_to_a_claimer_across_a_wall() {
    for item_moves in [false, true] {
        let what = format!("the item moved {item_moves}");
        let mut w = World::new();
        let (items, _, me, item) = walled(&mut w, item_moves);
        let inside = w.thread(Some(&items), "Build it");
        let job = a_job(&mut w, &inside, None);
        let id: WakeId = made(&w.ok(w.member(), item_wake(&item, None, Some(&format!("job.ended:{job}")))));
        let ended = job_done(&mut w, &job);
        assert_eq!(wake_row(&w, &id).state, WakeState::Fired, "{what}");
        hears_nothing(&w, &ended.events, &me, &["Your wake", job.as_str(), id.as_str(), item.as_str()], &what);
        assert!(!w.store.find::<Job>(job.as_str()).unwrap().unwrap().notified_threads.contains(&me), "{what}");

        let member = w.member();
        let ask = raise_ask_by(&mut w, member, &inside);
        let id: WakeId = made(&w.ok(w.member(), item_wake(&item, None, Some(&format!("ask.answered:{ask}")))));
        let answered = w.ok(w.member(), answer_ask(&ask));
        assert_eq!(wake_row(&w, &id).state, WakeState::Fired, "{what}");
        hears_nothing(&w, &answered.events, &me, &["Your wake", ask.as_str(), id.as_str(), item.as_str()], &what);
        w.tick();
        hears_nothing(&w, &[], &me, &["Your wake", job.as_str(), ask.as_str()], &what);
    }
}

/// A contact's conversation that holds an open project's item sees the item,
/// but none of the project's threads: it is told a time set on its item came,
/// never of a job or an ask of theirs, nor that an event arrived on one of the
/// workspace's things.
#[test]
fn an_item_wake_never_names_a_job_or_an_ask_its_claimer_does_not_see() {
    let mut w = World::new();
    imessage(&mut w);
    let (_, hers) = contact(&mut w, "Dana", "+1 555 0123", 2);
    let p = w.project("Broker merges");
    let worker = w.thread(Some(&p), "Build it");
    let item = item_of(&mut w, &p, "Merge the broker");
    // Her assistant claims nothing itself: the member puts it on the item.
    w.ok(w.member(), Command::ItemClaim(ItemClaim { item: item.clone(), thread: Some(hers.clone()), lease: DAY }));

    // The premise: she is the item's live claimer, told of its wakes.
    let on_time: WakeId = made(&w.ok(w.member(), item_wake(&item, Some(w.now + MINUTE), None)));
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    assert_eq!(reached(&ticked, &hers).len(), 1, "{ticked:?}");
    assert!(last_line(&w, &hers).starts_with(&format!("Your wake {on_time} fired (for {item}): it was set for ")), "{}", last_line(&w, &hers));

    let job = a_job(&mut w, &worker, None);
    let id: WakeId = made(&w.ok(w.member(), item_wake(&item, None, Some(&format!("job.ended:{job}")))));
    let ended = job_done(&mut w, &job);
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired, "a job's end");
    hears_nothing(&w, &ended.events, &hers, &[job.as_str(), id.as_str()], "a job's end");
    assert!(!w.store.find::<Job>(job.as_str()).unwrap().unwrap().notified_threads.contains(&hers));

    let member = w.member();
    let ask = raise_ask_by(&mut w, member, &worker);
    let id: WakeId = made(&w.ok(w.member(), item_wake(&item, None, Some(&format!("ask.answered:{ask}")))));
    let answered = w.ok(w.member(), answer_ask(&ask));
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired, "an ask's answer");
    hears_nothing(&w, &answered.events, &hers, &[ask.as_str(), id.as_str()], "an ask's answer");
    let ticked = w.tick();
    hears_nothing(&w, &ticked, &hers, &[job.as_str(), ask.as_str()], "the next tick");

    let id: WakeId = made(&w.ok(w.member(), item_wake(&item, None, Some("ci.passed"))));
    let member = w.member();
    let pr = pr_thing(&mut w, member, "pr-812", Some("Rotate the broker keys"));
    let arrived = w.ok(w.member(), ci_passed(&pr));
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired, "a thing's event");
    hears_nothing(&w, &arrived.events, &hers, &[id.as_str(), "ci.passed", pr.as_str(), "Rotate the broker keys"], "a thing's event");

    // Still told of a time, after all that.
    let on_time: WakeId = made(&w.ok(w.member(), item_wake(&item, Some(w.now + MINUTE), None)));
    w.pass(2 * MINUTE);
    w.tick();
    assert!(last_line(&w, &hers).starts_with(&format!("Your wake {on_time} fired (for {item}): it was set for ")), "{}", last_line(&w, &hers));
}

/// A pause of the claimer's own project, across the wall, holds no wake of
/// the item.
#[test]
fn a_walled_claimers_pause_does_not_hold_the_items_wake() {
    for item_moves in [false, true] {
        let mut w = World::new();
        let (_, mine, _, item) = walled(&mut w, item_moves);
        let id: WakeId = made(&w.ok(w.member(), item_wake(&item, Some(w.now + MINUTE), None)));
        w.ok(w.member(), Command::ProjectPause(ProjectPause { project: mine, reason: "On hold".into(), keep: Keep::default() }));
        w.pass(2 * MINUTE);
        w.tick();
        assert_eq!(wake_row(&w, &id).state, WakeState::Fired, "the item moved {item_moves}");
    }
}

/// An ask of `asker`'s, raised by itself (its project's Hive's to answer).
fn raise_ask(w: &mut World, asker: &ThreadId) -> AskId {
    raise_ask_by(w, World::agent(asker), asker)
}

fn raise_ask_by(w: &mut World, by: Actor, asker: &ThreadId) -> AskId {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    part["required"] = true.into();
    made(&w.ok(
        by,
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(asker.clone()),
            to: None,
            title: "Matte or gloss?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ))
}

fn answer_ask(ask: &AskId) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: "p1".into(),
        value: AnswerValue::Text { text: "Gloss.".into() },
        through: "web".into(),
        note: String::new(),
        expect_rev: None,
    })
}

fn withdraw_ask(ask: &AskId, note: &str) -> Command {
    Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: note.into() })
}

/// The asker, told the answer itself, hears no second message of its
/// item's wake on it; another thread that holds the item hears the wake.
#[test]
fn an_answer_reaches_an_items_claimer_once() {
    for running in [false, true] {
        for by_asker in [true, false] {
            let what = format!("running {running}, claimed by the asker {by_asker}");
            let mut w = World::new();
            let (p, me, item) = claimed_item(&mut w);
            let other = w.thread(Some(&p), "Print the flyers");
            let asker = if by_asker { me.clone() } else { other };
            // Raised for it by the member, who then answers it.
            let member = w.member();
            let ask = raise_ask_by(&mut w, member, &asker);
            let event = format!("ask.answered:{ask}");
            let id: WakeId = made(&w.ok(World::agent(&me), item_wake(&item, None, Some(&event))));
            if running {
                assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
            }
            let applied = w.ok(w.member(), answer_ask(&ask));
            assert_eq!(wake_row(&w, &id).state, WakeState::Fired, "{what}");
            let told = reached(&applied.events, &me);
            assert_eq!(told.len(), 1, "{what}: {:?}", applied.events);
            assert_eq!(told[0].kind, if running { EventKind::ThreadSteered } else { EventKind::ThreadMessageQueued }, "{what}");
            let stem = if by_asker { "told:" } else { "wake:" };
            assert!(told[0].detail["message"].as_str().unwrap().starts_with(stem), "{what}: {:?}", told[0].detail);
            let text = if running { told[0].detail["text"].as_str().unwrap().to_owned() } else { queued_as(&w, &me, stem).pop().expect("a message").text };
            if by_asker {
                assert!(text.contains("Gloss."), "{what}: {text}");
                assert!(!text.contains("Your wake"), "{what}: {text}");
                assert!(woken(&w, &me).is_empty(), "{what}");
            } else {
                assert_eq!(text, format!("Your wake {id} fired (for {item}): the event `{event}` arrived."), "{what}");
                assert_eq!(told[0].detail["item"], item.as_str(), "{what}");
            }
        }
    }
}

/// An ask withdrawn takes an open item's wake on its answer with it: a
/// claimer that did not ask is told, once, however many of its wakes went;
/// the asker withdrawing quietly is told nothing.
#[test]
fn a_withdrawn_ask_tells_the_claimer_of_an_item_that_waited_on_it() {
    let mut w = World::new();
    let (p, me, item) = claimed_item(&mut w);
    let asker = w.thread(Some(&p), "Print the flyers");
    let ask = raise_ask(&mut w, &asker);
    let event = format!("ask.answered:{ask}");
    let id: WakeId = made(&w.ok(World::agent(&me), item_wake(&item, None, Some(&event))));
    let own: WakeId = made(&w.ok(World::agent(&me), wake_on(&me, &event)));
    let withdrawn = w.ok(World::agent(&asker), withdraw_ask(&ask, ""));
    for id in [&id, &own] {
        assert_eq!(wake_row(&w, id).state, WakeState::Cancelled);
    }
    let told: String = queued_as(&w, &me, "told:").into_iter().map(|m| m.text).collect();
    assert_eq!(told.matches(&format!("Your wake on `{event}` was cancelled")).count(), 1, "once: {told}");
    assert_eq!(reached(&withdrawn.events, &me).len(), 1, "{:?}", withdrawn.events);
    assert!(reached(&withdrawn.events, &asker).is_empty(), "{:?}", withdrawn.events);

    // The claimer's own ask, withdrawn quietly by itself: nothing.
    let mut w = World::new();
    let (_, me, item) = claimed_item(&mut w);
    let ask = raise_ask(&mut w, &me);
    let id: WakeId = made(&w.ok(World::agent(&me), item_wake(&item, None, Some(&format!("ask.answered:{ask}")))));
    w.ok(World::agent(&me), withdraw_ask(&ask, ""));
    assert_eq!(wake_row(&w, &id).state, WakeState::Cancelled);
    assert!(thread_row(&w, &me).queued.is_empty(), "{:?}", thread_row(&w, &me).queued);
}

/// A wake due at a time too keeps its time: the claimer, still to be woken
/// by it, is not told its wake went.
#[test]
fn a_withdrawn_ask_keeps_the_time_half_of_an_items_wake_and_says_nothing() {
    let mut w = World::new();
    let (p, me, item) = claimed_item(&mut w);
    let asker = w.thread(Some(&p), "Print the flyers");
    let ask = raise_ask(&mut w, &asker);
    made::<WakeId>(&w.ok(World::agent(&me), item_wake(&item, Some(w.now + HOUR), Some(&format!("ask.answered:{ask}")))));
    w.ok(World::agent(&asker), withdraw_ask(&ask, ""));
    assert!(thread_row(&w, &me).queued.is_empty(), "{:?}", thread_row(&w, &me).queued);
    w.pass(HOUR + MINUTE);
    w.tick();
    assert_eq!(woken(&w, &me).len(), 1, "its time still wakes it");
}

/// The item's project archived with the ask. Its claimer moved to another
/// project since is still at work on it: the time half is kept, and wakes it.
/// One archived with the project is never woken again: none is kept.
#[test]
fn a_wake_let_go_in_an_archived_project_keeps_its_time_only_for_a_claimer_moved_out() {
    for moved in [true, false] {
        let mut w = World::new();
        let p = w.project("Broker merges");
        let other = w.project("Flyers");
        let asker = w.thread(Some(&p), "Print the flyers");
        let me = w.discussion(&p, "Merge #800");
        let item = item_of(&mut w, &p, "Merge the broker");
        w.claim(&me, &item, DAY).unwrap();
        let ask = raise_ask(&mut w, &asker);
        let until = w.now + HOUR;
        let id: WakeId = made(&w.ok(w.member(), item_wake(&item, Some(until), Some(&format!("ask.answered:{ask}")))));
        if moved {
            w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: me.clone(), project: Some(other) }));
        }
        assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(me.clone()), "moved {moved}: the premise: at work on it");

        w.ok(w.member(), Command::ProjectArchive(OnProject { project: p }));
        assert_eq!(wake_row(&w, &id).state, WakeState::Cancelled, "moved {moved}");
        let target = WakeTarget::Item { item: item.clone() };
        let kept: Vec<_> = w.store.all::<Wake>().unwrap().into_iter().filter(|wk| wk.target == target && wk.state == WakeState::Pending).map(|wk| (wk.due_at, wk.event)).collect();
        let want = if moved { vec![(Some(until), None)] } else { Vec::new() };
        assert_eq!(kept, want, "moved {moved}");
        w.pass(HOUR + MINUTE);
        w.tick();
        assert_eq!(woken(&w, &me).len(), usize::from(moved), "moved {moved}: its time still wakes it, or nothing does");
    }
}

/// Its project archived with the ask: the claimer is told nothing. Nor is
/// one across a wall, which may not see the ask: its title is never told.
#[test]
fn a_withdrawn_ask_is_never_told_to_a_claimer_of_an_archived_project_or_across_a_wall() {
    let mut w = World::new();
    let (p, me, item) = claimed_item(&mut w);
    let asker = w.thread(Some(&p), "Print the flyers");
    let ask = raise_ask(&mut w, &asker);
    let id: WakeId = made(&w.ok(World::agent(&me), item_wake(&item, None, Some(&format!("ask.answered:{ask}")))));
    let archived = w.ok(w.member(), Command::ProjectArchive(OnProject { project: p }));
    assert_eq!(wake_row(&w, &id).state, WakeState::Cancelled);
    assert!(reached(&archived.events, &me).is_empty(), "{:?}", archived.events);

    let mut w = World::new();
    let open = w.project("Broker merges");
    let sealed = sealed_project(&mut w, "Vault");
    let asker = w.thread(Some(&open), "Print the flyers");
    let mover = w.discussion(&open, "Merge #811");
    let item = item_of(&mut w, &open, "Merge the broker");
    w.claim(&mover, &item, DAY).unwrap();
    let ask = raise_ask(&mut w, &asker);
    let id: WakeId = made(&w.ok(w.member(), item_wake(&item, None, Some(&format!("ask.answered:{ask}")))));
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: mover.clone(), project: Some(sealed) }));
    w.ok(World::agent(&asker), withdraw_ask(&ask, ""));
    assert_eq!(wake_row(&w, &id).state, WakeState::Cancelled);
    let said = serde_json::to_string(&thread_row(&w, &mover).queued).unwrap();
    assert!(!said.contains("Matte or gloss?"), "{said}");
}

fn a_job(w: &mut World, thread: &ThreadId, notify: Option<bool>) -> JobId {
    made(&w.ok(w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test".into(), place: None, sandbox: None, notify_on_end: notify, node: None, folder: None, if_allowed: false })))
}

fn job_done(w: &mut World, job: &JobId) -> Applied {
    w.hub(Command::HubJobState(JobStateSet { job: job.clone(), state: JobState::Done, exit_code: Some(0), reason: None, placement: None, output_bytes: 3, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap()
}

/// A job's end reaches an item's claimer as its own wake on it would: one
/// `job-ended:` message, no wake message beside it, whoever started the
/// job and whether or not its end wakes them.
#[test]
fn a_jobs_end_tells_an_items_claimer_once() {
    for (own, notify) in [(true, Some(true)), (true, None), (false, Some(true)), (false, None)] {
        let what = format!("its own {own}, notify {notify:?}");
        let mut w = World::new();
        let (p, me, item) = claimed_item(&mut w);
        let other = w.thread(Some(&p), "Build it");
        let starter = if own { me.clone() } else { other };
        let job = a_job(&mut w, &starter, notify);
        let id: WakeId = made(&w.ok(World::agent(&me), item_wake(&item, None, Some(&format!("job.ended:{job}")))));
        let ended = job_done(&mut w, &job);
        assert_eq!(wake_row(&w, &id).state, WakeState::Fired, "{what}");
        let told = queued_as(&w, &me, pill_record::JOB_ENDED_MSG);
        assert_eq!(told.len(), 1, "{what}: {told:?}");
        assert_eq!(told[0].job_ended.iter().map(|e| &e.job).collect::<Vec<_>>(), vec![&job], "{what}");
        assert!(woken(&w, &me).is_empty(), "{what}: a second message");
        assert_eq!(reached(&ended.events, &me).len(), 1, "{what}: {:?}", ended.events);
        let row = w.store.find::<Job>(job.as_str()).unwrap().unwrap();
        assert_eq!(row.notified_threads.iter().filter(|t| **t == me).count(), 1, "{what}");
        w.tick();
        assert_eq!(thread_row(&w, &me).queued.len(), 1, "{what}: the tick tells nothing more");
    }
}

/// An item of a paused or stopped project keeps its wake, and so does one
/// whose claimer's own project is held: it fires, and tells, once the
/// project goes on.
#[test]
fn a_held_claimers_item_wake_waits_until_its_project_goes_on() {
    for stopped in [false, true] {
        for elsewhere in [false, true] {
            let what = format!("stopped {stopped}, claimer elsewhere {elsewhere}");
            let mut w = World::new();
            let p = w.project("Broker merges");
            let me = w.discussion(&p, "Merge #820");
            let item = item_of(&mut w, &p, "Merge the broker");
            w.claim(&me, &item, DAY).unwrap();
            let held = if elsewhere {
                let q = w.project("Payments");
                w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: me.clone(), project: Some(q.clone()) }));
                q
            } else {
                p.clone()
            };
            assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(me.clone()), "{what}: the premise");
            let id: WakeId = made(&w.ok(w.member(), item_wake(&item, Some(w.now + MINUTE), None)));
            let hold = ProjectPause { project: held.clone(), reason: "On hold".into(), keep: Keep::default() };
            w.ok(w.member(), if stopped { Command::ProjectStop(hold) } else { Command::ProjectPause(hold) });
            // A stop lets go of the claims of its own items: nobody at work.
            let still = w.item(&item).claim.is_some();
            assert_eq!(still, elsewhere || !stopped, "{what}");
            w.pass(2 * MINUTE);
            let ticked = w.tick();
            assert_eq!(wake_row(&w, &id).state, WakeState::Pending, "{what}: {ticked:?}");
            assert!(woken(&w, &me).is_empty(), "{what}");

            let on = OnProject { project: held };
            w.ok(w.member(), if stopped { Command::ProjectStart(on) } else { Command::ProjectResume(on) });
            w.tick();
            assert_eq!(wake_row(&w, &id).state, WakeState::Fired, "{what}");
            assert_eq!(woken(&w, &me).len(), usize::from(still), "{what}: {:?}", thread_row(&w, &me).queued);
        }
    }
}

/// A lease run out, a claimer archived, or no claimer: no thread is told,
/// and the item is placed as before.
#[test]
fn an_item_wake_with_no_live_claimer_tells_no_thread_and_is_placed() {
    // Its lease ran out before any tick lapsed it.
    let mut w = World::new();
    let p = w.project("Broker merges");
    let me = w.thread(Some(&p), "Merge #830");
    let item = item_of(&mut w, &p, "Merge the broker");
    w.claim(&me, &item, 5 * MINUTE).unwrap();
    let id: WakeId = made(&w.ok(World::agent(&me), item_wake(&item, None, Some("ci.passed"))));
    let pr = pr_thing(&mut w, World::agent(&me), "pr-830", Some("Bump the broker"));
    w.pass(6 * MINUTE);
    assert!(w.item(&item).claim.is_some(), "the premise: not lapsed yet");
    let arrived = w.ok(w.member(), ci_passed(&pr));
    assert_eq!(wake_row(&w, &id).state, WakeState::Fired);
    assert!(reached(&arrived.events, &me).is_empty(), "{:?}", arrived.events);

    // Lapsed on the same tick its wake is due, archived, and never claimed.
    for how in ["lapsed", "archived", "unclaimed"] {
        let mut w = World::new();
        let p = w.project("Broker merges");
        w.hive(&p);
        let me = w.thread(Some(&p), "Merge #831");
        let item = item_of(&mut w, &p, "Merge the broker");
        if how != "unclaimed" {
            w.claim(&me, &item, 5 * MINUTE).unwrap();
        }
        let id: WakeId = made(&w.ok(w.member(), item_wake(&item, Some(w.now + 6 * MINUTE), None)));
        if how == "archived" {
            w.ok(w.member(), Command::ThreadArchive(OnThread { thread: me.clone() }));
        }
        w.pass(7 * MINUTE);
        let ticked = w.tick();
        assert_eq!(wake_row(&w, &id).state, WakeState::Fired, "{how}");
        assert!(reached(&ticked, &me).is_empty(), "{how}: {ticked:?}");
        assert!(told_hive(&ticked, "Woken: Merge the broker"), "{how}: Hive places it: {:?}", events_of(&ticked, EventKind::HiveTold));
    }
}

/// Invariant 9: an item's wake a routine's run set tells the claimer on
/// that run's behalf, and the turn it wakes is that run's.
#[test]
fn a_routines_item_wake_tells_the_claimer_as_the_runs() {
    let mut w = World::new();
    let (p, me, item) = claimed_item(&mut w);
    let routine = project_routine(&mut w, &p);
    let id: WakeId = made(&w.ok(Actor::Routine { routine: routine.clone() }, item_wake(&item, Some(w.now + MINUTE), None)));
    assert_eq!(wake_row(&w, &id).from_routine.as_ref(), Some(&routine), "the premise: the run's wake");
    w.pass(2 * MINUTE);
    let ticked = w.tick();
    let queued = reached(&ticked, &me);
    assert_eq!(queued.len(), 1, "{ticked:?}");
    assert_eq!(queued[0].detail["routine"], routine.as_str(), "{:?}", queued[0].detail);
    assert_eq!(woken(&w, &me)[0].from_routine.as_ref(), Some(&routine));
    assert_eq!(turn_aside(w.hub(wanted(&me)).unwrap().output), Output::Started);
    assert_eq!(thread_row(&w, &me).turn_routine.as_ref(), Some(&routine), "the turn it wakes is the run's");
}

// ------------------------------- a helper that waits on its item's wake

/// A parent at rest, waiting on a helper that ended its turn holding an
/// item with a wake pending on it, due in two hours.
struct Joined {
    w: World,
    parent: ThreadId,
    helper: ThreadId,
    item: ItemId,
    wake: WakeId,
}

fn joined(lease: Millis) -> Joined {
    let (j, ended) = helper_ended(lease, ClosesOn::Manual, true);
    assert!(j.told(&ended).is_empty(), "told while its helper still waits: {ended:?}");
    assert_eq!(thread_row(&j.w, &j.parent).waits_on_helpers, vec![j.helper.clone()], "still joined");
    j
}

/// A parent at rest and its helper, whose turn has just ended (the events)
/// holding an item that closes on `closes_on`: with a wake of its own set on
/// it (`wakes`), or only what it was filed with (`Joined::wake`, either way).
fn helper_ended(lease: Millis, closes_on: ClosesOn, wakes: bool) -> (Joined, Vec<Event>) {
    helper_ended_in(World::new(), lease, closes_on, wakes)
}

/// [`helper_ended`], in the world given.
fn helper_ended_in(mut w: World, lease: Millis, closes_on: ClosesOn, wakes: bool) -> (Joined, Vec<Event>) {
    w.place("The office machine", 8);
    let p = w.project("Broker merges");
    let lead = w.role("lead", |role| role.at_once = Some(1));
    let scouts = w.role("scout", |role| role.at_once = Some(3));
    let parent = w.thread_in(&p, &lead, "The merge train");
    assert_eq!(turn_aside(w.hub(wanted(&parent)).unwrap().output), Output::Started);
    let mut create = new_thread(None, "Merge #840");
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    create.role = Some(scouts);
    create.first_message = Some("Merge #840".into());
    let helper: ThreadId = made(&w.ok(World::agent(&parent), Command::ThreadCreate(create)));
    let took = thread_row(&w, &helper).queued.first().expect("its task").id.clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: helper.clone(), message: took })).unwrap();
    let outcome = w.outcome(&p, "Merge the broker outcome");
    let item = w.file(w.member(), ItemFile { closes_on, ..item_under(&outcome, "Merge the broker") }).0;
    w.claim(&helper, &item, lease).unwrap();
    if wakes {
        w.ok(World::agent(&helper), item_wake(&item, Some(w.now + 2 * HOUR), None));
    }
    let wake = w.store.all::<Wake>().unwrap().into_iter().filter(|wake| wake.state == WakeState::Pending).max_by_key(|wake| wake.created_rev).expect("a wake on the item").id;
    w.hub(Command::HubTurnEnded(OnThread { thread: parent.clone() })).unwrap();
    w.pass(MINUTE);
    let ended = w.hub(Command::HubTurnEnded(OnThread { thread: helper.clone() })).unwrap();
    (Joined { w, parent, helper, item, wake }, ended.events)
}

impl Joined {
    /// What tells the parent, in `events`, that its helper is done.
    fn told<'a>(&self, events: &'a [Event]) -> Vec<&'a Event> {
        events.iter().filter(|e| e.kind == EventKind::ThreadResumeQueued && e.row.id == self.parent.as_str()).collect()
    }

    fn settled(&self, events: &[Event], what: &str) {
        assert_eq!(self.told(events).len(), 1, "{what}: {events:?}");
        assert!(thread_row(&self.w, &self.parent).waits_on_helpers.is_empty(), "{what}");
    }
}

/// A helper at rest waiting on a job it started on another thread is joined
/// until the job ends. Its end wakes the helper, whose parent hears only
/// once that turn is over; where it does not (the helper stopped the job
/// itself), the parent hears as the job ends, never left waiting.
#[test]
fn a_helper_waiting_on_a_job_on_another_thread_is_joined_until_it_ends() {
    for own_stop in [false, true] {
        let dir = std::env::temp_dir().join(format!("pill-joined-on-a-job-{own_stop}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("record.db");
        let w = World::with(pill_record::SqliteStore::open(&db).unwrap());
        let (mut j, _) = helper_ended_in(w, DAY, ClosesOn::Manual, true);
        let project = thread_row(&j.w, &j.parent).project;
        let runs_in = j.w.thread(project.as_ref(), "Builds");
        let by = j.w.member();
        let job: JobId = made(&j.w.ok(by.clone(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: runs_in.clone(), command: "cargo test".into(), place: None, sandbox: None, notify_on_end: Some(true), node: None, folder: None, if_allowed: false })));
        let state = |state: JobState| {
            Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code: None, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })
        };
        j.w.hub(state(JobState::Running)).unwrap();
        // As the helper's own `job_start` on that thread, and its own
        // `job_stop` of it, leave the row.
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute(
                "UPDATE r_job SET body = json_set(body, '$.notify_thread', ?1, '$.self_stopped', json(?2)) WHERE id = ?3",
                rusqlite::params![j.helper.as_str(), own_stop.to_string(), job.as_str()],
            )
            .unwrap();
        let row = j.w.store.find::<Job>(job.as_str()).unwrap().unwrap();
        assert_eq!((&row.thread, row.notify_thread.as_ref(), row.self_stopped), (&runs_in, Some(&j.helper), own_stop), "the premise");
        // The wake on its item goes: the job alone is waited on.
        let wake = j.wake.clone();
        let cancelled = j.w.ok(by, Command::WakeCancel(OnWake { wake }));
        assert!(j.told(&cancelled.events).is_empty(), "{own_stop}: its job runs still: {:?}", cancelled.events);
        assert_eq!(thread_row(&j.w, &j.parent).waits_on_helpers, vec![j.helper.clone()], "{own_stop}: still joined");

        let over = j.w.hub(state(if own_stop { JobState::Stopped } else { JobState::Done })).unwrap();
        if own_stop {
            assert!(thread_row(&j.w, &j.helper).queued.is_empty(), "the premise: its own stop wakes it for nothing");
            j.settled(&over.events, "its own stop ended the job");
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        assert!(!thread_row(&j.w, &j.helper).queued.is_empty(), "the premise: its end wakes the helper");
        assert!(j.told(&over.events).is_empty(), "the helper has a turn to take: {:?}", over.events);
        assert_eq!(turn_aside(j.w.hub(wanted(&j.helper)).unwrap().output), Output::Started);
        let message = thread_row(&j.w, &j.helper).queued.first().expect("the job's end").id.clone();
        j.w.hub(Command::HubQueuedSent(QueuedOne { thread: j.helper.clone(), message })).unwrap();
        let ended = j.w.hub(Command::HubTurnEnded(OnThread { thread: j.helper.clone() })).unwrap();
        j.settled(&ended.events, "the turn the job's end woke is over");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_helper_waiting_on_its_items_wake_is_joined_until_the_wake_goes() {
    let mut j = joined(DAY);
    j.w.pass(MINUTE);
    let ticked = j.w.tick();
    assert!(j.told(&ticked).is_empty(), "{ticked:?}");
    let (by, wake) = (j.w.member(), j.wake.clone());
    let cancelled = j.w.ok(by, Command::WakeCancel(OnWake { wake }));
    j.settled(&cancelled.events, "its wake cancelled");
}

/// Fired, the wake runs the helper again: only that turn's end tells the
/// parent.
#[test]
fn a_helper_its_items_wake_runs_again_is_told_once_that_turn_ends() {
    let mut j = joined(DAY);
    j.w.pass(2 * HOUR);
    let ticked = j.w.tick();
    assert_eq!(wake_row(&j.w, &j.wake).state, WakeState::Fired);
    assert!(j.told(&ticked).is_empty(), "{ticked:?}");
    let messages = woken(&j.w, &j.helper);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(turn_aside(j.w.hub(wanted(&j.helper)).unwrap().output), Output::Started);
    j.w.hub(Command::HubQueuedSent(QueuedOne { thread: j.helper.clone(), message: messages[0].id.clone() })).unwrap();
    j.w.pass(MINUTE);
    let ended = j.w.hub(Command::HubTurnEnded(OnThread { thread: j.helper.clone() })).unwrap();
    j.settled(&ended.events, "its woken turn ended");
}

/// Its claim ended by another hand, or its lease run out, the item's wake
/// wakes it no more: it has settled, and its parent is never left waiting.
#[test]
fn a_helper_whose_claim_ends_under_it_has_settled() {
    type EndClaim = fn(&ItemId) -> Command;
    let ways: [(&str, EndClaim); 3] = [
        ("released", |item| Command::ItemRelease(ItemRelease { item: item.clone(), note: None })),
        ("dropped", |item| Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: item.clone(), note: "Not needed".into() })),
        ("parked", |item| Command::ItemPark(ItemPark { item: item.clone(), until: Some(i64::from(i32::MAX) * 1_000), event: None, epoch: None })),
    ];
    for (what, make) in ways {
        let mut j = joined(DAY);
        let (by, command) = (j.w.member(), make(&j.item));
        let applied = j.w.ok(by, command);
        j.settled(&applied.events, what);
    }

    let mut j = joined(DAY);
    let item = j.item.clone();
    let closed = j.w.close(&item, "Merged by hand");
    j.settled(&closed.events, "closed");

    let mut j = joined(30 * MINUTE);
    j.w.pass(HOUR);
    let ticked = j.w.tick();
    assert!(j.w.item(&j.item).claim.is_none(), "the premise: its lease lapsed");
    assert_eq!(wake_row(&j.w, &j.wake).state, WakeState::Pending, "the premise: the item's wake stays");
    j.settled(&ticked, "lapsed");

    // Taken over by another thread before the tick lapsed it.
    let mut j = joined(30 * MINUTE);
    let p = j.w.item(&j.item).project.expect("a project's");
    let other = j.w.thread(Some(&p), "Merge #841");
    j.w.pass(HOUR);
    let item = j.item.clone();
    let taken = j.w.claim(&other, &item, DAY).unwrap();
    j.settled(&taken.events, "taken over");
}

/// The wake an item closing on an event was filed with is not its worker's
/// to wait on: the helper's turn ended, its parent is told, who may be the
/// one to bring the event. A wake it set besides is, and so is the wake of a
/// wait of the item's, on that very event too.
#[test]
fn a_helper_whose_item_closes_on_an_event_has_settled_when_its_turn_ends() {
    let merged = || ClosesOn::Event { pattern: "pr.merged".into() };
    let (j, ended) = helper_ended(DAY, merged(), false);
    assert_eq!(wake_row(&j.w, &j.wake).event.as_deref(), Some("pr.merged"), "the premise: filed with its wake");
    assert_eq!(wake_row(&j.w, &j.wake).state, WakeState::Pending);
    j.settled(&ended, "its turn ended");

    let on_event = |event: &str| WaitOn::Event { pattern: event.into() };
    for other in ["none", "a wake", "a wait on the event it closes on"] {
        let (mut j, ended) = helper_ended(DAY, merged(), true);
        assert!(j.told(&ended).is_empty(), "it waits on a wake of its own: {ended:?}");
        let (by, item) = (World::agent(&j.helper), j.item.clone());
        let clear = match other {
            "a wake" => Some(Command::WakeCancel(OnWake { wake: made(&j.w.ok(by, item_wake(&item, None, Some("ci.passed")))) })),
            "a wait on the event it closes on" => {
                let wait = NewWait { on: on_event("pr.merged"), stuck_after: None, when: None, on_skip: Default::default() };
                j.w.ok(by, Command::ItemWait(ItemWait { item: item.clone(), on: vec![wait], replace: false }));
                let on_it = j.w.store.all::<Wake>().unwrap().into_iter().filter(|wake| wake.state == WakeState::Pending && wake.event.as_deref() == Some("pr.merged")).count();
                assert_eq!(on_it, 2, "the premise: the wait's wake, beside the one it was filed with");
                Some(Command::WaitRemove(WaitRemove { waiter: Waiter::Item { item }, on: on_event("pr.merged") }))
            }
            _ => None,
        };
        let (by, wake) = (j.w.member(), j.wake.clone());
        let cancelled = j.w.ok(by, Command::WakeCancel(OnWake { wake }));
        if let Some(clear) = clear {
            assert!(j.told(&cancelled.events).is_empty(), "it still waits on {other}: {:?}", cancelled.events);
            let by = j.w.member();
            let cleared = j.w.ok(by, clear);
            j.settled(&cleared.events, other);
        } else {
            j.settled(&cancelled.events, "its own wake gone, the one its item closes on left");
        }
    }
}

/// Its item moved across a sealed wall from it, or it from its item, the
/// item's wake tells it nothing: it has settled.
#[test]
fn a_helper_walled_from_its_item_has_settled() {
    let mut j = joined(DAY);
    let vault = sealed_project(&mut j.w, "Vault");
    assert_eq!(thread_row(&j.w, &j.parent).waits_on_helpers, vec![j.helper.clone()], "the premise: another project's wall changes nothing");
    let (by, item) = (j.w.member(), j.item.clone());
    let moved = j.w.ok(by, Command::ItemMove(ItemMove { item, outcome: None, project: Some(vault), rank: None }));
    assert_eq!(wake_row(&j.w, &j.wake).state, WakeState::Pending, "the premise: the item's wake stays");
    j.settled(&moved.events, "its item moved behind a wall");

    let mut j = joined(DAY);
    let vault = sealed_project(&mut j.w, "Vault");
    let (by, thread) = (j.w.member(), j.helper.clone());
    j.w.ok(by, Command::ThreadMove(ThreadMove { thread, project: Some(vault) }));
    assert_eq!(wake_row(&j.w, &j.wake).state, WakeState::Pending, "the premise: the item's wake stays");
    assert!(thread_row(&j.w, &j.parent).waits_on_helpers.is_empty(), "its parent waits on it no more");
}

/// Its item's project put behind a sealed wall from it, or the compartment
/// that project is in sealed later: the same.
#[test]
fn a_helper_whose_items_project_is_sealed_has_settled() {
    for sealed_later in [false, true] {
        let what = format!("sealed later {sealed_later}");
        let mut j = joined(DAY);
        let other = j.w.project("Vault");
        let (by, item) = (j.w.member(), j.item.clone());
        j.w.ok(by, Command::ItemMove(ItemMove { item, outcome: None, project: Some(other.clone()), rank: None }));
        let by = j.w.member();
        let compartment: CompartmentId = made(&j.w.ok(by, Command::CompartmentCreate(CompartmentCreate { id: None, name: "The vault's".into(), sealed: !sealed_later })));
        let put_in = Command::ProjectSetCompartment(ProjectSetCompartment { project: other, compartment: Some(compartment.clone()) });
        let wall = if sealed_later {
            let by = j.w.member();
            j.w.ok(by, put_in);
            Command::CompartmentUpdate(CompartmentUpdate { compartment, name: None, sealed: Some(true) })
        } else {
            put_in
        };
        assert_eq!(thread_row(&j.w, &j.parent).waits_on_helpers, vec![j.helper.clone()], "{what}: the premise: no wall yet");
        let by = j.w.member();
        let walled = j.w.ok(by, wall);
        assert_eq!(wake_row(&j.w, &j.wake).state, WakeState::Pending, "{what}: the premise: the item's wake stays");
        assert_eq!(j.w.item(&j.item).claim.map(|c| c.thread), Some(j.helper.clone()), "{what}: the premise: still its claim");
        j.settled(&walled.events, &what);
    }
}

/// Its item's wake fired and told it nothing, its lease run out before any
/// tick lapsed it: no turn of its own comes, so it has settled there and then.
#[test]
fn a_helper_its_items_wake_fired_untold_has_settled() {
    let mut j = joined(30 * MINUTE);
    let (by, item) = (World::agent(&j.helper), j.item.clone());
    let id: WakeId = made(&j.w.ok(by, item_wake(&item, None, Some("ci.passed"))));
    let member = j.w.member();
    let pr = pr_thing(&mut j.w, member.clone(), "pr-843", Some("Bump the broker"));
    j.w.pass(HOUR);
    assert!(j.w.item(&j.item).claim.is_some(), "the premise: not lapsed yet");
    assert_eq!(thread_row(&j.w, &j.parent).waits_on_helpers, vec![j.helper.clone()], "the premise: still joined");
    let arrived = j.w.ok(member, ci_passed(&pr));
    assert_eq!(wake_row(&j.w, &id).state, WakeState::Fired);
    assert!(reached(&arrived.events, &j.helper).is_empty(), "{:?}", arrived.events);
    j.settled(&arrived.events, "its item's wake fired untold");
}
