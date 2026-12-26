//! Agents talk directly: a thread asks another thread of its project a
//! question, which reaches that thread's running turn as a steer does or
//! waits for it as a message; the answer comes back into the asking turn,
//! or to the asking thread as a message once that turn has ended. A
//! blocking question holds the asking turn up to a time it sets; one that
//! will not be answered comes back with why. Hive is not told, and is not
//! asked this way by its own project's threads: another open project's
//! thread that writes, its Hive or a worker (or the owner's thread outside
//! projects), asks it directly, never across a sealed compartment.
//!
//! Run with `cargo test -p pill-record --test helpers peer::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted {
        thread: thread.clone(),
        person_waiting: false,
        move_up_only_if_queued: false,
    })
}

fn ends(thread: &ThreadId, turn: &TurnId) -> Command {
    Command::HubTurnEnd(TurnEnd {
        thread: thread.clone(),
        turn: Some(turn.clone()),
        how: HowEnded::Completed,
        reason: None,
    })
}

fn ask(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadAskPeer(ThreadAskPeer {
        thread: thread.clone(),
        text: text.into(),
        blocking: false,
        wait: None,
    })
}

fn ask_and_wait(thread: &ThreadId, text: &str, wait: Option<Millis>) -> Command {
    Command::ThreadAskPeer(ThreadAskPeer {
        thread: thread.clone(),
        text: text.into(),
        blocking: true,
        wait,
    })
}

const MINUTE: Millis = 60_000;

fn answer(question: &str, text: &str) -> Command {
    Command::ThreadAnswerPeer(ThreadAnswerPeer {
        question: question.into(),
        text: text.into(),
    })
}

fn asked(applied: &Applied) -> String {
    match &applied.output {
        Output::PeerAsked { question } => question.clone(),
        other => panic!("asking gave {other:?}"),
    }
}

/// The thread writing the press kit wants to know which photos the thread
/// checking the quotes has cleared. That thread is working: the question
/// reaches its turn, and its answer comes back into the kit's turn. Asked
/// again once it is asleep, the question waits for it as a message and
/// wakes it; by the time it answers, the kit's turn is over, so the answer
/// waits for the kit as a message. Nothing of this reaches Hive.
#[test]
fn a_thread_asks_another_directly_and_the_answer_comes_back() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    w.hub(wants(&kit)).unwrap();
    w.hub(wants(&quotes)).unwrap();
    let kit_turn = row(&w, &kit).turn.unwrap();
    let quotes_turn = row(&w, &quotes).turn.unwrap();

    let applied = w.ok(
        World::agent(&kit),
        ask(&quotes, "Which photos have you cleared?"),
    );
    let question = asked(&applied);
    let event = events_of(&applied.events, EventKind::ThreadPeerAsked)[0];
    assert_eq!(event.row.id, quotes.to_string());
    assert_eq!(event.detail["turn"], serde_json::json!(quotes_turn));
    assert_eq!(event.detail["queued"], false);
    assert!(row(&w, &quotes).queued.is_empty());
    assert_eq!(row(&w, &quotes).peer_questions[0].from, kit);
    assert!(events_of(&applied.events, EventKind::HiveTold).is_empty());

    // Only the thread asked answers, once.
    assert!(matches!(
        w.refused(World::agent(&talk), answer(&question, "All of them")),
        Rejected::Invalid { .. }
    ));
    let back = w.ok(
        World::agent(&quotes),
        answer(&question, "The first four; the fifth has no release."),
    );
    let event = events_of(&back.events, EventKind::ThreadPeerAnswered)[0];
    assert_eq!(event.row.id, kit.to_string());
    assert_eq!(event.detail["turn"], serde_json::json!(kit_turn));
    assert_eq!(event.detail["queued"], false);
    assert!(row(&w, &kit).queued.is_empty());
    assert!(row(&w, &quotes).peer_questions.is_empty());
    assert!(matches!(
        w.refused(World::agent(&quotes), answer(&question, "Again")),
        Rejected::Invalid { .. }
    ));

    // Asleep: the question waits as a message; the answer, after the
    // asking turn is over, waits for the asker the same way.
    w.hub(ends(&quotes, &quotes_turn)).unwrap();
    let applied = w.ok(World::agent(&kit), ask(&quotes, "And the captions?"));
    let question = asked(&applied);
    let event = events_of(&applied.events, EventKind::ThreadPeerAsked)[0];
    assert_eq!(
        (event.detail["queued"].clone(), event.detail["turn"].clone()),
        (serde_json::json!(true), serde_json::Value::Null)
    );
    let waiting = row(&w, &quotes).queued;
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].by, World::agent(&kit));
    // A question it does not hold is not answered in its place.
    assert!(matches!(
        w.refused(
            World::agent(&quotes),
            answer("01JD0000000000000000000000", "Yes")
        ),
        Rejected::Invalid { .. }
    ));
    // The kit's turn ends and a new one starts: the answer is for the turn
    // that asked, so it waits as a message rather than entering the new one.
    w.hub(ends(&kit, &kit_turn)).unwrap();
    w.hub(wants(&kit)).unwrap();
    assert_ne!(row(&w, &kit).turn, Some(kit_turn.clone()));
    let back = w.ok(World::agent(&quotes), answer(&question, "Not yet."));
    let event = events_of(&back.events, EventKind::ThreadPeerAnswered)[0];
    assert_eq!(event.detail["queued"], true);
    assert_eq!(event.detail["turn"], serde_json::Value::Null);
    let waiting = row(&w, &kit).queued;
    assert_eq!(waiting.len(), 1);
    // Framed with the question it answers and who answered it; the event
    // keeps the bare answer.
    let said = waiting[0].text.as_str();
    assert!(said.contains(&question) && said.contains(quotes.as_str()) && said.ends_with("Not yet."), "{said}");
    assert_eq!(event.detail["text"], "Not yet.");
}

/// Who asks whom: a thread asks, not the member; not itself; any thread of
/// the workspace, in any project or none; not Hive, which is asked with an
/// ask; not an archived thread. An answer to a thread that is gone is
/// skipped.
#[test]
fn a_peer_question_is_between_two_threads_of_a_project() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    let elsewhere = w.project("The office move");
    let boxes = w.thread(Some(&elsewhere), "Boxes");
    let loose = w.thread(None, "Plan a trip");

    let refused = w.refused(w.member(), ask(&quotes, "Done yet?"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused}");
    assert!(matches!(
        w.refused(World::agent(&kit), ask(&kit, "Done yet?")),
        Rejected::Invalid { .. }
    ));
    assert!(matches!(
        w.refused(World::agent(&kit), ask(&quotes, " ")),
        Rejected::Invalid { .. }
    ));
    for other in [&boxes, &loose] {
        let asked = w.ok(World::agent(&kit), ask(other, "Done yet?"));
        assert!(
            matches!(asked.output, Output::PeerAsked { .. }),
            "{:?}",
            asked.output
        );
    }
    let refused = w.refused(World::agent(&kit), ask(&talk, "Which printer?"));
    assert!(refused.to_string().contains("ask.raise"), "{refused}");
    // Hive asks a thread of its project directly.
    let from_hive = asked(&w.ok(World::agent(&talk), ask(&kit, "How far along?")));
    w.ok(World::agent(&kit), answer(&from_hive, "Half done."));

    let question = asked(&w.ok(World::agent(&kit), ask(&quotes, "Done yet?")));
    w.ok(
        w.member(),
        Command::ThreadArchive(OnThread {
            thread: kit.clone(),
        }),
    );
    assert!(matches!(
        w.ok(World::agent(&quotes), answer(&question, "Yes")).output,
        Output::Skipped { .. }
    ));
    assert!(matches!(
        w.refused(World::agent(&quotes), ask(&kit, "Still there?")),
        Rejected::Conflict { .. }
    ));
}

/// The kit's turn cannot go on without knowing which photos are cleared:
/// it asks and waits five minutes, shown as waiting on the quotes thread.
/// The answer comes in two minutes and the wait ends with it. Asked again,
/// the quotes thread is slow: after five minutes the turn goes on told
/// there is no answer yet, and the answer that comes later still arrives.
/// A wait is for a running turn, one at a time, for more than nothing.
#[test]
fn a_blocking_question_holds_the_turn_up_to_its_time() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    let captions = w.thread(Some(&launch), "Write the captions");

    // Only a running turn waits, for more than nothing.
    let refused = w.refused(
        World::agent(&kit),
        ask_and_wait(&quotes, "Which photos?", Some(5 * MINUTE)),
    );
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused}");
    w.hub(wants(&kit)).unwrap();
    w.hub(wants(&quotes)).unwrap();
    let kit_turn = row(&w, &kit).turn.unwrap();
    for wait in [Some(0), Some(-MINUTE)] {
        assert!(matches!(
            w.refused(
                World::agent(&kit),
                ask_and_wait(&quotes, "Which photos?", wait)
            ),
            Rejected::Invalid { .. }
        ));
    }
    let mut not_blocking = ask(&quotes, "Which photos?");
    if let Command::ThreadAskPeer(a) = &mut not_blocking {
        a.wait = Some(MINUTE);
    }
    assert!(matches!(
        w.refused(World::agent(&kit), not_blocking),
        Rejected::Invalid { .. }
    ));

    let question = asked(&w.ok(
        World::agent(&kit),
        ask_and_wait(&quotes, "Which photos are cleared?", Some(5 * MINUTE)),
    ));
    let waits = row(&w, &kit).waiting_on.unwrap();
    assert_eq!(
        (waits.question.as_str(), &waits.thread, waits.until),
        (question.as_str(), &quotes, w.now + 5 * MINUTE)
    );
    // One wait at a time.
    assert!(matches!(
        w.refused(
            World::agent(&kit),
            ask_and_wait(&captions, "Which font?", Some(MINUTE))
        ),
        Rejected::Conflict { .. }
    ));
    w.pass(2 * MINUTE);
    assert!(events_of(&w.tick(), EventKind::ThreadPeerWaited).is_empty());
    let back = w.ok(World::agent(&quotes), answer(&question, "The first four."));
    let event = events_of(&back.events, EventKind::ThreadPeerAnswered)[0];
    assert_eq!(
        (event.detail["waited"].clone(), event.detail["turn"].clone()),
        (serde_json::json!(true), serde_json::json!(kit_turn))
    );
    assert_eq!(row(&w, &kit).waiting_on, None);

    // No answer in time: the turn goes on; the answer still arrives.
    let slow = asked(&w.ok(
        World::agent(&kit),
        ask_and_wait(&quotes, "And the captions?", Some(5 * MINUTE)),
    ));
    w.pass(5 * MINUTE);
    let events = w.tick();
    let waited = events_of(&events, EventKind::ThreadPeerWaited);
    assert_eq!(waited.len(), 1);
    assert_eq!(waited[0].row.id, kit.to_string());
    assert_eq!(waited[0].detail["why"], "no answer yet");
    assert_eq!(row(&w, &kit).waiting_on, None);
    assert_eq!(row(&w, &quotes).peer_questions.len(), 1);
    assert!(events_of(&w.tick(), EventKind::ThreadPeerWaited).is_empty());
    let late = w.ok(World::agent(&quotes), answer(&slow, "Done now."));
    let event = events_of(&late.events, EventKind::ThreadPeerAnswered)[0];
    assert_eq!(
        (
            event.detail["waited"].clone(),
            event.detail["queued"].clone()
        ),
        (serde_json::json!(false), serde_json::json!(false))
    );
    assert_eq!(event.detail["turn"], serde_json::json!(kit_turn));
}

/// A question that will not be answered comes back with why: the thread
/// asked ends its turn without answering, is archived, is removed, or is
/// stuck; and a thread held by a blocking ask of its own cannot answer at
/// all. A wait for it ends when it comes back.
#[test]
fn a_question_that_will_not_be_answered_comes_back_with_why() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let names = [
        "Check the quotes",
        "Order the prints",
        "Book the venue",
        "Draft the invite",
        "Wait for the budget",
    ];
    let others: Vec<ThreadId> = names
        .iter()
        .map(|title| w.thread(Some(&launch), title))
        .collect();
    let (quotes, prints, venue, invite, budget) =
        (&others[0], &others[1], &others[2], &others[3], &others[4]);
    w.hub(wants(&kit)).unwrap();
    for thread in [quotes, invite] {
        w.hub(wants(thread)).unwrap();
    }
    let kit_turn = row(&w, &kit).turn.unwrap();
    let came_back = |events: &[Event]| -> Vec<(String, String, bool)> {
        events_of(events, EventKind::ThreadPeerUnanswered)
            .into_iter()
            .map(|e| {
                (
                    e.detail["question"].as_str().unwrap().to_owned(),
                    e.detail["text"].as_str().unwrap().to_owned(),
                    e.detail["waited"].as_bool().unwrap(),
                )
            })
            .collect()
    };

    // Its turn ends without an answer; the kit was waiting for it.
    let q1 = asked(&w.ok(
        World::agent(&kit),
        ask_and_wait(quotes, "Which photos?", Some(5 * MINUTE)),
    ));
    let quotes_turn = row(&w, quotes).turn.unwrap();
    let ended = w.hub(ends(quotes, &quotes_turn)).unwrap();
    let back = came_back(&ended.events);
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].0, q1);
    assert!(back[0].1.contains("its turn ended"), "{}", back[0].1);
    assert!(back[0].2);
    assert_eq!(row(&w, &kit).waiting_on, None);
    assert!(row(&w, quotes).peer_questions.is_empty());

    // Archived, and removed.
    let q2 = asked(&w.ok(World::agent(&kit), ask(prints, "How many?")));
    let archived = w.ok(
        w.member(),
        Command::ThreadArchive(OnThread {
            thread: prints.clone(),
        }),
    );
    assert_eq!(came_back(&archived.events)[0].0, q2);
    assert!(came_back(&archived.events)[0].1.contains("archived"));
    let q3 = asked(&w.ok(World::agent(&kit), ask(venue, "Which room?")));
    let removed = w.ok(
        w.member(),
        Command::ThreadRemove(OnThread { thread: venue.clone() }.into()),
    );
    assert_eq!(came_back(&removed.events)[0].0, q3);
    assert!(came_back(&removed.events)[0].1.contains("removed"));

    // Stuck.
    let q4 = asked(&w.ok(World::agent(&kit), ask(invite, "Which date?")));
    let invite_turn = row(&w, invite).turn.unwrap();
    let on_turn = || OnTurn {
        thread: invite.clone(),
        turn: invite_turn.clone(),
        reason: Some("the decision model judged it stuck".into()),
    };
    w.hub(Command::HubNudged(on_turn())).unwrap();
    let stuck = w.hub(Command::HubStuck(on_turn())).unwrap();
    assert_eq!(came_back(&stuck.events)[0].0, q4);
    assert!(came_back(&stuck.events)[0].1.contains("stuck"));

    // Held by an ask of its own: it cannot answer, and the asker is told.
    let mut own = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(budget.clone()),
        to: None,
        title: "Is there a budget?".into(),
        attachments: Vec::new(),
        blocking: true,
        gate: None,
        gates: Vec::new(),
        parts: Vec::new(),
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    };
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    own.parts = vec![serde_json::from_value(part).unwrap()];
    w.ok(World::agent(budget), Command::AskRaise(own));
    let refused = w.refused(World::agent(&kit), ask(budget, "How much?"));
    assert!(refused.to_string().contains("cannot answer"), "{refused}");

    // What came back while the kit's turn ran went into that turn.
    assert!(row(&w, &kit).queued.is_empty());
    assert_eq!(row(&w, &kit).turn, Some(kit_turn));
}

fn says(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

/// The hub hands the turn `wants` started its first queued message, as it
/// does when it sends the turn to its node: that message is the turn's own.
fn takes_head(w: &mut World, thread: &ThreadId) -> TurnId {
    w.hub(wants(thread)).unwrap();
    let now = row(w, thread);
    let turn = now.turn.clone().expect("a turn runs");
    let message = now.queued.first().map(|m| m.id.clone());
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn: turn.clone(), node: None, harness: None, model: None, after: None, place: None, message, sandbox_provider: None, sandbox_workspace: None, in_vm: false })).unwrap();
    turn
}

fn queued_ids(w: &World, thread: &ThreadId) -> Vec<String> {
    row(w, thread).queued.into_iter().map(|m| m.id).collect()
}

fn open_ids(w: &World, thread: &ThreadId) -> Vec<String> {
    row(w, thread).peer_questions.into_iter().map(|q| q.id).collect()
}

/// B51: a question queued behind a member's message, or behind another
/// question, is that thread's to answer in a turn of its own: the turn the
/// member's message runs does not give it back as it ends. Answered early,
/// its copy in the queue goes with it, so it is never delivered after; a
/// question given back takes its copy along too. The running turn's own
/// message stays for the hub to take out.
#[test]
fn a_queued_question_waits_for_its_own_turn_and_leaves_no_stray_copy() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    w.hub(wants(&kit)).unwrap();

    // A member's message, then a question, wait for the quotes thread.
    w.ok(w.member(), says(&quotes, "Check the CEO's quote"));
    let q1 = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos?")));
    assert_eq!(queued_ids(&w, &quotes).len(), 2);
    // The member's message runs, and its turn ends: the question is not
    // given back, and still waits.
    let turn = takes_head(&mut w, &quotes);
    let ended = w.hub(ends(&quotes, &turn)).unwrap();
    assert!(events_of(&ended.events, EventKind::ThreadPeerUnanswered).is_empty(), "not given back before its own turn");
    assert_eq!(open_ids(&w, &quotes), vec![q1.clone()]);
    assert!(queued_ids(&w, &quotes).contains(&q1));
    // Its own turn: its node takes it (the hub takes it out of the queue,
    // and it stays open while the turn runs) and, unanswered, it is given
    // back as that turn ends.
    w.hub(Command::HubQueuedSent(QueuedOne { thread: quotes.clone(), message: queued_ids(&w, &quotes)[0].clone() })).unwrap();
    let turn = takes_head(&mut w, &quotes);
    assert_eq!(row(&w, &quotes).turn_message.as_deref(), Some(q1.as_str()));
    let taken = w.hub(Command::HubQueuedSent(QueuedOne { thread: quotes.clone(), message: q1.clone() })).unwrap();
    assert!(events_of(&taken.events, EventKind::ThreadPeerUnanswered).is_empty(), "its own turn runs it");
    assert_eq!(open_ids(&w, &quotes), vec![q1.clone()]);
    let ended = w.hub(ends(&quotes, &turn)).unwrap();
    let back = events_of(&ended.events, EventKind::ThreadPeerUnanswered);
    assert_eq!((back.len(), back[0].detail["question"].as_str()), (1, Some(q1.as_str())));
    assert!(open_ids(&w, &quotes).is_empty());
    assert!(queued_ids(&w, &quotes).is_empty());

    // Two questions wait at rest. The first runs; the second is answered
    // in that turn, early: its copy goes, and nothing comes back as the
    // turn ends.
    let q2 = asked(&w.ok(World::agent(&kit), ask(&quotes, "And the captions?")));
    let q3 = asked(&w.ok(World::agent(&kit), ask(&quotes, "And the credits?")));
    let turn = takes_head(&mut w, &quotes);
    w.ok(World::agent(&quotes), answer(&q3, "Credits are done."));
    assert_eq!(queued_ids(&w, &quotes), vec![q2.clone()], "the answered question's copy is gone; the turn's own stays");
    w.ok(World::agent(&quotes), answer(&q2, "Captions too."));
    assert_eq!(queued_ids(&w, &quotes), vec![q2.clone()], "the running turn's own message is the hub's to take out");
    let ended = w.hub(ends(&quotes, &turn)).unwrap();
    assert!(events_of(&ended.events, EventKind::ThreadPeerUnanswered).is_empty());

    // Given back on archive: its copy goes with it.
    w.hub(Command::HubQueuedSent(QueuedOne { thread: quotes.clone(), message: q2.clone() })).unwrap();
    let q4 = asked(&w.ok(World::agent(&kit), ask(&quotes, "Anything else?")));
    assert_eq!(queued_ids(&w, &quotes), vec![q4.clone()]);
    let archived = w.ok(w.member(), Command::ThreadArchive(OnThread { thread: quotes.clone() }));
    assert_eq!(events_of(&archived.events, EventKind::ThreadPeerUnanswered).len(), 1);
    assert!(queued_ids(&w, &quotes).is_empty(), "no stray copy of a question given back");
    assert!(row(&w, &kit).queued.is_empty(), "the kit's turn ran: it was told in its turn");
}

fn withdraws(asker: &ThreadId, question: &str) -> Command {
    Command::HubCancelPeer(CancelPeer { asker: asker.clone(), question: question.into(), reason: Some("found it myself".into()) })
}

/// Detachable Ops Phase 3a: the asker withdraws a question it asked
/// (`op_cancel` of its `pa_` handle, `hub.cancel_peer`). Waiting at rest in
/// the peer's queue, it leaves the queue and the peer's open questions;
/// while the peer's turn runs it, it leaves the open questions alone (the
/// running turn's own message stays for the hub to take out) and is not
/// given back again as that turn ends. A blocking wait on it ends. Each
/// comes back unanswered marked `self_cancelled`, never queued into the
/// asker. Another thread's withdrawal, or one not open, is no question.
#[test]
fn a_question_its_asker_withdraws_leaves_the_peer_and_comes_back_self_cancelled() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    let captions = w.thread(Some(&launch), "Write the captions");
    w.hub(wants(&kit)).unwrap();
    let back_of = |applied: &Applied| events_of(&applied.events, EventKind::ThreadPeerUnanswered).into_iter().cloned().collect::<Vec<_>>();

    // Queued at rest, behind the member's message.
    w.ok(w.member(), says(&quotes, "Check the CEO's quote"));
    let q1 = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos?")));
    assert!(queued_ids(&w, &quotes).contains(&q1));
    assert!(matches!(w.hub(withdraws(&quotes, &q1)).unwrap_err(), Rejected::NotFound { .. }), "only its asker withdraws it");
    let withdrawn = w.hub(withdraws(&kit, &q1)).unwrap();
    assert!(!queued_ids(&w, &quotes).contains(&q1) && open_ids(&w, &quotes).is_empty(), "off the peer's queue and open questions");
    let left = events_of(&withdrawn.events, EventKind::ThreadQueuedCancelled);
    assert_eq!((left.len(), left[0].detail["message"].as_str()), (1, Some(q1.as_str())));
    let back = back_of(&withdrawn);
    assert_eq!((back.len(), back[0].row.id.as_str()), (1, kit.as_str()));
    let detail = &back[0].detail;
    assert_eq!((detail["question"].as_str(), detail["self_cancelled"].as_bool(), detail["queued"].as_bool(), detail["waited"].as_bool()), (Some(q1.as_str()), Some(true), Some(false), Some(false)), "{detail}");
    assert_eq!(detail["by"], serde_json::json!(quotes));
    assert_eq!(detail["text"], "Withdrawn by the asker: found it myself");
    assert!(row(&w, &kit).queued.is_empty(), "never queued into the asker");
    assert!(matches!(w.hub(withdraws(&kit, &q1)).unwrap_err(), Rejected::NotFound { .. }), "no longer open");

    // The peer's turn runs it: its open question goes, its turn's own
    // message stays, and its end gives nothing back.
    let q2 = asked(&w.ok(World::agent(&kit), ask(&captions, "Which font?")));
    let turn = takes_head(&mut w, &captions);
    assert_eq!(row(&w, &captions).turn_message.as_deref(), Some(q2.as_str()));
    let withdrawn = w.hub(withdraws(&kit, &q2)).unwrap();
    assert!(open_ids(&w, &captions).is_empty());
    assert_eq!(queued_ids(&w, &captions), vec![q2.clone()], "the running turn's own message is the hub's to take out");
    assert!(events_of(&withdrawn.events, EventKind::ThreadQueuedCancelled).is_empty());
    assert_eq!(back_of(&withdrawn)[0].detail["self_cancelled"], true);
    let ended = w.hub(ends(&captions, &turn)).unwrap();
    assert!(back_of(&ended).is_empty(), "given back once only");

    // A blocking wait on it ends.
    let q3 = asked(&w.ok(World::agent(&kit), ask_and_wait(&quotes, "Which quote first?", Some(MINUTE))));
    assert_eq!(row(&w, &kit).waiting_on.map(|wait| wait.question), Some(q3.clone()));
    let withdrawn = w.hub(withdraws(&kit, &q3)).unwrap();
    assert!(row(&w, &kit).waiting_on.is_none(), "the asking turn waits no longer");
    assert_eq!(back_of(&withdrawn)[0].detail["waited"], true);
}

/// B51: a contact's conversation answers its contact and has no
/// `thread_answer_peer`: it is not asked, not even from the owner's side.
#[test]
fn a_contacts_conversation_is_not_asked() {
    let mut w = World::new();
    let plugin = PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:17".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let owner_phone = ChannelAddress { kind: "phone".into(), address: "+15550100".into() };
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(owner_phone), ..ChannelAdd::default() }));
    let place = w.place("Guests", 4);
    let maya = ChannelAddress { kind: "phone".into(), address: "+15550111".into() };
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", maya.clone(), "hi it's Maya", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == maya.address).unwrap().id;
    w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            messages: Vec::new(),
            change_access: false,
        }),
    );
    let conversation = |w: &World| w.store.all::<Thread>().unwrap().into_iter().find(|t| t.contact_conversation());
    if conversation(&w).is_none() {
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", maya, "are you there?", 2)));
    }
    let theirs = conversation(&w).expect("Maya's conversation").id;
    let owners = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread");

    let refused = w.refused(World::agent(&owners), ask(&theirs, "What did Maya want?"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused}");
    assert!(refused.to_string().contains("contact's conversation"), "{refused}");
    assert!(row(&w, &theirs).peer_questions.is_empty() && row(&w, &theirs).queued.iter().all(|m| !m.text.contains("What did Maya want?")));
}

fn ends_how(thread: &ThreadId, turn: &TurnId, how: HowEnded) -> Command {
    Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: Some(turn.clone()), how, reason: Some("the node refused it".into()) })
}

/// #2939 m1: a turn that fails before its node takes its message leaves
/// that message queued for the next try. When the message is a peer
/// question, the question stays open with it: it is not given back while
/// its copy waits to be delivered as a question nobody can answer. The next
/// try runs it, and it is answered as any other.
#[test]
fn a_turn_that_fails_to_start_keeps_its_own_question_open() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    w.hub(wants(&kit)).unwrap();
    let q1 = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos?")));
    assert_eq!(queued_ids(&w, &quotes), vec![q1.clone()]);

    // Its turn takes it, and fails before its node has it.
    let turn = takes_head(&mut w, &quotes);
    assert_eq!(row(&w, &quotes).turn_message.as_deref(), Some(q1.as_str()));
    let failed = w.hub(ends_how(&quotes, &turn, HowEnded::Failed)).unwrap();
    assert!(events_of(&failed.events, EventKind::ThreadPeerUnanswered).is_empty(), "not given back while its copy waits");
    assert_eq!(open_ids(&w, &quotes), vec![q1.clone()]);
    assert_eq!(queued_ids(&w, &quotes), vec![q1.clone()], "its message is still queued for the next try");

    // The next try runs it: answered, it reaches the kit.
    let turn = takes_head(&mut w, &quotes);
    assert_eq!(row(&w, &quotes).turn_message.as_deref(), Some(q1.as_str()));
    let taken = w.hub(Command::HubQueuedSent(QueuedOne { thread: quotes.clone(), message: q1.clone() })).unwrap();
    assert!(events_of(&taken.events, EventKind::ThreadPeerUnanswered).is_empty());
    let back = w.ok(World::agent(&quotes), answer(&q1, "The first four."));
    assert_eq!(events_of(&back.events, EventKind::ThreadPeerAnswered).len(), 1);
    let ended = w.hub(ends(&quotes, &turn)).unwrap();
    assert!(events_of(&ended.events, EventKind::ThreadPeerUnanswered).is_empty());
    assert!(open_ids(&w, &quotes).is_empty() && queued_ids(&w, &quotes).is_empty());
}

/// #2939 m1: the hub takes a turn's own message out of the queue once its
/// node has it, normally before the turn ends. When that comes only after
/// the end, the question stayed open with its copy; it goes back as the
/// copy leaves the queue, since no turn will run it now. A question still
/// queued that leaves before a turn began goes back the same way.
#[test]
fn a_question_whose_copy_leaves_after_its_turn_goes_back_then() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    w.hub(wants(&kit)).unwrap();
    let q1 = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos?")));
    let turn = takes_head(&mut w, &quotes);
    let ended = w.hub(ends(&quotes, &turn)).unwrap();
    assert!(events_of(&ended.events, EventKind::ThreadPeerUnanswered).is_empty());
    assert_eq!(open_ids(&w, &quotes), vec![q1.clone()]);
    let taken = w.hub(Command::HubQueuedSent(QueuedOne { thread: quotes.clone(), message: q1.clone() })).unwrap();
    let back = events_of(&taken.events, EventKind::ThreadPeerUnanswered);
    assert_eq!((back.len(), back[0].detail["question"].as_str()), (1, Some(q1.as_str())));
    assert!(back[0].detail["text"].as_str().unwrap().contains("its turn ended"));
    assert!(open_ids(&w, &quotes).is_empty() && queued_ids(&w, &quotes).is_empty());
    // Back into the kit's turn, which still runs: nothing waits for it.
    assert!(row(&w, &kit).queued.is_empty());
}

/// A turn admitted but not yet said of by the hub (`turn_unsaid`) may be
/// taking the head of its queue. Its node having that head (`queued_sent`
/// with no `turn_started` before it) runs the question: it stays open for
/// the turn to answer, and the turn is said of now.
#[test]
fn an_unsaid_turn_whose_node_has_the_head_question_keeps_it_open() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    w.hub(wants(&kit)).unwrap();
    let q1 = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos?")));
    w.hub(wants(&quotes)).unwrap();
    let now = row(&w, &quotes);
    assert_eq!((&now.state, now.turn_message.as_deref(), now.turn_unsaid), (&ThreadState::Running, None, true), "the premise: admitted, unsaid");
    assert_eq!(now.may_take(), Some(q1.as_str()));
    let taken = w.hub(Command::HubQueuedSent(QueuedOne { thread: quotes.clone(), message: q1.clone() })).unwrap();
    assert!(events_of(&taken.events, EventKind::ThreadPeerUnanswered).is_empty(), "the turn runs it: not given back");
    assert_eq!(open_ids(&w, &quotes), vec![q1.clone()]);
    let now = row(&w, &quotes);
    assert!(now.queued.is_empty() && !now.turn_unsaid, "the node has it: nothing queued is the turn's now");
}

/// The same unsaid turn, its node sent a message from further back: the
/// head may still be what the turn takes, so the turn stays unsaid and its
/// head the turn's; sent after, the head question stays open too.
#[test]
fn an_unsaid_turn_whose_node_has_a_later_message_keeps_its_head() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    w.hub(wants(&kit)).unwrap();
    let q1 = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos?")));
    let q2 = asked(&w.ok(World::agent(&kit), ask(&quotes, "And the captions?")));
    w.hub(wants(&quotes)).unwrap();
    assert_eq!(queued_ids(&w, &quotes), vec![q1.clone(), q2.clone()]);
    w.hub(Command::HubQueuedSent(QueuedOne { thread: quotes.clone(), message: q2.clone() })).unwrap();
    let now = row(&w, &quotes);
    assert!(now.turn_unsaid, "a later message sent says nothing of the head");
    assert_eq!(now.may_take(), Some(q1.as_str()), "the head is still the turn's: nothing joins or tells into it");
    let taken = w.hub(Command::HubQueuedSent(QueuedOne { thread: quotes.clone(), message: q1.clone() })).unwrap();
    assert!(events_of(&taken.events, EventKind::ThreadPeerUnanswered).is_empty(), "the turn runs the head");
    assert!(open_ids(&w, &quotes).contains(&q1));
    assert!(!row(&w, &quotes).turn_unsaid);
}

/// #2818 N1: a project stopped parks its threads that are not kept. A
/// parked thread answers no peer question and waits on none: what it was
/// asked goes back to its askers with why, its copies in the queue with
/// it, and a blocking wait of its own ends, as when it is archived or
/// removed. A question it asked elsewhere stays open, and its answer waits
/// for it as a message, framed as any answer is.
#[test]
fn a_stopped_project_gives_back_its_parked_threads_questions() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let press = w.project("Press");
    let kit = w.thread(Some(&press), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    let drafts = w.thread(Some(&launch), "Draft the post");
    let notes = w.thread(Some(&launch), "Keep the notes");
    for t in [&kit, &quotes, &drafts, &notes] {
        w.hub(wants(t)).unwrap();
        assert_eq!(row(&w, t).state, ThreadState::Running);
    }
    // The quotes thread is at rest: questions to it wait in its queue.
    let quotes_turn = row(&w, &quotes).turn.unwrap();
    w.hub(ends(&quotes, &quotes_turn)).unwrap();
    let from_press = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos?")));
    let from_launch = asked(&w.ok(World::agent(&notes), ask(&quotes, "Which captions?")));
    assert_eq!(queued_ids(&w, &quotes), vec![from_press.clone(), from_launch.clone()]);
    // The drafts thread waits on the kit, in a project that goes on.
    let to_press = asked(&w.ok(World::agent(&drafts), ask_and_wait(&kit, "Is the kit ready?", Some(5 * MINUTE))));
    assert!(row(&w, &drafts).waiting_on.is_some());

    let stopped = w.ok(
        w.member(),
        Command::ProjectStop(ProjectPause { project: launch.clone(), reason: "Not now".into(), keep: Keep::default() }),
    );
    for t in [&quotes, &drafts, &notes] {
        assert_eq!(row(&w, t).state, ThreadState::Parked);
    }
    let back = events_of(&stopped.events, EventKind::ThreadPeerUnanswered);
    let mut ids: Vec<&str> = back.iter().map(|e| e.detail["question"].as_str().unwrap()).collect();
    ids.sort();
    let mut want = vec![from_press.as_str(), from_launch.as_str()];
    want.sort();
    assert_eq!(ids, want, "both questions go back");
    assert!(back.iter().all(|e| e.detail["text"].as_str().unwrap().contains("its project was stopped")));
    assert!(open_ids(&w, &quotes).is_empty(), "no question stays open on a parked thread");
    assert!(queued_ids(&w, &quotes).is_empty(), "no stray copy of a question given back");
    // The kit still runs the turn that asked: told in it.
    let to_kit = back.iter().find(|e| e.detail["question"] == from_press.as_str()).unwrap();
    assert_eq!((to_kit.row.id.as_str(), to_kit.detail["queued"].as_bool()), (kit.as_str(), Some(false)));
    // The notes thread ran when the project stopped, and was parked with
    // it before any question went back: it is told as a parked thread, by
    // a message that waits for it, never into the turn that is gone.
    let to_notes = back.iter().find(|e| e.detail["question"] == from_launch.as_str()).unwrap();
    assert_eq!((to_notes.row.id.as_str(), to_notes.detail["queued"].as_bool()), (notes.as_str(), Some(true)));
    let waiting = row(&w, &notes).queued;
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].text, format!("Your question `{from_launch}` came back: No answer from {quotes}: its project was stopped"));
    // The drafts thread's wait ended; its question stays open on the kit.
    assert!(row(&w, &drafts).waiting_on.is_none());
    assert_eq!(open_ids(&w, &kit), vec![to_press.clone()]);
    let answered = w.ok(World::agent(&kit), answer(&to_press, "Yes, it is."));
    let event = events_of(&answered.events, EventKind::ThreadPeerAnswered)[0];
    assert_eq!((event.detail["queued"].as_bool(), event.detail["waited"].as_bool()), (Some(true), Some(false)));
    let waiting = row(&w, &drafts).queued;
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].text, format!("Thread {kit} answered your question `{to_press}`:\n\nYes, it is."));
}

/// #2939 m2: a question given back unanswered is worded the same whether
/// the asking turn is told (the hub's steer) or it waits for the asker as
/// a message.
#[test]
fn an_unanswered_question_is_worded_as_the_turn_is_told_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    w.hub(wants(&kit)).unwrap();
    let kit_turn = row(&w, &kit).turn.unwrap();
    w.hub(wants(&quotes)).unwrap();
    let q = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos?")));
    w.hub(ends(&kit, &kit_turn)).unwrap();
    let quotes_turn = row(&w, &quotes).turn.unwrap();
    w.hub(ends(&quotes, &quotes_turn)).unwrap();
    let waiting = row(&w, &kit).queued;
    assert_eq!(waiting.len(), 1);
    let said = format!("No answer from {quotes}: its turn ended");
    assert_eq!(waiting[0].text, pill_record::peer_answer_text(&q, quotes.as_str(), false, &said));
    assert_eq!(waiting[0].text, format!("Your question `{q}` came back: {said}"));
}

/// #4042 P2: a question left queued by a turn that failed to start, then
/// taken off the queue by hand, is answered in no turn: it goes back to its
/// asker, with why, and nothing of it is left open or queued.
#[test]
fn a_question_taken_off_the_queue_goes_back() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    w.hub(wants(&kit)).unwrap();
    let q1 = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos?")));
    let turn = takes_head(&mut w, &quotes);
    w.hub(ends_how(&quotes, &turn, HowEnded::Failed)).unwrap();
    assert_eq!((open_ids(&w, &quotes), queued_ids(&w, &quotes)), (vec![q1.clone()], vec![q1.clone()]));

    let cancelled = w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: quotes.clone(), message: q1.clone() }));
    let back = events_of(&cancelled.events, EventKind::ThreadPeerUnanswered);
    assert_eq!((back.len(), back[0].detail["question"].as_str()), (1, Some(q1.as_str())));
    assert_eq!(back[0].row.id, kit.to_string());
    assert!(back[0].detail["text"].as_str().unwrap().contains("it was taken off the queue"));
    assert!(open_ids(&w, &quotes).is_empty(), "no question left open");
    assert!(queued_ids(&w, &quotes).is_empty(), "nor queued");
    // The kit's turn still runs: told in it.
    assert!(row(&w, &kit).queued.is_empty());
}

// ------------------------------------------------- Hive to Hive, across projects

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn sealed_compartment(w: &mut World, name: &str, projects: &[&ProjectId]) {
    let compartment: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": name, "sealed": true }))));
    for project in projects {
        w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": project, "compartment": compartment })));
    }
}

fn discuss(project: &ProjectId, title: &str) -> Command {
    Command::DiscussionCreate(DiscussionCreate {
        project: project.clone(),
        title: title.into(),
        first_message: "Can we line up the launch dates?".into(),
        mentions: Vec::new(),
        from_thread: None,
    })
}

const GHOST: &str = "01JD0000000000000000000000";

/// A refusal that reads, word for word, as one for a row that is not there.
fn reads_as_missing(refused: &Rejected, given: &str, missing: &Rejected, ghost: &str, what: &str) {
    assert!(matches!(refused, Rejected::NotFound { .. }), "{what}: {refused:?}");
    assert_eq!(
        format!("{refused} | {refused:?}").replace(given, "<id>"),
        format!("{missing} | {missing:?}").replace(ghost, "<id>"),
        "{what}: a walled row and a missing one read apart"
    );
}

/// One project's Hive coordinates with another open project's Hive
/// directly: it asks, without and with waiting, and the answer comes back.
/// The owner's thread outside projects asks a Hive directly too. A
/// project's own threads still ask their Hive with an ask, and another
/// project's worker never asks it this way.
#[test]
fn a_hive_asks_another_projects_hive_directly() {
    let mut w = World::new();
    let marketing = w.project("Marketing");
    let engineering = w.project("Engineering");
    let eng_hive = w.hive(&engineering);
    let mkt_hive = w.hive(&marketing);
    let page = w.thread(Some(&engineering), "Build the launch page");
    let post = w.thread(Some(&marketing), "Write the launch post");
    let owner = w.thread(None, "Plan the week");

    // Without waiting, and the answer comes back to the asking Hive.
    let applied = w.ok(World::agent(&eng_hive), ask(&mkt_hive, "Can the post go out Monday?"));
    let question = asked(&applied);
    let event = events_of(&applied.events, EventKind::ThreadPeerAsked)[0];
    assert_eq!(event.detail["project"], serde_json::json!(marketing));
    assert_eq!(event.detail["from_project"], serde_json::json!(engineering));
    assert_eq!(row(&w, &mkt_hive).peer_questions[0].from, eng_hive);
    let back = w.ok(World::agent(&mkt_hive), answer(&question, "Monday works."));
    let event = events_of(&back.events, EventKind::ThreadPeerAnswered)[0];
    assert_eq!(event.row.id, eng_hive.to_string());
    assert!(row(&w, &mkt_hive).peer_questions.is_empty());

    // Waiting: the asking Hive's running turn holds for the answer.
    w.hub(wants(&eng_hive)).unwrap();
    let question = asked(&w.ok(World::agent(&eng_hive), ask_and_wait(&mkt_hive, "And the banner?", Some(5 * MINUTE))));
    assert_eq!(row(&w, &eng_hive).waiting_on.as_ref().map(|wait| wait.thread.clone()), Some(mkt_hive.clone()));
    w.ok(World::agent(&mkt_hive), answer(&question, "Ready Friday."));
    assert!(row(&w, &eng_hive).waiting_on.is_none(), "the answer ends the wait");

    // And the other way round.
    let question = asked(&w.ok(World::agent(&mkt_hive), ask(&eng_hive, "Is the page live?")));
    w.ok(World::agent(&eng_hive), answer(&question, "Tomorrow."));

    // The owner's thread outside projects asks a Hive directly.
    let question = asked(&w.ok(World::agent(&owner), ask(&mkt_hive, "What ships this week?")));
    w.ok(World::agent(&mkt_hive), answer(&question, "The launch post."));

    // A project's own thread asks its Hive with an ask, as before.
    let refused = w.refused(World::agent(&post), ask(&mkt_hive, "May I widen the scope?"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(refused.to_string().contains("a question for Hive is an ask: use ask.raise"), "{refused}");
    // Another project's worker asks it directly too (HM-10): what bears
    // on another project is told to its Hive, never routed round it.
    let question = asked(&w.ok(World::agent(&page), ask(&mkt_hive, "Who approves?")));
    w.ok(World::agent(&mkt_hive), answer(&question, "The marketing lead."));
}

/// A project running several Hive threads (a merge train beside a
/// coordinator) coordinates among them directly: one Hive thread asks a peer
/// Hive thread of its own project, without and with waiting, and the answer
/// comes back. An ask would reach the owner's Inbox, not the peer. The
/// project's workers still ask their Hive with an ask, and the hidden
/// check-in still answers no peer question, even from its own project's Hive.
#[test]
fn a_hive_asks_a_peer_hive_of_its_own_project_directly() {
    let mut w = World::new();
    w.place("The office machine", 4);
    let marketing = w.project("Marketing");
    let coordinator = w.hive(&marketing);
    let merge_train = w.discussion(&marketing, "Merge train");
    let worker = w.thread(Some(&marketing), "Print the flyers");
    assert_ne!(coordinator, merge_train);
    let hive_role = w.project_role(&marketing, ProjectRole::Hive);
    assert_eq!(row(&w, &merge_train).role.as_ref(), Some(&hive_role), "both are Hive threads");

    // Without waiting, and the answer comes back to the asking Hive thread.
    let applied = w.ok(World::agent(&coordinator), ask(&merge_train, "Is the flyer branch in the train?"));
    let question = asked(&applied);
    let event = events_of(&applied.events, EventKind::ThreadPeerAsked)[0];
    assert_eq!(event.detail["project"], serde_json::json!(marketing));
    assert_eq!(event.detail["from_project"], serde_json::json!(marketing));
    assert_eq!(row(&w, &merge_train).peer_questions[0].from, coordinator);
    let back = w.ok(World::agent(&merge_train), answer(&question, "Second in line."));
    let event = events_of(&back.events, EventKind::ThreadPeerAnswered)[0];
    assert_eq!(event.row.id, coordinator.to_string());
    assert!(row(&w, &merge_train).peer_questions.is_empty());

    // Waiting, and the other way round.
    w.hub(wants(&merge_train)).unwrap();
    let question = asked(&w.ok(World::agent(&merge_train), ask_and_wait(&coordinator, "May I merge it now?", Some(5 * MINUTE))));
    assert_eq!(row(&w, &merge_train).waiting_on.as_ref().map(|wait| wait.thread.clone()), Some(coordinator.clone()));
    w.ok(World::agent(&coordinator), answer(&question, "Yes."));
    assert!(row(&w, &merge_train).waiting_on.is_none(), "the answer ends the wait");

    // A Hive thread still does not ask itself.
    let refused = w.refused(World::agent(&coordinator), ask(&coordinator, "Am I here?"));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");

    // A worker of the project still asks its Hive with an ask.
    let refused = w.refused(World::agent(&worker), ask(&coordinator, "May I widen the scope?"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(refused.to_string().contains("a question for Hive is an ask: use ask.raise"), "{refused}");
    assert!(row(&w, &coordinator).peer_questions.is_empty());

    // The project's hidden check-in answers no peer question from its own Hive.
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    w.ok(
        World::agent(&worker),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(worker.clone()),
            to: None,
            title: "Matte or gloss?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    );
    let check_in = w.store.find::<Project>(marketing.as_str()).unwrap().unwrap().check_in.expect("a check-in");
    assert!(row(&w, &check_in).origin.is_hidden_hub(), "{check_in} is hidden");
    let refused = w.refused(World::agent(&coordinator), ask(&check_in, "Anything stalled?"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(refused.to_string().contains("a check-in thread does not answer peer questions"), "{refused}");
    assert!(row(&w, &check_in).peer_questions.is_empty());
}

/// A project's hidden check-in answers no peer question, even from another
/// project's Hive: it is the hub's, not a discussion.
#[test]
fn a_hive_does_not_ask_another_projects_check_in() {
    let mut w = World::new();
    w.place("The office machine", 4);
    let marketing = w.project("Marketing");
    let engineering = w.project("Engineering");
    let eng_hive = w.hive(&engineering);
    let worker = w.thread(Some(&marketing), "Print the flyers");
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    w.ok(
        World::agent(&worker),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(worker.clone()),
            to: None,
            title: "Matte or gloss?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    );
    let check_in = w.store.find::<Project>(marketing.as_str()).unwrap().unwrap().check_in.expect("a check-in");
    assert!(row(&w, &check_in).origin.is_hidden_hub(), "{check_in} is hidden");

    let refused = w.refused(World::agent(&eng_hive), ask(&check_in, "Can the post go out Monday?"));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(refused.to_string().contains("a check-in thread does not answer peer questions"), "{refused}");
    assert!(row(&w, &check_in).peer_questions.is_empty());
}

/// A sealed compartment walls Hives apart both ways: an open project's Hive
/// and a sealed one, and two sealed compartments' Hives, each read the
/// other as no thread at all, word for word as an id that names none.
#[test]
fn a_sealed_compartment_walls_hive_questions_both_ways() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let client_a = w.project("Client A");
    let client_b = w.project("Client B");
    sealed_compartment(&mut w, "A", &[&client_a]);
    sealed_compartment(&mut w, "B", &[&client_b]);
    let open_hive = w.hive(&launch);
    let a_hive = w.hive(&client_a);
    let b_hive = w.hive(&client_b);
    let ghost: ThreadId = format!("thr_{GHOST}").parse().unwrap();

    for (from, to, what) in [
        (&open_hive, &a_hive, "open Hive to a sealed Hive"),
        (&a_hive, &open_hive, "a sealed Hive to an open Hive"),
        (&a_hive, &b_hive, "a sealed Hive to another compartment's Hive"),
    ] {
        let missing = w.refused(World::agent(from), ask(&ghost, "Who approves?"));
        let refused = w.refused(World::agent(from), ask(to, "Who approves?"));
        reads_as_missing(&refused, to.as_str(), &missing, ghost.as_str(), what);
        let refused = w.refused(World::agent(from), ask_and_wait(to, "Who approves?", Some(MINUTE)));
        reads_as_missing(&refused, to.as_str(), &missing, ghost.as_str(), what);
        assert!(row(&w, to).peer_questions.is_empty(), "{what}");
    }
}

/// A project's Hive opens a discussion with another open project's Hive;
/// a sealed project reads to it as no project at all, word for word as a
/// missing one. (A sealed thread writing out to an open project is walled
/// by the sealed outbound policy's own tests.)
#[test]
fn a_hive_opens_a_discussion_in_another_open_project_but_not_a_sealed_one() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    let client_a = w.project("Client A");
    sealed_compartment(&mut w, "A", &[&client_a]);
    let open_hive = w.hive(&launch);
    let ghost: ProjectId = format!("prj_{GHOST}").parse().unwrap();

    let opened: ThreadId = made(&w.ok(World::agent(&open_hive), discuss(&office, "Launch dates")));
    assert_eq!(row(&w, &opened).project.as_ref(), Some(&office));

    let missing = w.refused(World::agent(&open_hive), discuss(&ghost, "Peek"));
    let refused = w.refused(World::agent(&open_hive), discuss(&client_a, "Peek"));
    reads_as_missing(&refused, client_a.as_str(), &missing, ghost.as_str(), "an open Hive to a sealed project");
}

fn refused_reason(rejected: Rejected) -> String {
    match rejected {
        Rejected::Invalid { reason } => reason,
        other => panic!("refused as {other:?}"),
    }
}

/// An agent that passes the asking thread's ID for `question` gets the one
/// question that thread has open answered; when that thread has more than
/// one open, or none, it is told the open question IDs instead.
#[test]
fn a_thread_id_for_the_question_answers_that_threads_only_open_question() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let captions = w.thread(Some(&launch), "Write the captions");
    let quotes = w.thread(Some(&launch), "Check the quotes");

    // No open questions at all.
    let reason = refused_reason(w.refused(World::agent(&quotes), answer(kit.as_str(), "Yes")));
    assert!(reason.contains("this thread has no open peer questions"), "{reason}");

    let from_kit = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos are cleared?")));
    let from_captions = asked(&w.ok(World::agent(&captions), ask(&quotes, "Any quote to cut?")));
    assert!(!from_kit.starts_with("thr_"), "{from_kit}");

    // Exactly one open from the captions thread: its ID answers it.
    let back = w.ok(World::agent(&quotes), answer(captions.as_str(), "None to cut."));
    let event = events_of(&back.events, EventKind::ThreadPeerAnswered)[0];
    assert_eq!(event.row.id, captions.to_string());
    let open = open_ids(&w, &quotes);
    assert!(!open.contains(&from_captions) && open.contains(&from_kit), "{open:?}");

    // Two open from the kit thread: refused, naming both with their asker.
    let second = asked(&w.ok(World::agent(&kit), ask(&quotes, "And the captions?")));
    let reason = refused_reason(w.refused(World::agent(&quotes), answer(kit.as_str(), "All")));
    assert!(reason.contains("open questions on this thread"), "{reason}");
    assert!(reason.contains(&format!("`{from_kit}` (from `{kit}`)")), "{reason}");
    assert!(reason.contains(&format!("`{second}` (from `{kit}`)")), "{reason}");
    assert_eq!(row(&w, &quotes).peer_questions.len(), 2);

    // A thread with none open here, or text that is no ID: refused, listing them.
    let reason = refused_reason(w.refused(World::agent(&quotes), answer(captions.as_str(), "x")));
    assert!(reason.contains(&from_kit) && reason.contains(&second), "{reason}");
    let reason = refused_reason(w.refused(World::agent(&quotes), answer("Which photos?", "x")));
    assert!(reason.contains(&from_kit), "{reason}");

    // The bare ID still answers as before.
    w.ok(World::agent(&quotes), answer(&second, "Done."));
    assert_eq!(open_ids(&w, &quotes), vec![from_kit]);
}

/// The kit's turn hands the quotes thread a review that runs for hours:
/// it waits six hours, far past the twenty minutes one call is held, and
/// the record keeps the wait the whole time. Asked with no time at all,
/// the wait has no end of its own: days pass and nothing ends it but the
/// answer. The question's event says no time for it.
#[test]
fn a_blocking_question_waits_any_length_or_with_no_end() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    w.hub(wants(&kit)).unwrap();
    w.hub(wants(&quotes)).unwrap();

    let long = 6 * 60 * MINUTE;
    let applied = w.ok(World::agent(&kit), ask_and_wait(&quotes, "Is the review through?", Some(long)));
    let review = asked(&applied);
    let event = events_of(&applied.events, EventKind::ThreadPeerAsked)[0];
    assert_eq!(event.detail["until"], serde_json::json!(w.now + long));
    let wait = row(&w, &kit).waiting_on.unwrap();
    assert_eq!((wait.until, wait.ends()), (w.now + long, Some(w.now + long)));
    // Past the twenty minutes one call is held, and hours more: still waiting.
    w.pass(PEER_CALL_MOST + MINUTE);
    assert!(events_of(&w.tick(), EventKind::ThreadPeerWaited).is_empty());
    w.pass(5 * 60 * MINUTE);
    assert!(events_of(&w.tick(), EventKind::ThreadPeerWaited).is_empty());
    assert_eq!(row(&w, &kit).waiting_on.map(|wait| wait.question), Some(review.clone()));
    // Its own time ends it, the question still open.
    w.pass(long - (PEER_CALL_MOST + MINUTE) - 5 * 60 * MINUTE);
    assert_eq!(events_of(&w.tick(), EventKind::ThreadPeerWaited).len(), 1);
    assert_eq!(row(&w, &kit).waiting_on, None);
    w.ok(World::agent(&quotes), answer(&review, "Through."));

    // No time: no end of its own, and none said.
    let applied = w.ok(World::agent(&kit), ask_and_wait(&quotes, "And the print proofs?", None));
    let proofs = asked(&applied);
    let event = events_of(&applied.events, EventKind::ThreadPeerAsked)[0];
    assert_eq!(event.detail["until"], serde_json::Value::Null);
    assert_eq!(event.detail["blocking"], serde_json::json!(true));
    let wait = row(&w, &kit).waiting_on.unwrap();
    assert_eq!((wait.until, wait.ends()), (PeerWait::NO_END, None));
    w.pass(30 * 24 * 60 * MINUTE);
    assert!(events_of(&w.tick(), EventKind::ThreadPeerWaited).is_empty());
    assert!(row(&w, &kit).waiting_on.is_some());
    // The answer ends it, into the turn that waits.
    let back = w.ok(World::agent(&quotes), answer(&proofs, "Signed off."));
    let event = events_of(&back.events, EventKind::ThreadPeerAnswered)[0];
    assert_eq!(event.detail["waited"], serde_json::json!(true));
    assert_eq!(row(&w, &kit).waiting_on, None);

    // A wait with no end still ends with the asking turn: stopping it
    // stops the wait, and the question stays open for a later answer.
    w.ok(World::agent(&kit), ask_and_wait(&quotes, "And the captions?", None));
    let kit_turn = row(&w, &kit).turn.unwrap();
    w.hub(ends(&kit, &kit_turn)).unwrap();
    assert_eq!(row(&w, &kit).waiting_on, None);
    assert_eq!(row(&w, &quotes).peer_questions.len(), 1);
}

/// One call holds a wait at most twenty minutes, so the kit's turn asks
/// the same again to go on waiting: the same blocking question, to the
/// same thread, from the same turn, while it is still open there. The
/// record waits on that question again, for the new time; nothing is asked
/// twice and the quotes thread is not woken again. So it does once the
/// wait's own time ran out. Other words, while it waits, are another
/// question and refused; a question that did not block, or one asked by
/// an earlier turn, is not waited on again but asked anew.
#[test]
fn the_same_blocking_question_asked_again_waits_on_it_again() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    w.hub(wants(&kit)).unwrap();
    w.hub(wants(&quotes)).unwrap();

    let first = asked(&w.ok(World::agent(&kit), ask_and_wait(&quotes, "Is the build green?", Some(45 * MINUTE))));
    w.pass(PEER_CALL_MOST);
    assert!(events_of(&w.tick(), EventKind::ThreadPeerWaited).is_empty());
    // Asked again: the same question, waited on for the new time.
    let again = w.ok(World::agent(&kit), ask_and_wait(&quotes, "Is the build green?", Some(2 * 60 * MINUTE)));
    assert_eq!(asked(&again), first);
    assert!(events_of(&again.events, EventKind::ThreadPeerAsked).is_empty(), "not asked twice");
    assert_eq!(row(&w, &quotes).peer_questions.len(), 1);
    let wait = row(&w, &kit).waiting_on.unwrap();
    assert_eq!((wait.question.as_str(), wait.until), (first.as_str(), w.now + 2 * 60 * MINUTE));
    // And with no end.
    assert_eq!(asked(&w.ok(World::agent(&kit), ask_and_wait(&quotes, "Is the build green?", None))), first);
    assert_eq!(row(&w, &kit).waiting_on.unwrap().until, PeerWait::NO_END);

    // Other words while it waits: refused, naming the question it waits on.
    let refused = w.refused(World::agent(&kit), ask_and_wait(&quotes, "Is the build red?", Some(MINUTE)));
    assert!(matches!(&refused, Rejected::Conflict { .. }), "{refused}");
    assert!(refused.to_string().contains(&first), "{refused}");

    // Its own time ran out, still open: asked again, waited on again.
    asked(&w.ok(World::agent(&kit), ask_and_wait(&quotes, "Is the build green?", Some(5 * MINUTE))));
    w.pass(5 * MINUTE);
    assert_eq!(events_of(&w.tick(), EventKind::ThreadPeerWaited).len(), 1);
    assert_eq!(row(&w, &kit).waiting_on, None);
    assert_eq!(asked(&w.ok(World::agent(&kit), ask_and_wait(&quotes, "Is the build green?", Some(5 * MINUTE)))), first);
    assert_eq!(row(&w, &kit).waiting_on.unwrap().question, first);
    let back = w.ok(World::agent(&quotes), answer(&first, "Green."));
    assert_eq!(events_of(&back.events, EventKind::ThreadPeerAnswered)[0].detail["waited"], serde_json::json!(true));

    // One that did not block is asked anew when asked blocking.
    let loose = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which tag?")));
    let held = asked(&w.ok(World::agent(&kit), ask_and_wait(&quotes, "Which tag?", Some(MINUTE))));
    assert_ne!(loose, held);
    w.ok(World::agent(&quotes), answer(&held, "v2."));

    // Asked by an earlier turn: the next turn asks anew.
    let earlier = asked(&w.ok(World::agent(&kit), ask_and_wait(&quotes, "Shipped?", Some(MINUTE))));
    let kit_turn = row(&w, &kit).turn.unwrap();
    w.hub(ends(&kit, &kit_turn)).unwrap();
    w.hub(wants(&kit)).unwrap();
    let later = asked(&w.ok(World::agent(&kit), ask_and_wait(&quotes, "Shipped?", Some(MINUTE))));
    assert_ne!(earlier, later);
}

/// The kit's turn waited long enough on the quotes thread and has other
/// work: it asks the same question again, not blocking, and stops waiting.
/// Nothing is asked twice and the quotes thread is not told again; the
/// question stays open there and its later answer still reaches the kit.
/// Its turn is free to wait on another question. The words match with
/// spaces around them aside; refused while it waits, it is told which
/// question it waits on, from which thread, and how to go on or stop. A
/// question it is not waiting on is asked anew, not blocking.
#[test]
fn the_same_question_asked_again_not_blocking_stops_the_wait() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    let captions = w.thread(Some(&launch), "Write the captions");
    w.hub(wants(&kit)).unwrap();
    w.hub(wants(&quotes)).unwrap();

    let first = asked(&w.ok(World::agent(&kit), ask_and_wait(&quotes, "Is the build green?", None)));
    // Another question while it waits: refused, naming the question and
    // the thread, and both ways on.
    let refused = w.refused(World::agent(&kit), ask_and_wait(&captions, "Which font?", Some(MINUTE)));
    assert!(matches!(&refused, Rejected::Conflict { .. }), "{refused}");
    let said = refused.to_string();
    for part in [first.as_str(), quotes.as_str(), "`blocking: true`", "`blocking: false`"] {
        assert!(said.contains(part), "{said} lacks {part}");
    }
    // Other words to the same thread, the same.
    let said = w.refused(World::agent(&kit), ask_and_wait(&quotes, "Is the build red?", Some(MINUTE))).to_string();
    assert!(said.contains(&first) && said.contains(quotes.as_str()) && said.contains("`blocking: false`"), "{said}");

    w.pass(PEER_CALL_MOST);
    // The same words, spaces around them aside, not blocking: it stops.
    let stopped = w.ok(World::agent(&kit), ask(&quotes, "  Is the build green?\n"));
    assert_eq!(asked(&stopped), first, "the same question");
    assert!(events_of(&stopped.events, EventKind::ThreadPeerAsked).is_empty(), "not asked twice");
    let waited = events_of(&stopped.events, EventKind::ThreadPeerWaited);
    assert_eq!(waited.len(), 1);
    assert_eq!(waited[0].row.id, kit.to_string());
    assert_eq!(
        (&waited[0].detail["question"], &waited[0].detail["thread"], &waited[0].detail["why"]),
        (&serde_json::json!(first), &serde_json::json!(quotes), &serde_json::json!("stopped waiting"))
    );
    assert_eq!(row(&w, &kit).waiting_on, None);
    assert_eq!(row(&w, &quotes).peer_questions.len(), 1, "still open, once");
    assert!(events_of(&w.tick(), EventKind::ThreadPeerWaited).is_empty(), "nothing left to time out");

    // Its turn is free to wait on another question.
    let font = asked(&w.ok(World::agent(&kit), ask_and_wait(&captions, "Which font?", Some(MINUTE))));
    assert_ne!(font, first);
    assert_eq!(row(&w, &kit).waiting_on.unwrap().question, font);
    // Not waiting on the first any more, the same words not blocking ask
    // it anew.
    let anew = asked(&w.ok(World::agent(&kit), ask(&quotes, "Is the build green?")));
    assert_ne!(anew, first);
    assert_eq!(row(&w, &quotes).peer_questions.len(), 2);
    assert_eq!(row(&w, &kit).waiting_on.unwrap().question, font, "the wait on the font is not touched");

    // The first question's answer still arrives, not into a wait.
    let back = w.ok(World::agent(&quotes), answer(&first, "Green."));
    let event = events_of(&back.events, EventKind::ThreadPeerAnswered)[0];
    assert_eq!(event.detail["waited"], serde_json::json!(false));
    assert_eq!(row(&w, &kit).waiting_on.unwrap().question, font);

    // Trimmed words also wait on the same question again.
    w.ok(World::agent(&captions), answer(&font, "Inter."));
    let proofs = asked(&w.ok(World::agent(&kit), ask_and_wait(&quotes, "And the proofs?", Some(MINUTE))));
    assert_eq!(asked(&w.ok(World::agent(&kit), ask_and_wait(&quotes, "And the proofs?  ", Some(5 * MINUTE)))), proofs);
    assert_eq!(row(&w, &quotes).peer_questions.iter().filter(|q| q.id == proofs).count(), 1);
    assert_eq!(row(&w, &kit).waiting_on.unwrap().until, w.now + 5 * MINUTE);
}

fn observed(asker: &ThreadId, question: &str) -> Command {
    Command::HubPeerObserved(PeerObserved { asker: asker.clone(), question: question.into() })
}

/// `hub.peer_observed`: an answer the record queued for its asker (asked in
/// a turn that is over) is the asker's to be told once. A wait in a later
/// turn that answers it first lets the queued message go, so no turn is
/// woken for it again; once a turn took that message (or may be taking
/// it), it stays, and nothing waits to be let go. Another thread's, or a
/// question whose answer was never queued, lets nothing go.
#[test]
fn a_queued_answer_a_wait_answered_first_leaves_the_askers_queue() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");
    let skipped = |applied: &Applied| matches!(applied.output, Output::Skipped { .. });

    // Asked in one turn; answered while a later turn runs: queued.
    let first = takes_head(&mut w, &kit);
    let q1 = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos?")));
    w.hub(ends(&kit, &first)).unwrap();
    w.ok(w.member(), says(&kit, "Draft the intro"));
    let second = takes_head(&mut w, &kit);
    let sent = queued_ids(&w, &kit)[0].clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: kit.clone(), message: sent })).unwrap();
    let back = w.ok(World::agent(&quotes), answer(&q1, "The first four."));
    assert_eq!(events_of(&back.events, EventKind::ThreadPeerAnswered)[0].detail["queued"], true);
    let waiting = queued_ids(&w, &kit);
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0].starts_with(&format!("{}{q1}:", pill_record::PEER_ANSWER_MSG)), "found by its question: {}", waiting[0]);

    // Another asker's, or a question never queued: nothing goes.
    assert!(skipped(&w.hub(observed(&quotes, &q1)).unwrap()));
    assert!(skipped(&w.hub(observed(&kit, "01JD0000000000000000000000")).unwrap()));
    assert_eq!(queued_ids(&w, &kit), waiting);

    // The wait answered it: its message goes, once.
    let let_go = w.hub(observed(&kit, &q1)).unwrap();
    assert!(matches!(let_go.output, Output::Done), "{:?}", let_go.output);
    let left = events_of(&let_go.events, EventKind::ThreadQueuedCancelled);
    assert_eq!((left.len(), left[0].detail["message"].as_str(), left[0].detail["question"].as_str()), (1, Some(waiting[0].as_str()), Some(q1.as_str())));
    assert!(queued_ids(&w, &kit).is_empty(), "nothing left to wake it");
    assert!(skipped(&w.hub(observed(&kit, &q1)).unwrap()), "let go once");
    w.hub(ends(&kit, &second)).unwrap();
    assert!(row(&w, &kit).queued.is_empty() && row(&w, &kit).state != ThreadState::Queued, "at rest, nothing queued to wake it");

    // Asked, its turn over, answered at rest: the next turn takes the
    // message first, so a wait after lets nothing go.
    let third = takes_head(&mut w, &kit);
    let q2 = asked(&w.ok(World::agent(&kit), ask(&quotes, "And the captions?")));
    w.hub(ends(&kit, &third)).unwrap();
    w.ok(World::agent(&quotes), answer(&q2, "Done too."));
    let message = queued_ids(&w, &kit)[0].clone();
    takes_head(&mut w, &kit);
    assert_eq!(row(&w, &kit).turn_message.as_deref(), Some(message.as_str()));
    assert!(skipped(&w.hub(observed(&kit, &q2)).unwrap()), "the running turn's own message");
    assert_eq!(queued_ids(&w, &kit), vec![message.clone()], "the hub's to take out");
    w.hub(Command::HubQueuedSent(QueuedOne { thread: kit.clone(), message })).unwrap();
    assert!(skipped(&w.hub(observed(&kit, &q2)).unwrap()));
}

/// `hub.peer_observed` only from an asker that could have made the call: a
/// turn of it runs, or its harness holds work (`hub.thread_holds_work`)
/// between turns. At rest with no work held, the queued answer is what
/// wakes it, so it stays (`Skipped`); between turns with work held, the
/// wait that answered it first lets it go (`Done`).
#[test]
fn a_queued_answer_goes_only_while_its_asker_runs_or_holds_work() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.thread(Some(&launch), "Write the kit");
    let quotes = w.thread(Some(&launch), "Check the quotes");

    // (i) Asked, its turn over, answered at rest with no work held: a stray
    // command lets nothing go.
    let first = takes_head(&mut w, &kit);
    let q1 = asked(&w.ok(World::agent(&kit), ask(&quotes, "Which photos?")));
    w.hub(ends(&kit, &first)).unwrap();
    w.ok(World::agent(&quotes), answer(&q1, "The first four."));
    let waiting = queued_ids(&w, &kit);
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0].starts_with(&format!("{}{q1}:", pill_record::PEER_ANSWER_MSG)), "{}", waiting[0]);
    let now = row(&w, &kit);
    assert!(now.state != ThreadState::Running && !now.holds_work, "{:?}", now.state);
    let stray = w.hub(observed(&kit, &q1)).unwrap();
    assert!(matches!(&stray.output, Output::Skipped { reason } if reason == "asker is not running"), "{:?}", stray.output);
    assert!(events_of(&stray.events, EventKind::ThreadQueuedCancelled).is_empty());
    assert_eq!(queued_ids(&w, &kit), waiting, "it still waits to wake its asker");

    // Its next turn takes the message; the turn ends.
    let second = takes_head(&mut w, &kit);
    let sent = queued_ids(&w, &kit)[0].clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: kit.clone(), message: sent })).unwrap();
    w.hub(ends(&kit, &second)).unwrap();
    assert!(queued_ids(&w, &kit).is_empty());

    // (ii) Asked again, its turn over, its harness still holding work: the
    // answer queued between turns goes once a wait answers it.
    let third = takes_head(&mut w, &kit);
    let q2 = asked(&w.ok(World::agent(&kit), ask(&quotes, "And the captions?")));
    w.hub(ends(&kit, &third)).unwrap();
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: kit.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    w.ok(World::agent(&quotes), answer(&q2, "Done too."));
    let waiting = queued_ids(&w, &kit);
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0].starts_with(&format!("{}{q2}:", pill_record::PEER_ANSWER_MSG)), "{}", waiting[0]);
    let now = row(&w, &kit);
    assert!(now.state != ThreadState::Running && now.holds_work, "{:?}", now.state);
    let let_go = w.hub(observed(&kit, &q2)).unwrap();
    assert!(matches!(let_go.output, Output::Done), "{:?}", let_go.output);
    assert_eq!(events_of(&let_go.events, EventKind::ThreadQueuedCancelled).len(), 1);
    assert!(queued_ids(&w, &kit).is_empty(), "nothing left to wake it");
}
