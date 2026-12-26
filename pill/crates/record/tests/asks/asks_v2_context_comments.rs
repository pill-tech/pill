//! Asks v2, slice 1: an agent's ask is written for a cold reader, and a
//! note goes with any answer.
//!
//! A thread raising an ask must say, in its `context`, what it is about, why
//! it asks and what each answer does, for a member who has not read the
//! thread: empty, short or placeholder context is refused with how to write
//! it. The harness's own requests (raised by the hub), a member's asks and the
//! asks the record raises itself (`outcome.propose`, `routine.propose`, a
//! thread's `thread.allow_paths` or other setting) are not checked, and an
//! ask already in the record without a brief still answers, withdraws and
//! replays. A note given with an answer is kept on the part and told to the
//! asker on a line of its own, under the answer it goes with, for every kind
//! of part, answered at once, part by part, or in a batch.
//!
//! Run with `cargo test -p pill-record --test asks asks_v2_context_comments::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::TOLD;

const CONTEXT: &str = "The supplier's account manager wrote this morning asking whether we accept the revised delivery terms; a yes lets the spring order ship this week.";

fn part(kind: PartKind) -> NewPart {
    serde_json::from_value(kind.example()).expect("an example is a part")
}

fn raise(thread: &ThreadId, title: &str, parts: Vec<NewPart>, context: &str) -> AskRaise {
    AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts,
        together: false,
        brief: Brief { context: context.into(), ..Brief::default() },
        blocks: Vec::new(),
    }
}

fn answer(ask: &AskId, part: &str, value: AnswerValue, note: &str) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: part.into(), value, through: "web".into(), note: note.into(), expect_rev: None })
}

fn chosen(id: &str) -> AnswerValue {
    AnswerValue::Chosen { options: vec![id.into()] }
}

/// What the hub last told the thread: the newest of the answers queued on
/// it (answers told while it waits are gathered into one message).
fn told(w: &World, thread: &ThreadId) -> Option<String> {
    let all = w
        .store
        .find::<Thread>(thread.as_str())
        .unwrap()
        .unwrap()
        .queued
        .iter()
        .rev()
        .find(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub))
        .map(|m| m.text.clone())?;
    let at = all.rfind(" answered ").map_or(0, |i| all[..i].rfind('\n').map_or(0, |n| n + 1));
    Some(all[at..].to_owned())
}

/// Whether `message` says the note on a line of its own, quoted exactly.
fn note_line(message: &str, note: &str) -> bool {
    let want = format!("{NOTE_LINE} \u{201c}{note}\u{201d}");
    message.lines().any(|line| line.trim() == want)
}

fn asks(w: &World) -> usize {
    w.store.all::<Ask>().unwrap().len()
}

const NOTE_LINE: &str = "Their note with this answer (part of the answer, follow it):";

// ------------------------------------------------------------ cold context

#[test]
fn a_threads_ask_without_readable_context_is_refused_and_told_how_to_write_it() {
    let mut w = World::new();
    let asker = w.thread(None, "Preparing the spring order");
    let agent = World::agent(&asker);
    for bad in ["", "   \n\t", "...", "n/a", "TBD", "see thread", "See the thread above.", "context", "Ship it?", "!!!!!!!!!!!!!!!!!!!!"] {
        let refused = w.refused(agent.clone(), Command::AskRaise(raise(&asker, "Accept the terms?", vec![part(PartKind::Approve)], bad)));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{bad:?}: {refused:?}");
        let said = refused.to_string();
        assert!(said.contains("`context`") && said.contains("not in the loop"), "{bad:?}: {said}");
        assert!(said.contains("why you are asking now") && said.contains("what happens on each answer"), "{said}");
    }
    assert_eq!(asks(&w), 0, "nothing was raised");

    // Meaningful context: raised, and kept on the ask as written.
    let ask: AskId = made(&w.ok(agent.clone(), Command::AskRaise(raise(&asker, "Accept the terms?", vec![part(PartKind::Approve)], CONTEXT))));
    assert_eq!(w.ask(&ask).brief.context, CONTEXT);

    // A Hive thread is an agent too.
    let p = w.project("Spring launch");
    let hive = w.hive(&p);
    let refused = w.refused(World::agent(&hive), Command::AskRaise(raise(&hive, "Which date?", vec![part(PartKind::Choice)], "")));
    assert!(refused.to_string().contains("not in the loop"), "{refused}");
    w.ok(World::agent(&hive), Command::AskRaise(raise(&hive, "Which date?", vec![part(PartKind::Choice)], CONTEXT)));
}

#[test]
fn the_harness_a_member_and_the_records_own_asks_need_no_context() {
    let mut w = World::new();
    let asker = w.thread(None, "Running the build");

    // The harness's own approval, raised by the hub for its thread.
    let harness = w.hub(Command::AskRaise(raise(&asker, "Approve command", vec![part(PartKind::Approve)], ""))).unwrap();
    let Output::Raised { ask } = harness.output else { panic!("{:?}", harness.output) };
    assert_eq!(ask.from, AskFrom::Harness);
    assert!(ask.brief.is_empty());

    // A member raising one for a thread.
    let member = w.ok(w.member(), Command::AskRaise(raise(&asker, "Which date?", vec![part(PartKind::Choice)], "")));
    assert!(matches!(member.output, Output::Raised { .. }));

    // `outcome.propose`, by a project's Hive.
    let p = w.project("Spring launch");
    let hive = w.hive(&p);
    let proposed = w.ok(World::agent(&hive), Command::OutcomePropose(OutcomePropose { id: None, title: "Press kit ready".into(), statement: String::new() }));
    assert!(matches!(proposed.output, Output::Raised { .. }), "{:?}", proposed.output);

    // `routine.propose`, by the same Hive.
    let routine = RoutineCreate {
        id: None,
        scope: Scope::Project { project: p.clone() },
        name: "Check the release notes".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Every { interval: 15 * MINUTE },
        does: RoutineDoes::Check { name: "release-notes".into() },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let proposed = w.ok(World::agent(&hive), Command::RoutinePropose(routine));
    assert!(matches!(proposed.output, Output::Raised { .. }), "{:?}", proposed.output);

    // A thread asking to read more files (`thread.allow_paths`), and to
    // change a project's sent folders: both settings the record asks about.
    let mut create = new_thread(Some(&p), "Cut the trailer");
    create.paths = vec!["/srv/footage".into()];
    let worker: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let allow = w.ok(
        World::agent(&worker),
        Command::ThreadAllowPaths(ThreadAllowPaths { thread: None, paths: vec!["/mnt/archive".into()], node: None, why: Some("To read the archive".into()) }),
    );
    assert!(matches!(allow.output, Output::Raised { .. }), "{:?}", allow.output);
    let sent = w.ok(
        World::agent(&worker),
        Command::ProjectSetSent(ProjectSetSent { project: p.clone(), sent: Sent { folders: vec!["/mnt/archive".into()], ..Sent::default() } }),
    );
    assert!(matches!(sent.output, Output::Raised { .. }), "{:?}", sent.output);
}

#[test]
fn an_ask_raised_before_context_was_needed_still_answers_withdraws_and_replays() {
    let dir = std::env::temp_dir().join(format!("pill-asks-v2-legacy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let asker = w.thread(None, "Preparing the spring order");
    let agent = World::agent(&asker);
    let first: AskId = made(&w.ok(agent.clone(), Command::AskRaise(raise(&asker, "Accept the terms?", vec![part(PartKind::Approve)], CONTEXT))));
    let second: AskId = made(&w.ok(agent.clone(), Command::AskRaise(raise(&asker, "Which date?", vec![part(PartKind::Choice)], CONTEXT))));

    // As an older record kept them: no brief at all.
    let raw = rusqlite::Connection::open(&path).unwrap();
    for id in [&first, &second] {
        let body: String = raw.query_row("SELECT body FROM r_ask WHERE id = ?", [id.as_str()], |r| r.get(0)).unwrap();
        let mut body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(body.as_object_mut().unwrap().remove("brief").is_some(), "the brief was kept");
        raw.execute("UPDATE r_ask SET body = ? WHERE id = ?", [body.to_string(), id.to_string()]).unwrap();
    }
    drop(raw);

    // Read as the record keeps them now: the asks read, answer and withdraw.
    assert!(w.ask(&first).brief.is_empty());
    w.ok(w.member(), answer(&first, "p1", AnswerValue::Yes, "Only for this order."));
    assert_eq!(w.ask(&first).state, AskState::Answered);
    assert_eq!(w.ask(&first).parts[0].answer.as_ref().unwrap().note, "Only for this order.");
    w.ok(agent.clone(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: second.clone(), note: "No longer needed.".into() }));
    assert_eq!(w.ask(&second).state, AskState::Withdrawn);
    // And an ask with no brief reads from its JSON as it always did.
    let legacy: Ask = serde_json::from_value(serde_json::to_value(w.ask(&first)).unwrap()).unwrap();
    assert!(legacy.brief.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------------------ notes

#[test]
fn a_note_is_kept_and_told_under_its_answer_for_every_kind_of_part() {
    let mut w = World::new();
    // (kind, value, note, what the answer reads as)
    let cases: Vec<(PartKind, AnswerValue, &str, &str)> = vec![
        (PartKind::Approve, AnswerValue::Yes, "Yes, but only after the demo on Friday.", "Publish the announcement: yes"),
        (PartKind::Choice, chosen("early"), "The 3rd, but use the dark background for the banner.", "\u{201c}The 3rd\u{201d}"),
        (PartKind::Change, AnswerValue::Yes, "Make it 19:00 in summer.", "The proposed change: yes"),
        (PartKind::SignOff, AnswerValue::No, "Counsel has a newer draft.", "Sign off The final contract: no"),
        (PartKind::Spend, AnswerValue::Yes, "Use the company card ending 42.", "yes"),
        (PartKind::Pick, chosen("Legal"), "Legal first, then Finance next week.", "\u{201c}Legal\u{201d}"),
    ];
    for (kind, value, note, reads) in cases {
        // An asker of its own each, so what it is told is this answer alone.
        let asker = w.thread(None, &format!("Preparing the {} part", kind.as_str()));
        let agent = World::agent(&asker);
        let ask: AskId = made(&w.ok(
            if matches!(kind, PartKind::Spend) { w.member() } else { agent.clone() },
            Command::AskRaise(raise(&asker, &format!("A {} part", kind.as_str()), vec![part(kind)], CONTEXT)),
        ));
        let applied = w.ok(w.member(), answer(&ask, "p1", value.clone(), &format!("  {note}  ")));
        assert_eq!(events_of(&applied.events, EventKind::AskPartAnswered)[0].detail["noted"], true, "{}", kind.as_str());
        let given = w.ask(&ask).parts[0].answer.clone().unwrap();
        assert_eq!(given.value, value);
        assert_eq!(given.note, note, "kept trimmed: {}", kind.as_str());
        let message = told(&w, &asker).expect("the asker is told");
        assert!(message.contains(reads), "{}: {message}", kind.as_str());
        // On a line of its own, under the answer, quoted exactly.
        assert!(note_line(&message, note), "{}: {message}", kind.as_str());
        assert!(message.find(reads).unwrap() < message.find(NOTE_LINE).unwrap(), "the note comes under its answer: {message}");
        assert!(message.contains("A note given with an answer is part of that answer"), "{message}");
    }

    let asker = w.thread(None, "Preparing the spring order");
    let agent = World::agent(&asker);
    // A draft (raised by the member, as a thread raises one only when its
    // role drafts outward) carries its note too.
    let draft: AskId = made(&w.ok(w.member(), Command::AskRaise(raise(&asker, "Reply to the supplier", vec![part(PartKind::Draft)], CONTEXT))));
    w.ok(w.member(), answer(&draft, "p1", AnswerValue::Yes, "Copy in the warehouse next time."));
    assert_eq!(w.ask(&draft).parts[0].answer.as_ref().unwrap().note, "Copy in the warehouse next time.");
    let message = told(&w, &asker).unwrap();
    assert!(message.contains("The draft to the supplier's account manager: yes, send it"), "{message}");
    assert!(note_line(&message, "Copy in the warehouse next time."), "{message}");

    // No note: the line and the reminder are not said.
    let plain: AskId = made(&w.ok(agent.clone(), Command::AskRaise(raise(&asker, "Plain", vec![part(PartKind::Approve)], CONTEXT))));
    w.ok(w.member(), answer(&plain, "p1", AnswerValue::No, "   "));
    let message = told(&w, &asker).unwrap();
    assert!(!message.contains(NOTE_LINE) && !message.contains("A note given"), "{message}");
    assert_eq!(w.ask(&plain).parts[0].answer.as_ref().unwrap().note, "");

    // A private value takes no note: it would be kept where the value is not.
    let private: AskId = made(&w.ok(agent, Command::AskRaise(raise(&asker, "The code", vec![part(PartKind::Private)], CONTEXT))));
    let refused = w.refused(w.member(), answer(&private, "p1", AnswerValue::GIVEN, "It is 1234"));
    assert!(refused.to_string().contains("no note"), "{refused}");
}

#[test]
fn notes_on_several_parts_are_all_told_whether_answered_one_by_one_or_in_a_batch() {
    let mut w = World::new();
    let asker = w.thread(None, "Preparing the spring order");
    let agent = World::agent(&asker);
    let two = || {
        let mut approve = part(PartKind::Approve);
        approve.id = Some("go".into());
        let mut choice = part(PartKind::Choice);
        choice.id = Some("when".into());
        let mut extra = part(PartKind::Text);
        extra.id = Some("extra".into());
        extra.required = false;
        vec![approve, choice, extra]
    };

    // One by one: nothing is told until every required part is answered,
    // then both notes, each under its own answer.
    let ask: AskId = made(&w.ok(agent.clone(), Command::AskRaise(raise(&asker, "Publish and when", two(), CONTEXT))));
    w.ok(w.member(), answer(&ask, "go", AnswerValue::Yes, "Publish it quietly."));
    assert!(told(&w, &asker).is_none(), "not told before the ask is answered");
    w.ok(w.member(), answer(&ask, "when", chosen("late"), "The 17th, after the fair."));
    let message = told(&w, &asker).unwrap();
    let go = message.find("Publish it quietly.").expect(&message);
    let when = message.find("The 17th, after the fair.").expect(&message);
    assert!(message[..go].contains("Publish the announcement: yes"), "{message}");
    assert!(message[go..when].contains("\u{201c}The 17th\u{201d}"), "{message}");
    assert_eq!(message.matches(NOTE_LINE).count(), 2, "{message}");
    let row = w.ask(&ask);
    assert_eq!(row.part("go").unwrap().answer.as_ref().unwrap().note, "Publish it quietly.");
    assert_eq!(row.part("when").unwrap().answer.as_ref().unwrap().note, "The 17th, after the fair.");

    // The optional part answered late: told on its own, earlier notes kept.
    w.ok(w.member(), answer(&ask, "extra", AnswerValue::Text { text: "Use the new logo.".into() }, ""));
    let message = told(&w, &asker).unwrap();
    assert!(message.contains("more of your ask") && message.contains("Use the new logo.") && !message.contains(NOTE_LINE), "{message}");
    assert_eq!(w.ask(&ask).part("go").unwrap().answer.as_ref().unwrap().note, "Publish it quietly.");

    // In a batch, each note stays with its part.
    let ask: AskId = made(&w.ok(agent, Command::AskRaise(raise(&asker, "Publish and when, again", two(), CONTEXT))));
    w.ok(
        w.member(),
        Command::AskAnswerMany(AskAnswerMany {
            retention_sources: Default::default(),
            kept_files: Vec::new(),
            answers: vec![
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "go".into(), value: AnswerValue::Yes, note: "Batch note one.".into(), expect_rev: None },
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "when".into(), value: chosen("early"), note: "Batch note two.".into(), expect_rev: None },
            ],
            through: "web".into(),
        }),
    );
    let row = w.ask(&ask);
    assert_eq!(row.part("go").unwrap().answer.as_ref().unwrap().note, "Batch note one.");
    assert_eq!(row.part("when").unwrap().answer.as_ref().unwrap().note, "Batch note two.");
    let message = told(&w, &asker).unwrap();
    assert!(message.contains("Batch note one.") && message.contains("Batch note two."), "{message}");
}

#[test]
fn a_harness_ask_answered_with_a_note_tells_the_thread_the_note() {
    let mut w = World::new();
    let asker = w.thread(None, "Running the build");
    let raised = w.hub(Command::AskRaise(raise(&asker, "Approve command", vec![part(PartKind::Approve)], ""))).unwrap();
    let ask: AskId = made(&raised);
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Yes, "Run it with --release."));
    let message = told(&w, &asker).expect("the note reaches the thread, which its harness could not");
    assert!(note_line(&message, "Run it with --release."), "{message}");
}

#[test]
fn an_answer_taken_back_says_its_note_plainly_and_never_to_follow_it() {
    let mut w = World::new();
    let asker = w.thread(None, "Deploying the billing fix");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise(&asker, "Deploy the fix?", vec![part(PartKind::Approve)], CONTEXT))));
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Yes, "Only to staging, then tag v2.1."));
    let told_answer = told(&w, &asker).unwrap();
    assert!(note_line(&told_answer, "Only to staging, then tag v2.1."), "{told_answer}");

    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "p1".into() }));
    let all = w
        .store
        .find::<Thread>(asker.as_str())
        .unwrap()
        .unwrap()
        .queued
        .iter()
        .rev()
        .find(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub))
        .map(|m| m.text.clone())
        .unwrap();
    let taken = &all[all.rfind("took back").expect(&all)..];
    assert!(taken.contains("Do not act on any answer to it"), "{taken}");
    assert!(!taken.contains("follow it") && !taken.contains(NOTE_LINE), "a taken-back note is never to be followed: {taken}");
    assert!(taken.contains("The note given with it: \u{201c}Only to staging, then tag v2.1.\u{201d}"), "{taken}");
    assert_eq!(w.ask(&ask).state, AskState::Open);
}

#[test]
fn merged_drafts_keep_each_ones_context_and_a_split_gives_it_back() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let press = w.role("press", |role| role.drafts_outward = true);
    let writer = w.thread_in(&launch, &press, "The announcement");
    let billing = w.thread_in(&launch, &press, "The invoice");
    let draft = |text: &str| -> NewPart {
        let mut part = part(PartKind::Draft);
        part.spec = PartSpec::Draft { recipient: "Dana Reyes".into(), text: text.into(), quoted: String::new(), then: None, messages: Vec::new() };
        part
    };
    let date = "Dana asked on Monday when the launch is; this tells her the 4th so she can book the venue.";
    let invoice = "Dana's finance team needs the March invoice before Friday to pay us this month.";
    let first: AskId = made(&w.ok(World::agent(&writer), Command::AskRaise(raise(&writer, "Tell Dana the date", vec![draft("The launch is on the 4th.")], date))));
    w.pass(MINUTE);
    let joined: AskId = made(&w.ok(World::agent(&billing), Command::AskRaise(raise(&billing, "Send Dana the invoice", vec![draft("Your invoice is attached.")], invoice))));
    assert_eq!(joined, first, "the drafts merged");
    let merged = w.ask(&first);
    assert_eq!(merged.parts.len(), 2);
    assert_eq!(merged.merged.iter().map(|m| m.context.as_str()).collect::<Vec<_>>(), [date, invoice]);
    assert_eq!(merged.brief.context, format!("{date}\n\n{invoice}"), "the ask reads with both drafts' contexts");

    // A third draft with the same context adds no second copy of it.
    w.pass(MINUTE);
    w.ok(World::agent(&billing), Command::AskRaise(raise(&billing, "Send Dana the receipt", vec![draft("And the receipt.")], invoice)));
    assert_eq!(w.ask(&first).brief.context, format!("{date}\n\n{invoice}"));

    // Split back out, each reads with its own; what stays, with its own.
    let split = w.ok(w.member(), Command::AskSplit(AskSplit { ask: first.clone(), part: Some("p2".into()) }));
    let Output::Split { asks } = split.output else { panic!("{:?}", split.output) };
    assert_eq!(w.ask(&asks[0]).brief.context, invoice);
    assert_eq!(w.ask(&first).brief.context, format!("{date}\n\n{invoice}"), "the receipt's draft stays, with the invoice's context");
    let split = w.ok(w.member(), Command::AskSplit(AskSplit { ask: first.clone(), part: None }));
    let Output::Split { asks } = split.output else { panic!("{:?}", split.output) };
    assert_eq!(w.ask(&asks[0]).brief.context, invoice);
    assert_eq!(w.ask(&first).brief.context, date, "the first draft alone again, with its own context");

    // A merge kept before contexts were reads with none, and is written as it was.
    let raw: serde_json::Value = serde_json::to_value(MergedDraft { part: "p1".into(), thread: None, item: None, at: 1, context: String::new(), by_thread: false }).unwrap();
    assert!(raw.get("context").is_none() && raw.get("by_thread").is_none(), "an empty context is not written, nor who raised it when not kept");
    let read: MergedDraft = serde_json::from_value(serde_json::json!({ "part": "p1", "at": 1 })).unwrap();
    assert_eq!(read.context, "");
    assert!(!read.by_thread);
}
