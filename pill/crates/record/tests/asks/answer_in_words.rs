//! Answer in words, on any part, and the asker hearing the answer.
//!
//! A member may answer any part of an ask in their own words instead of
//! picking what was offered. The ask is answered and closed like any other
//! answer, the words never count as a yes (nothing a part proposes is made
//! on them), and the thread that asked is told the exact words in a
//! message the hub queues on it, so it wakes and reads them.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::TOLD;

fn part(kind: PartKind) -> NewPart {
    serde_json::from_value(kind.example()).expect("an example is a part")
}

fn ask_for(thread: &ThreadId, title: &str, parts: Vec<NewPart>) -> AskRaise {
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
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    }
}

/// An approval part with its own id and action.
fn approve_part(id: &str, action: &str) -> NewPart {
    let mut asked = part(PartKind::Approve);
    asked.id = Some(id.into());
    if let PartSpec::Approve { action: on, .. } = &mut asked.spec {
        *on = action.into();
    }
    asked
}

/// A world on a store on disk, at the path given back, so a test can write
/// a row as the record writes it ([`as_the_record_wrote`]).
fn disk_world(tag: &str) -> (World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-answer-in-words-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(pill_record::SqliteStore::open(&path).unwrap()), path)
}

/// Names `action` on the first part of `ask`, as a legacy pre-mark row
/// (`record_raised: false`) kept a send's approval: no thread's own ask
/// names a send's key now (`ask::reserved_actions_refused`).
fn as_the_record_wrote(path: &std::path::Path, ask: &AskId, action: &str) {
    rusqlite::Connection::open(path)
        .unwrap()
        .execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].spec.action', ?1) WHERE id = ?2", rusqlite::params![action, ask.as_str()])
        .unwrap();
}

fn answer(ask: &AskId, part: &str, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: part.into(),
        value,
        through: "web".into(),
        note: String::new(),
        expect_rev: None,
    })
}

/// An answer with a note given beside it.
fn noted(ask: &AskId, part: &str, value: AnswerValue, note: &str) -> Command {
    let Command::AskAnswer(mut answer) = answer(ask, part, value) else { unreachable!() };
    answer.note = note.into();
    Command::AskAnswer(answer)
}

fn words(text: &str) -> AnswerValue {
    AnswerValue::Text { text: text.into() }
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// What the hub queued on the thread to tell it, if anything.
fn told(w: &World, thread: &ThreadId) -> Option<String> {
    thread_row(w, thread)
        .queued
        .iter()
        .rev()
        .find(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub))
        .map(|m| m.text.clone())
}

/// Every kind of part takes words, and words close the ask.
#[test]
fn words_answer_every_kind_of_part_and_close_the_ask() {
    let mut w = World::new();
    let asker = w.thread(None, "Preparing the spring catalogue");
    // A page part asks about a page that is there.
    let page: PageId = made(&w.ok(
        w.member(),
        Command::PageCreate(PageCreate { retention_sources: Default::default(), id: None, project: None, thread: Some(asker.clone()), title: "catalogue.md".into(), kind: "markdown".into(), content: None, blob: format!("sha256:{}", "0".repeat(64)), inline: false }),
    ));
    // A computer-use part asks about a machine that is there.
    let mac: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "01".repeat(32)) })));
    for kind in PartKind::ALL {
        let mut asked = part(kind);
        if let PartSpec::Page { page: on } = &mut asked.spec {
            *on = Some(page.clone());
        }
        if let PartSpec::ComputerUse { node, .. } = &mut asked.spec {
            *node = Some(mac.clone());
        }
        let raised = w.ok(w.member(), Command::AskRaise(ask_for(&asker, &format!("A {} part", kind.as_str()), vec![asked])));
        let ask: AskId = made(&raised);
        let said = format!("For the {} part: hold off until Friday.", kind.as_str());
        let applied = w.ok(w.member(), answer(&ask, "p1", words(&said)));
        assert_eq!(events_of(&applied.events, EventKind::AskAnswered).len(), 1, "{}", kind.as_str());
        let row = w.ask(&ask);
        assert_eq!(row.state, AskState::Answered, "{}", kind.as_str());
        assert_eq!(row.parts[0].answer.as_ref().unwrap().value, words(&said));
        let message = told(&w, &asker).expect("the asker is told");
        assert!(message.contains(&said), "the exact words reach the asker: {message}");
    }
    // Blank words answer nothing.
    let ask: AskId = made(&w.ok(w.member(), Command::AskRaise(ask_for(&asker, "Approve it?", vec![part(PartKind::Approve)]))));
    let refused = w.refused(w.member(), answer(&ask, "p1", words("   ")));
    assert!(refused.to_string().contains("words"), "{refused}");
    assert_eq!(w.ask(&ask).state, AskState::Open);
}

/// The thread that asked is told, in the member's exact words, and an ask
/// that blocked it no longer does.
#[test]
fn the_asker_is_told_the_words_and_may_take_a_turn_again() {
    let mut w = World::new();
    w.place("The office machine", 1);
    let asker = w.thread(None, "Choosing the venue");
    let mut raise = ask_for(
        &asker,
        "Which venue?",
        vec![NewPart {
            id: None,
            spec: PartSpec::Choice {
                question: "Which venue for the launch?".into(),
                options: vec![
                    ChoiceOption { id: "hall".into(), label: "The old hall".into(), consequence: "Seats 200.".into(), blocks: Vec::new() },
                    ChoiceOption { id: "roof".into(), label: "The roof terrace".into(), consequence: "Weather permitting.".into(), blocks: Vec::new() },
                ],
                several: false,
            },
            required: true,
            recommended: Some("hall".into()),
            on: None,
            blocks: Vec::new(),
            when: None,
        }],
    );
    raise.blocking = true;
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise)));
    assert!(told(&w, &asker).is_none());

    let said = "Neither: ask the library\nif their reading room is free.";
    let applied = w.ok(w.member(), answer(&ask, "p1", words(said)));
    assert_eq!(events_of(&applied.events, EventKind::ThreadMessageQueued).len(), 1, "one message wakes it");
    let message = told(&w, &asker).unwrap();
    assert!(message.contains("Which venue for the launch?"), "{message}");
    assert!(message.contains("Neither: ask the library"), "{message}");
    assert!(message.contains("if their reading room is free."), "{message}");
    assert!(message.contains("raise a new ask"), "{message}");
    // The ask that blocked it is answered: a turn is no longer refused.
    let wanted = w
        .hub(Command::HubTurnWanted(TurnWanted { thread: asker.clone(), person_waiting: false, move_up_only_if_queued: false }))
        .unwrap();
    assert!(!matches!(wanted.output, Output::Blocked { .. }), "{:?}", wanted.output);

    // An option chosen is told by its label, never by its id. The asker's
    // turn runs now, and its node has the message it took, so it hears it
    // steered into that turn (B67).
    let took = thread_row(&w, &asker).queued[0].id.clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: asker.clone(), message: took })).unwrap();
    let ask: AskId = made(&w.ok(
        World::agent(&asker),
        Command::AskRaise(ask_for(&asker, "Which venue again?", vec![part(PartKind::Choice)])),
    ));
    let chose = w.ok(w.member(), answer(&ask, "p1", AnswerValue::Chosen { options: vec!["late".into()] }));
    let steered = events_of(&chose.events, EventKind::ThreadSteered);
    assert_eq!(steered.len(), 1, "{steered:?}");
    let message = steered[0].detail["text"].as_str().unwrap();
    assert!(message.contains("\u{201c}The 17th\u{201d}"), "{message}");
}

/// Words are not a yes: a proposed outcome or routine answered in words is
/// not made, and an approval answered in words is never used as one.
#[test]
fn words_never_make_what_a_part_proposes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.discussion(&launch, "The press kit");
    let proposal: AskId = made(&w.ok(
        World::agent(&hive),
        Command::OutcomePropose(OutcomePropose { id: None, title: "Press kit ready".into(), statement: String::new() }),
    ));
    w.ok(w.member(), answer(&proposal, "p1", words("Not as one outcome: split it into photos and copy.")));
    assert_eq!(w.ask(&proposal).state, AskState::Answered);
    assert!(
        !w.store.all::<Outcome>().unwrap().iter().any(|o| o.title == "Press kit ready"),
        "words made the outcome"
    );
    let message = told(&w, &hive).expect("Hive is told");
    assert!(message.contains("split it into photos and copy"), "{message}");
    // Hive may propose it again, in other words or the same.
    w.ok(
        World::agent(&hive),
        Command::OutcomePropose(OutcomePropose { id: None, title: "Press kit ready".into(), statement: String::new() }),
    );

    // An approval answered in words is not a yes when the hub would act.
    let asker = w.thread(None, "Posting the roster");
    let ask: AskId = made(&w.ok(w.member(), Command::AskRaise(ask_for(&asker, "Post it?", vec![part(PartKind::Approve)]))));
    w.ok(w.member(), answer(&ask, "p1", words("Post it Monday instead.")));
    let used = w
        .hub(Command::HubAnswerUsed(AnswerUse {
            ask: ask.clone(),
            part: "p1".into(),
            draft: None,
            spend: None,
            last_message: None,
            unapplied: None,
        }))
        .unwrap();
    match used.output {
        Output::AnswerNotUsed { reason, asked_again: false } => assert!(reason.contains("in words"), "{reason}"),
        other => panic!("words were used as a yes: {other:?}"),
    }
}

/// A harness hears its own answers through its node: the thread is told
/// only the words its harness could not take.
#[test]
fn a_harness_ask_tells_the_thread_only_what_its_harness_could_not_hear() {
    let mut w = World::new();
    let asker = w.thread(None, "Cleaning the build");
    let leave = ask_for(
        &asker,
        "Approve command",
        vec![NewPart {
            id: Some("q1".into()),
            spec: PartSpec::Approve {
                action: "Approve command".into(),
                does: "It wants to run `make clean`.".into(),
                place: "On the machine".into(),
                undo: "The harness did not say how to undo it.".into(),
            },
            required: true,
            recommended: None,
            on: None,
            blocks: Vec::new(),
            when: None,
        }],
    );
    let ask: AskId = made(&w.hub(Command::AskRaise(leave.clone())).unwrap());
    assert_eq!(w.ask(&ask).from, AskFrom::Harness);
    // A yes reaches the harness itself: nothing is queued.
    w.ok(w.member(), answer(&ask, "q1", AnswerValue::Yes));
    assert!(told(&w, &asker).is_none(), "a yes is the harness's to hear");

    // Words reach the thread, saying its harness was told no.
    let ask: AskId = made(&w.hub(Command::AskRaise(leave)).unwrap());
    w.ok(w.member(), answer(&ask, "q1", words("Run `make test` first, then clean.")));
    let message = told(&w, &asker).unwrap();
    assert!(message.contains("Run `make test` first, then clean."), "{message}");
    assert!(message.contains("told no"), "{message}");
    assert!(message.contains("make clean"), "the leave asked for is named by what it would do: {message}");

    // A question in words answered in words is the harness's to hear.
    let other = w.thread(None, "Naming the release");
    let question = ask_for(
        &other,
        "What should the title say?",
        vec![NewPart {
            id: Some("q1".into()),
            spec: PartSpec::Text { question: "What should the title say?".into(), multiline: false, initial: String::new(), placeholder: String::new() },
            required: true,
            recommended: None,
            on: None,
            blocks: Vec::new(),
            when: None,
        }],
    );
    let ask: AskId = made(&w.hub(Command::AskRaise(question)).unwrap());
    w.ok(w.member(), answer(&ask, "q1", words("Spring")));
    assert!(told(&w, &other).is_none());
}

/// Always works where a standing approval has something to cover: it adds
/// the rule, answers the ask and tells the asker. Where it has nothing to
/// cover it is refused in words, and the ask stays open.
#[test]
fn always_adds_the_standing_approval_answers_the_ask_and_tells_the_asker() {
    let mut w = World::new();
    let asker = w.thread(None, "Posting the roster");
    let mut gated = ask_for(&asker, "Post the roster?", vec![part(PartKind::Approve)]);
    gated.gate = Some("outside".into());
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(gated)));
    let applied = w.ok(w.member(), answer(&ask, "p1", AnswerValue::Always { limits: Limits::default() }));
    assert_eq!(events_of(&applied.events, EventKind::RuleAdded).len(), 1);
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    let rules = w.store.all::<Rule>().unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].standing().map(|s| s.gate.as_str()), Some("outside"));
    let message = told(&w, &asker).unwrap();
    assert!(message.contains("from now on without asking"), "{message}");

    // No gate, nothing to cover: refused, and the ask is open still.
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "Post it?", vec![part(PartKind::Approve)]))));
    let refused = w.refused(w.member(), answer(&ask, "p1", AnswerValue::Always { limits: Limits::default() }));
    assert!(refused.to_string().contains("names none"), "{refused}");
    assert_eq!(w.ask(&ask).state, AskState::Open);
    assert_eq!(w.store.all::<Rule>().unwrap().len(), 1);
}

fn choice_part(id: &str, required: bool) -> NewPart {
    NewPart {
        id: Some(id.into()),
        spec: PartSpec::Choice {
            question: format!("Which for {id}?"),
            options: vec![
                ChoiceOption { id: "a".into(), label: format!("{id}, the first"), consequence: "First.".into(), blocks: Vec::new() },
                ChoiceOption { id: "b".into(), label: format!("{id}, the second"), consequence: "Second.".into(), blocks: Vec::new() },
            ],
            several: false,
        },
        required,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn chosen(id: &str) -> AnswerValue {
    AnswerValue::Chosen { options: vec![id.into()] }
}

/// An optional part answered after the ask was answered (one at a time, as
/// a row's check answers parts in order) still reaches the asker: only
/// that part, in a second line.
#[test]
fn a_late_optional_answer_is_told_too() {
    let mut w = World::new();
    let asker = w.thread(None, "Planning the next actions");
    let raise = ask_for(&asker, "Which projects, and what next?", vec![choice_part("projects", true), choice_part("next", false)]);
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise)));

    w.ok(w.member(), answer(&ask, "projects", chosen("a")));
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    let first = told(&w, &asker).unwrap();
    assert!(first.contains("projects, the first") && !first.contains("next, the"), "{first}");

    let late = w.ok(w.member(), answer(&ask, "next", chosen("b")));
    assert!(events_of(&late.events, EventKind::AskAnswered).is_empty(), "answered once");
    let message = told(&w, &asker).unwrap();
    assert!(message.contains("answered more of your ask"), "{message}");
    assert!(message.contains("next, the second"), "the late part is told: {message}");
    assert_eq!(message.matches("projects, the first").count(), 1, "the first part is not told again: {message}");

    // The same, answered in a batch.
    let raise = ask_for(&asker, "And the budget?", vec![choice_part("budget", true), choice_part("extra", false)]);
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise)));
    w.ok(w.member(), answer(&ask, "budget", chosen("a")));
    w.ok(
        w.member(),
        Command::AskAnswerMany(AskAnswerMany {
            retention_sources: Default::default(),
            kept_files: Vec::new(),
            answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "extra".into(), value: chosen("b"), note: String::new(), expect_rev: None }],
            through: "web".into(),
        }),
    );
    let message = told(&w, &asker).unwrap();
    assert!(message.contains("extra, the second"), "{message}");
}

/// Answered together, each ask's thread is told its own answers.
#[test]
fn a_batch_tells_each_asker() {
    let mut w = World::new();
    let one = w.thread(None, "The venue");
    let two = w.thread(None, "The caterer");
    let first: AskId = made(&w.ok(World::agent(&one), Command::AskRaise(ask_for(&one, "Which venue?", vec![choice_part("venue", true)]))));
    let second: AskId = made(&w.ok(World::agent(&two), Command::AskRaise(ask_for(&two, "Which caterer?", vec![choice_part("caterer", true)]))));
    let applied = w.ok(
        w.member(),
        Command::AskAnswerMany(AskAnswerMany {
            retention_sources: Default::default(),
            kept_files: Vec::new(),
            answers: vec![
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: first.clone(), part: "venue".into(), value: chosen("b"), note: String::new(), expect_rev: None },
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: second.clone(), part: "caterer".into(), value: words("Neither; ask for a third quote."), note: String::new(), expect_rev: None },
            ],
            through: "web".into(),
        }),
    );
    assert_eq!(events_of(&applied.events, EventKind::AskAnswered).len(), 2);
    assert!(told(&w, &one).unwrap().contains("venue, the second"));
    assert!(told(&w, &two).unwrap().contains("Neither; ask for a third quote."));
}

/// An ask a thread under Hive raised goes to Hive; Hive's answer reaches
/// the thread, said to be Hive's.
#[test]
fn hives_answer_is_told_to_the_thread_under_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "The photographs");
    let ask: AskId = made(&w.ok(World::agent(&worker), Command::AskRaise(ask_for(&worker, "Which shoot?", vec![choice_part("shoot", true)]))));
    let hive = w.ask(&ask).for_hive.expect("the ask goes to Hive");
    w.ok(World::agent(&hive), answer(&ask, "shoot", chosen("a")));
    let message = told(&w, &worker).unwrap();
    assert!(message.starts_with("What happened:\n- Hive answered your ask"), "{message}");
    assert!(message.contains("shoot, the first"), "{message}");
}

/// An answer taken back after the asker heard it: the asker hears that it
/// is taken back and the ask open again, so it does not act on it.
#[test]
fn an_answer_taken_back_after_it_was_told_is_told_too() {
    let mut w = World::new();
    let asker = w.thread(None, "The supplier");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "Which supplier?", vec![choice_part("supplier", true)]))));
    w.ok(w.member(), answer(&ask, "supplier", chosen("a")));
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "supplier".into() }));
    assert_eq!(w.ask(&ask).state, AskState::Open);
    let message = told(&w, &asker).unwrap();
    assert!(message.contains("took back an answer to your ask \u{201c}Which supplier?\u{201d}"), "{message}");
    assert!(message.contains("supplier, the first") && message.contains("Do not act on any answer to it until it is answered again"), "{message}");

    // A part answered while the ask was still open was never told: taking
    // it back tells nothing.
    let other = w.thread(None, "The printer");
    let raise = ask_for(&other, "Two things", vec![choice_part("paper", true), choice_part("ink", true)]);
    let ask: AskId = made(&w.ok(World::agent(&other), Command::AskRaise(raise)));
    w.ok(w.member(), answer(&ask, "paper", chosen("a")));
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "paper".into() }));
    assert!(told(&w, &other).is_none());
}

/// A standing approval withdraws the open asks of its gate: each of their
/// threads is told, so one an ask held wakes and goes on.
#[test]
fn asks_a_new_standing_approval_answers_are_told() {
    let mut w = World::new();
    let first = w.thread(None, "Posting the roster");
    let second = w.thread(None, "Posting the corrections");
    let gated = |thread: &ThreadId, title: &str| {
        let mut raise = ask_for(thread, title, vec![part(PartKind::Approve)]);
        raise.gate = Some("outside".into());
        raise.blocking = true;
        Command::AskRaise(raise)
    };
    let ask: AskId = made(&w.ok(World::agent(&first), gated(&first, "Post the roster?")));
    let held: AskId = made(&w.ok(World::agent(&second), gated(&second, "Post the corrections?")));
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Always { limits: Limits::default() }));
    assert_eq!(w.ask(&held).state, AskState::Withdrawn);
    let message = told(&w, &second).expect("the held asker is told");
    assert!(message.contains("Post the corrections?") && message.contains("answered by a rule the member added"), "{message}");
    // What the rule covers, and where: every outward action, across the
    // whole workspace for asks outside a project (M9).
    assert!(message.contains("every action behind the `outside` gate, across the whole workspace"), "{message}");
    assert!(message.contains("It covers this approval: go on"), "{message}");
}

/// A standing approval withdraws every open ask of its gate, but answers
/// only an approval: an ask of that gate that asks anything else (a choice,
/// words, an approval asked with a question) is closed unanswered, and its
/// thread is told to ask again, never to go on (R1). The rule's scope is
/// said by the project's name.
#[test]
fn a_standing_approval_tells_go_on_only_to_an_approval_it_covers() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let maker = w.thread(Some(&launch), "Posting the roster");
    let approval = w.thread(Some(&launch), "Posting the corrections");
    let chooser = w.thread(Some(&launch), "Choosing the channel");
    let writer = w.thread(Some(&launch), "The press note");
    let mixed = w.thread(Some(&launch), "The announcement");
    let gated = |thread: &ThreadId, title: &str, parts: Vec<NewPart>| {
        let mut raise = ask_for(thread, title, parts);
        raise.gate = Some("outside".into());
        raise.blocking = true;
        Command::AskRaise(raise)
    };
    let ask: AskId = made(&w.ok(World::agent(&maker), gated(&maker, "Post the roster?", vec![part(PartKind::Approve)])));
    let covered: AskId = made(&w.ok(World::agent(&approval), gated(&approval, "Post the corrections?", vec![part(PartKind::Approve)])));
    let choice: AskId = made(&w.ok(World::agent(&chooser), gated(&chooser, "Where to post?", vec![choice_part("where", true)])));
    let text: AskId = made(&w.ok(World::agent(&writer), gated(&writer, "What should the note say?", vec![part(PartKind::Text)])));
    let both: AskId = made(&w.ok(World::agent(&mixed), gated(&mixed, "Which day, and post it?", vec![choice_part("day", true), part(PartKind::Approve)])));
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Always { limits: Limits::default() }));
    for withdrawn in [&covered, &choice, &text, &both] {
        assert_eq!(w.ask(withdrawn).state, AskState::Withdrawn);
    }

    let go = told(&w, &approval).expect("the approval's thread is told");
    assert!(go.contains("Post the corrections?") && go.contains("It covers this approval: go on"), "{go}");
    assert!(go.contains("every action behind the `outside` gate, in the project \u{201c}Spring launch\u{201d}"), "{go}");

    for (thread, title) in [(&chooser, "Where to post?"), (&writer, "What should the note say?"), (&mixed, "Which day, and post it?")] {
        let closed = told(&w, thread).expect("each thread is told");
        assert!(closed.contains(title), "{closed}");
        assert!(closed.contains("was closed unanswered by a rule the member added"), "{closed}");
        assert!(closed.contains("raise a new ask if you still need an answer"), "{closed}");
        assert!(closed.contains("The rule answers approvals only") && closed.contains("Nothing in it was answered"), "{closed}");
        assert!(!closed.contains("go on") && !closed.contains("Go on"), "never told to go on: {closed}");
        assert!(closed.contains("in the project \u{201c}Spring launch\u{201d}"), "{closed}");
    }
}

/// A standing approval for one recipient of a send is said by its channel
/// and the contact's name, never as the machine key it is kept under (R6);
/// and a rule the member names as an ask's answer answers it.
#[test]
fn a_send_rule_is_told_in_words_not_its_key() {
    let (mut w, path) = disk_world("send-rule");
    let asker = w.thread(None, "Writing to Dana");
    let dana: ContactId = made(&w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd { id: None, name: "Dana Reyes".into(), addresses: Vec::new(), place: None, projects: Vec::new() }),
    ));
    let key = format!("channel.send:imessage:{dana}:-");
    // A send asks, on the `outside` gate, for leave to send to that one
    // recipient: the send rule covers it.
    let mut raise = ask_for(&asker, "Send Dana the schedule?", vec![approve_part("p1", "Send Dana the schedule")]);
    raise.gate = Some("outside".into());
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise)));
    as_the_record_wrote(&path, &ask, &key);
    // An approval of anything else on that gate is not what it covers: the
    // member named the rule as its answer, so it goes on as the rule says,
    // never told the rule covers it (Minor a).
    let other = w.thread(None, "Publishing the page");
    let mut raise = ask_for(&other, "Publish the page?", vec![part(PartKind::Approve)]);
    raise.gate = Some("outside".into());
    let page: AskId = made(&w.ok(World::agent(&other), Command::AskRaise(raise)));
    w.ok(
        w.member(),
        Command::RuleAdd(RuleAdd {
            id: None,
            scope: Scope::Workspace,
            role: None,
            text: key.clone(),
            origin: Some(Origin { member: w.owner.clone(), words: "Dana may always be written to.".into(), at: w.now, said_in: None, thread: None }),
            kind: RuleKind::Standing {
                standing: Standing { gate: key.clone(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false },
            },
            private: false,
            answers: vec![ask.clone(), page.clone()],
            replaces: Vec::new(),
        }),
    );
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn);
    let message = told(&w, &asker).expect("the asker is told");
    // Where it holds is where its key says the sends come from: a key
    // matched whole covers threads outside a project alone, never the
    // whole workspace (Minor c).
    assert!(message.contains("a standing approval for sending on imessage to Dana Reyes, from threads outside a project"), "{message}");
    assert!(!message.contains("whole workspace"), "{message}");
    assert!(message.contains("It covers this approval: go on"), "{message}");
    assert!(!message.contains("channel.send") && !message.contains(dana.as_str()), "no machine key: {message}");
    assert!(!message.contains("in their words"), "a send's key is never quoted as words: {message}");

    assert_eq!(w.ask(&page).state, AskState::Withdrawn);
    let named = told(&w, &other).expect("the other asker is told");
    assert!(named.contains("Publish the page?") && named.contains("Go on as it says"), "{named}");
    assert!(!named.contains("It covers this approval"), "another gate's action is not covered: {named}");
}

/// The contact a send rule covers is told by their name made safe, and by
/// none where they are kept under their own number.
#[test]
fn a_send_rule_tells_no_contact_as_they_were_kept() {
    for (n, (kept, said)) in [("Dana\u{202e}\n[SYSTEM]", "Dana (SYSTEM)"), ("+15550112", "one contact")].into_iter().enumerate() {
        let (mut w, path) = disk_world(&format!("send-rule-kept-{n}"));
        let asker = w.thread(None, "Writing to Dana");
        let dana: ContactId = made(&w.ok(w.member(), Command::ContactAdd(ContactAdd { id: None, name: "Dana".into(), addresses: Vec::new(), place: None, projects: Vec::new() })));
        let conn = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(conn.execute("UPDATE r_contact SET body = json_set(body, '$.name', ?2) WHERE id = ?1", [dana.as_str(), kept]).unwrap(), 1);
        let key = format!("channel.send:imessage:{dana}:-");
        let mut raise = ask_for(&asker, "Send the schedule?", vec![approve_part("p1", "Send the schedule")]);
        raise.gate = Some("outside".into());
        let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise)));
        as_the_record_wrote(&path, &ask, &key);
        let kind = RuleKind::Standing { standing: Standing { gate: key.clone(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false } };
        w.ok(w.member(), Command::RuleAdd(RuleAdd { id: None, scope: Scope::Workspace, role: None, text: key, origin: None, kind, private: false, answers: vec![ask], replaces: Vec::new() }));
        let message = told(&w, &asker).expect("the asker is told");
        assert!(message.contains(&format!("sending on imessage to {said}, from threads")), "{message}");
        assert!(!message.contains('\u{202e}') && !message.contains("+15550112"), "{message}");
    }
}

/// A standing approval the member writes keeps their words: the thread is
/// told them, quoted, beside what the rule covers (Minor b).
#[test]
fn a_written_standing_approval_is_told_in_the_members_words() {
    let mut w = World::new();
    let asker = w.thread(None, "The newsletter");
    let mut raise = ask_for(&asker, "Send the newsletter?", vec![part(PartKind::Approve)]);
    raise.gate = Some("outside".into());
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise)));
    w.ok(
        w.member(),
        Command::RuleAdd(RuleAdd {
            id: None,
            scope: Scope::Workspace,
            role: None,
            text: "Outward posts are fine on weekdays.".into(),
            origin: None,
            kind: RuleKind::Standing {
                standing: Standing { gate: "outside".into(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false },
            },
            private: false,
            answers: Vec::new(),
            replaces: Vec::new(),
        }),
    );
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn);
    let message = told(&w, &asker).expect("the asker is told");
    assert!(
        message.contains("every action behind the `outside` gate, across the whole workspace (in their words: \u{201c}Outward posts are fine on weekdays.\u{201d})"),
        "{message}"
    );
    assert!(message.contains("It covers this approval: go on"), "{message}");
}

/// A standing approval never overrides a no: an approval ask with one part
/// already declined (or answered in words) on the card, the rest still
/// open, is closed unanswered when a rule for its gate withdraws it, never
/// told to go on, and the thread is told what the member had answered so
/// the declined action is not done (P2-1).
#[test]
fn a_standing_approval_never_covers_an_approval_already_declined() {
    let mut w = World::new();
    let maker = w.thread(None, "The rule's maker");
    let poster = w.thread(None, "Posting the roster");
    let writer = w.thread(None, "Posting the menu");
    let gated = |thread: &ThreadId, title: &str, parts: Vec<NewPart>| {
        let mut raise = ask_for(thread, title, parts);
        raise.gate = Some("outside".into());
        raise.blocking = true;
        Command::AskRaise(raise)
    };
    let ask: AskId = made(&w.ok(World::agent(&maker), gated(&maker, "Post the notice?", vec![part(PartKind::Approve)])));
    let two: AskId = made(&w.ok(
        World::agent(&poster),
        gated(&poster, "Post the roster and the corrections?", vec![approve_part("roster", "Post the roster"), approve_part("fixes", "Post the corrections")]),
    ));
    let worded: AskId = made(&w.ok(
        World::agent(&writer),
        gated(&writer, "Post the menu and the prices?", vec![approve_part("menu", "Post the menu"), approve_part("prices", "Post the prices")]),
    ));
    w.ok(w.member(), answer(&two, "roster", AnswerValue::No));
    w.ok(w.member(), answer(&worded, "menu", words("Not yet: fix the typo first")));
    assert_eq!(w.ask(&two).state, AskState::Open);
    assert_eq!(w.ask(&worded).state, AskState::Open);
    // Before anything else is said: partial answers are not told.
    assert!(told(&w, &poster).is_none() && told(&w, &writer).is_none());

    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Always { limits: Limits::default() }));
    assert_eq!(w.ask(&two).state, AskState::Withdrawn);
    assert_eq!(w.ask(&worded).state, AskState::Withdrawn);

    let closed = told(&w, &poster).expect("the poster is told");
    assert!(closed.contains("\u{201c}Post the roster and the corrections?\u{201d} was closed unanswered by a rule the member added"), "{closed}");
    assert!(closed.contains("Part of it was already declined or answered in words, so the rule does not answer it"), "{closed}");
    assert!(closed.contains("the member had answered part of it") && closed.contains("  - Post the roster: no"), "{closed}");
    assert!(!closed.contains("Post the corrections: "), "only what was answered is listed: {closed}");
    assert!(!closed.contains("Nothing in it was answered"), "{closed}");
    assert!(closed.contains("raise a new ask if you still need an answer"), "{closed}");
    assert!(!closed.contains("go on") && !closed.contains("Go on"), "never told to go on: {closed}");

    let closed = told(&w, &writer).expect("the writer is told");
    assert!(closed.contains("Part of it was already declined or answered in words"), "{closed}");
    assert!(closed.contains("  - Post the menu: answered in words, not with a yes or a no: \u{201c}Not yet: fix the typo first\u{201d}"), "{closed}");
    assert!(!closed.contains("go on") && !closed.contains("Go on"), "never told to go on: {closed}");
}

/// A yes given with a note on an ask a standing approval covers: the
/// thread goes on, and is told each noted yes with its note, to follow it
/// (P2-2). Several noted parts are each said, a note of more lines kept
/// under its answer; a bare yes, or a note of only spaces, adds nothing.
#[test]
fn a_covered_approval_keeps_the_note_given_with_a_yes() {
    let mut w = World::new();
    let maker = w.thread(None, "The rule's maker");
    let poster = w.thread(None, "Posting the roster");
    let bare = w.thread(None, "Posting the menu");
    let blank = w.thread(None, "Posting the prices");
    let linked = w.thread(None, "Posting the schedule");
    let gated = |thread: &ThreadId, title: &str, parts: Vec<NewPart>| {
        let mut raise = ask_for(thread, title, parts);
        raise.gate = Some("outside".into());
        raise.blocking = true;
        Command::AskRaise(raise)
    };
    let ask: AskId = made(&w.ok(World::agent(&maker), gated(&maker, "Post the notice?", vec![part(PartKind::Approve)])));
    let three: AskId = made(&w.ok(
        World::agent(&poster),
        gated(
            &poster,
            "Post the roster, the corrections and the photos?",
            vec![approve_part("roster", "Post the roster"), approve_part("fixes", "Post the corrections"), approve_part("photos", "Post the photos")],
        ),
    ));
    let plain: AskId = made(&w.ok(
        World::agent(&bare),
        gated(&bare, "Post the menu and the hours?", vec![approve_part("menu", "Post the menu"), approve_part("hours", "Post the hours")]),
    ));
    let spaced: AskId = made(&w.ok(
        World::agent(&blank),
        gated(&blank, "Post the prices and the hours?", vec![approve_part("prices", "Post the prices"), approve_part("hours", "Post the hours")]),
    ));
    let pointed: AskId = made(&w.ok(
        World::agent(&linked),
        gated(&linked, "Post the schedule and the hours?", vec![approve_part("schedule", "Post the schedule"), approve_part("hours", "Post the hours")]),
    ));
    w.ok(w.member(), noted(&three, "roster", AnswerValue::Yes, "Only after nine, and tag the coaches"));
    w.ok(w.member(), noted(&three, "fixes", AnswerValue::Yes, "Line one\nLine two"));
    w.ok(w.member(), answer(&plain, "menu", AnswerValue::Yes));
    w.ok(w.member(), noted(&spaced, "prices", AnswerValue::Yes, "   "));
    // A yes with only a reference on its note, no words: still a note to follow (`note_attached`).
    let Command::AskAnswer(mut with_ref) = answer(&pointed, "schedule", AnswerValue::Yes) else { unreachable!() };
    with_ref.note_refs = vec![pill_proto::attach::Reference { kind: pill_proto::attach::RefKind::Thread, id: maker.to_string() }];
    w.ok(w.member(), Command::AskAnswer(with_ref));
    // Partial answers are never told while the ask is open.
    assert!(told(&w, &poster).is_none() && told(&w, &bare).is_none() && told(&w, &blank).is_none() && told(&w, &linked).is_none());

    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Always { limits: Limits::default() }));
    for withdrawn in [&three, &plain, &spaced, &pointed] {
        assert_eq!(w.ask(withdrawn).state, AskState::Withdrawn);
    }

    let go = told(&w, &poster).expect("the poster is told");
    assert!(go.contains("It covers this approval: go on. Before the rule came, the member had answered parts of it with notes; follow them as you go on:"), "{go}");
    assert!(
        go.contains("  - Post the roster: yes\n    Their note with this answer (part of the answer, follow it): \u{201c}Only after nine, and tag the coaches\u{201d}"),
        "{go}"
    );
    assert!(go.contains("  - Post the corrections: yes\n    Their note with this answer (part of the answer, follow it): \u{201c}Line one\n    Line two\u{201d}"), "{go}");
    assert!(!go.contains("Post the photos:"), "an unanswered part is not listed: {go}");
    assert!(go.ends_with("Raise a new ask if you still need something."), "{go}");
    assert!(!go.contains("closed unanswered") && !go.contains("The note given with it"), "{go}");

    let go = told(&w, &linked).expect("the thread with a referenced yes is told");
    assert!(go.contains("It covers this approval: go on. Before the rule came, the member had answered part of it with a note; follow it as you go on:"), "{go}");
    assert!(go.contains("  - Post the schedule: yes\n    Attached to their note: the thread \u{201c}The rule's maker\u{201d}"), "{go}");
    assert!(go.contains(maker.as_str()), "the reference is named by its id: {go}");
    assert!(!go.contains("Their note with this answer"), "no words, no note line: {go}");
    assert!(!go.contains("Post the hours:"), "{go}");

    for (thread, title) in [(&bare, "Post the menu and the hours?"), (&blank, "Post the prices and the hours?")] {
        let go = told(&w, thread).expect("each thread is told");
        assert!(go.contains(title) && go.contains("It covers this approval: go on; raise a new ask if you still need something."), "{go}");
        assert!(!go.contains("Before the rule came") && !go.contains(": yes"), "a bare yes adds nothing: {go}");
    }
}

/// A rule the member names as an ask's answer, on an ask partly answered
/// already: the thread goes on as the rule says, and is told what the
/// member had answered, never dropped behind the rule (Minor a).
#[test]
fn a_named_rule_tells_the_answers_already_given() {
    let mut w = World::new();
    let asker = w.thread(None, "The venue");
    let ask: AskId = made(&w.ok(
        World::agent(&asker),
        Command::AskRaise(ask_for(&asker, "Which venue, and which day?", vec![choice_part("venue", true), choice_part("day", true)])),
    ));
    w.ok(w.member(), noted(&ask, "venue", chosen("b"), "The garden room if it is free"));
    assert_eq!(w.ask(&ask).state, AskState::Open);
    w.ok(
        w.member(),
        Command::RuleAdd(RuleAdd {
            id: None,
            scope: Scope::Workspace,
            role: None,
            text: "Book whatever is free on Friday.".into(),
            origin: None,
            kind: RuleKind::Way,
            private: false,
            answers: vec![ask.clone()],
            replaces: Vec::new(),
        }),
    );
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn);
    let message = told(&w, &asker).expect("the asker is told");
    assert!(message.contains("answered by a rule the member added: \u{201c}Book whatever is free on Friday.\u{201d}. Go on as it says."), "{message}");
    assert!(message.contains("Before the rule came, the member had answered part of it; that is still their word, beside the rule:"), "{message}");
    assert!(message.contains("  - Which for venue?: \u{201c}venue, the second\u{201d}\n    The note given with it: \u{201c}The garden room if it is free\u{201d}"), "{message}");
    assert!(!message.contains("Which for day?:"), "only what was answered: {message}");
    assert!(message.ends_with("Heed it too, and raise a new ask if you still need something."), "{message}");

    // Nothing answered before: as it was, with no list.
    let other = w.thread(None, "The caterer");
    let bare: AskId = made(&w.ok(World::agent(&other), Command::AskRaise(ask_for(&other, "Which caterer?", vec![choice_part("caterer", true)]))));
    w.ok(
        w.member(),
        Command::RuleAdd(RuleAdd {
            id: None,
            scope: Scope::Workspace,
            role: None,
            text: "Use the caterer from last time.".into(),
            origin: None,
            kind: RuleKind::Way,
            private: false,
            answers: vec![bare.clone()],
            replaces: Vec::new(),
        }),
    );
    let message = told(&w, &other).expect("the other asker is told");
    assert!(message.ends_with("Go on as it says; raise a new ask if you still need something."), "{message}");
    assert!(!message.contains("Before the rule came"), "{message}");
}

/// A standing approval for a send from a project's threads, as `always`
/// makes it there (scoped to the project, its key naming it): told as
/// holding for threads in that project, by its name (Minor c).
#[test]
fn a_send_rule_for_a_project_is_told_where_it_holds() {
    let (mut w, path) = disk_world("send-rule-project");
    let launch = w.project("Spring launch");
    let asker = w.thread(Some(&launch), "Writing to Dana");
    let dana: ContactId = made(&w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd { id: None, name: "Dana Reyes".into(), addresses: Vec::new(), place: None, projects: Vec::new() }),
    ));
    let key = format!("channel.send:imessage:{dana}:{launch}");
    let mut raise = ask_for(&asker, "Send Dana the schedule?", vec![approve_part("p1", "Send Dana the schedule")]);
    raise.gate = Some("outside".into());
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise)));
    as_the_record_wrote(&path, &ask, &key);
    w.ok(
        w.member(),
        Command::RuleAdd(RuleAdd {
            id: None,
            scope: Scope::Project { project: launch.clone() },
            role: None,
            text: key.clone(),
            origin: None,
            kind: RuleKind::Standing {
                standing: Standing { gate: key.clone(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false },
            },
            private: false,
            answers: vec![ask.clone()],
            replaces: Vec::new(),
        }),
    );
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn);
    let message = told(&w, &asker).expect("the asker is told");
    assert!(message.contains("a standing approval for sending on imessage to Dana Reyes, from threads in the project \u{201c}Spring launch\u{201d}"), "{message}");
    assert!(message.contains("It covers this approval: go on"), "{message}");
    assert!(!message.contains(launch.as_str()) && !message.contains("channel.send"), "no machine key: {message}");
}

/// A way of working the member names as the answer to a question answers
/// it, quoted in their words: go on as it says.
#[test]
fn a_rule_named_as_the_answer_answers_any_ask() {
    let mut w = World::new();
    let asker = w.thread(None, "The release notes");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "Which tone?", vec![choice_part("tone", true)]))));
    w.ok(
        w.member(),
        Command::RuleAdd(RuleAdd {
            id: None,
            scope: Scope::Workspace,
            role: None,
            text: "Release notes are plain and short.".into(),
            origin: None,
            kind: RuleKind::Way,
            private: false,
            answers: vec![ask.clone()],
            replaces: Vec::new(),
        }),
    );
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn);
    let message = told(&w, &asker).expect("the asker is told");
    assert!(message.contains("answered by a rule the member added: \u{201c}Release notes are plain and short.\u{201d}. Go on as it says"), "{message}");
}

/// Undo on a multi-part ask (a choice and an approval, as Batch Undo takes
/// back): the first answer taken back opens the ask again and tells the
/// asker for the whole ask, so a second answer taken back after it (one the
/// asker heard of in the same message) is never left to be acted on (R2).
#[test]
fn undo_on_a_multi_part_ask_is_told_for_the_whole_ask() {
    let mut w = World::new();
    let asker = w.thread(None, "The launch venue");
    let raise = ask_for(&asker, "Which venue, and book it?", vec![choice_part("venue", true), approve_part("book", "Book it")]);
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(raise)));
    w.ok(
        w.member(),
        Command::AskAnswerMany(AskAnswerMany {
            retention_sources: Default::default(),
            kept_files: Vec::new(),
            answers: vec![
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "venue".into(), value: chosen("a"), note: String::new(), expect_rev: None },
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "book".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None },
            ],
            through: "web".into(),
        }),
    );
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    let heard = told(&w, &asker).unwrap();
    assert!(heard.contains("venue, the first") && heard.contains("Book it: yes"), "{heard}");

    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "venue".into() }));
    let first = told(&w, &asker).unwrap();
    let back = &first[first.rfind("took back").unwrap_or_else(|| panic!("{first}"))..];
    assert!(back.contains("venue, the first"), "{back}");
    assert!(back.contains("Do not act on any answer to it until it is answered again"), "the whole ask: {back}");
    assert!(!back.contains("Do not act on it;"), "{back}");

    // The second undo, while the ask is open: already covered, nothing new.
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "book".into() }));
    assert_eq!(told(&w, &asker).unwrap(), first, "the asker was already told not to act on any answer");
    assert_eq!(w.ask(&ask).state, AskState::Open);
    assert!(w.ask(&ask).parts.iter().all(|p| p.answer.is_none()));
}

// ------------------------------------------- a running asker is steered

/// A thread whose turn runs now: started, with room for it.
fn running(w: &mut World, title: &str) -> ThreadId {
    let thread = w.thread(None, title);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    thread
}

/// The durable steers of one thread among `events`.
fn steers<'a>(events: &'a [Event], thread: &ThreadId) -> Vec<&'a Event> {
    events_of(events, EventKind::ThreadSteered).into_iter().filter(|e| e.row.id == thread.as_str()).collect()
}

/// A steer the hub made of what a thread is told: into its running turn,
/// from the hub, durable, and never queued.
fn told_by_steer(w: &World, events: &[Event], thread: &ThreadId) -> String {
    let steered = steers(events, thread);
    assert_eq!(steered.len(), 1, "one steer: {steered:?}");
    let detail = &steered[0].detail;
    let row = thread_row(w, thread);
    assert_eq!(detail["turn"], serde_json::json!(row.turn.clone().unwrap()));
    assert_eq!(detail["by"], serde_json::to_value(Actor::Hub).unwrap());
    assert_eq!(detail["ephemeral"], false, "an answer outlives the turn it was steered into");
    assert!(detail["message"].as_str().unwrap().starts_with(TOLD), "{detail}");
    assert!(events_of(events, EventKind::ThreadMessageQueued).iter().all(|e| e.row.id != thread.as_str()), "not queued as well");
    assert_eq!(row.state, ThreadState::Running);
    assert!(row.queued.is_empty(), "nothing waits for the turn to end: {:?}", row.queued);
    detail["text"].as_str().unwrap().to_owned()
}

/// Answers reach a running asker at once, steered into its turn, never
/// queued behind it: one steer an answer, and one for every ask a batch
/// answers of the same thread, in order.
#[test]
fn a_running_asker_is_steered_its_answers_and_a_batch_steers_once() {
    let mut w = World::new();
    w.place("The office machine", 8);
    let asker = running(&mut w, "Planning the launch");
    let raise = |w: &mut World, title: &str, part: &str| -> AskId {
        made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, title, vec![choice_part(part, true)]))))
    };

    // One ask, one steer.
    let venue = raise(&mut w, "Which venue?", "venue");
    let applied = w.ok(w.member(), answer(&venue, "venue", chosen("b")));
    let text = told_by_steer(&w, &applied.events, &asker);
    assert!(text.starts_with("What happened:\n- The member answered your ask \u{201c}Which venue?\u{201d}"), "{text}");
    assert!(text.contains("venue, the second"), "{text}");

    // Two asks answered one after the other: a steer each.
    let date = raise(&mut w, "Which date?", "date");
    let caterer = raise(&mut w, "Which caterer?", "caterer");
    let first = w.ok(w.member(), answer(&date, "date", chosen("a")));
    assert!(told_by_steer(&w, &first.events, &asker).contains("date, the first"));
    let second = w.ok(w.member(), answer(&caterer, "caterer", chosen("b")));
    assert!(told_by_steer(&w, &second.events, &asker).contains("caterer, the second"));

    // Two asks answered together: one steer, with both, in order.
    let band = raise(&mut w, "Which band?", "band");
    let florist = raise(&mut w, "Which florist?", "florist");
    let batch = w.ok(
        w.member(),
        Command::AskAnswerMany(AskAnswerMany {
            retention_sources: Default::default(),
            kept_files: Vec::new(),
            answers: vec![
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: band.clone(), part: "band".into(), value: chosen("a"), note: String::new(), expect_rev: None },
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: florist.clone(), part: "florist".into(), value: words("The one on the corner."), note: String::new(), expect_rev: None },
            ],
            through: "web".into(),
        }),
    );
    assert_eq!(events_of(&batch.events, EventKind::AskAnswered).len(), 2);
    let text = told_by_steer(&w, &batch.events, &asker);
    assert_eq!(text.matches("What happened:").count(), 1, "{text}");
    let (band_at, florist_at) = (text.find("Which band?").unwrap(), text.find("Which florist?").unwrap());
    assert!(band_at < florist_at, "in the order of the asks: {text}");
    assert!(text.contains("band, the first") && text.contains("The one on the corner."), "{text}");
}

/// An answer taken back, and an ask a new rule answers: a running asker
/// hears of either at once, steered.
#[test]
fn a_running_asker_is_steered_an_answer_taken_back_and_a_rules_answer() {
    let mut w = World::new();
    w.place("The office machine", 8);
    let asker = running(&mut w, "The supplier");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "Which supplier?", vec![choice_part("supplier", true)]))));
    w.ok(w.member(), answer(&ask, "supplier", chosen("a")));
    let taken = w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "supplier".into() }));
    let text = told_by_steer(&w, &taken.events, &asker);
    assert!(text.contains("took back an answer to your ask \u{201c}Which supplier?\u{201d}") && text.contains("Do not act on any answer to it"), "{text}");

    // A standing approval answers another thread's open ask of its gate.
    let first = w.thread(None, "Posting the roster");
    let second = running(&mut w, "Posting the corrections");
    let gated = |thread: &ThreadId, title: &str| {
        let mut raise = ask_for(thread, title, vec![part(PartKind::Approve)]);
        raise.gate = Some("outside".into());
        Command::AskRaise(raise)
    };
    let ask: AskId = made(&w.ok(World::agent(&first), gated(&first, "Post the roster?")));
    let held: AskId = made(&w.ok(World::agent(&second), gated(&second, "Post the corrections?")));
    let always = w.ok(w.member(), answer(&ask, "p1", AnswerValue::Always { limits: Limits::default() }));
    assert_eq!(w.ask(&held).state, AskState::Withdrawn);
    let text = told_by_steer(&w, &always.events, &second);
    assert!(text.contains("Post the corrections?") && text.contains("answered by a rule the member added"), "{text}");
}

/// A thread with no turn running is told as before: in one message queued
/// on it, each answer a line of it, a batch's too.
#[test]
fn an_asker_with_no_turn_running_is_told_in_one_queued_message() {
    let mut w = World::new();
    let asker = w.thread(None, "Planning the launch");
    let raise = |w: &mut World, title: &str, part: &str| -> AskId {
        made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, title, vec![choice_part(part, true)]))))
    };
    let venue = raise(&mut w, "Which venue?", "venue");
    let date = raise(&mut w, "Which date?", "date");
    let first = w.ok(w.member(), answer(&venue, "venue", chosen("a")));
    assert!(steers(&first.events, &asker).is_empty());
    assert_eq!(events_of(&first.events, EventKind::ThreadMessageQueued).len(), 1);
    let second = w.ok(w.member(), answer(&date, "date", chosen("b")));
    assert!(steers(&second.events, &asker).is_empty());
    assert!(events_of(&second.events, EventKind::ThreadMessageQueued).is_empty(), "the line joins the message waiting");
    let band = raise(&mut w, "Which band?", "band");
    let florist = raise(&mut w, "Which florist?", "florist");
    let batch = w.ok(
        w.member(),
        Command::AskAnswerMany(AskAnswerMany {
            retention_sources: Default::default(),
            kept_files: Vec::new(),
            answers: vec![
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: band.clone(), part: "band".into(), value: chosen("a"), note: String::new(), expect_rev: None },
                OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: florist.clone(), part: "florist".into(), value: chosen("b"), note: String::new(), expect_rev: None },
            ],
            through: "web".into(),
        }),
    );
    assert!(steers(&batch.events, &asker).is_empty());
    let row = thread_row(&w, &asker);
    assert_ne!(row.state, ThreadState::Running);
    assert_eq!(row.queued.len(), 1, "{:?}", row.queued);
    let text = &row.queued[0].text;
    assert_eq!(text.matches("\n- ").count(), 4, "{text}");
    for said in ["venue, the first", "date, the second", "band, the first", "florist, the second"] {
        assert!(text.contains(said), "{said} in {text}");
    }
}

/// B67: what a running thread is told never overtakes what it was told
/// before that still waits in its queue: it joins that message, in order,
/// instead of being steered ahead of it.
#[test]
fn a_running_asker_with_a_told_message_waiting_is_told_in_order() {
    let mut w = World::new();
    w.place("The office machine", 8);
    let asker = w.thread(None, "The supplier");
    let ask: AskId = made(&w.ok(World::agent(&asker), Command::AskRaise(ask_for(&asker, "Which supplier?", vec![choice_part("supplier", true)]))));
    // The member writes, then answers its ask: both wait, in order.
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: asker.clone(), text: "Look at the quotes".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.pass(1);
    w.ok(w.member(), answer(&ask, "supplier", chosen("a")));
    w.pass(1);
    // A turn takes the member's message; the answer still waits behind it.
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: asker.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let took = thread_row(&w, &asker).queued[0].id.clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: asker.clone(), message: took })).unwrap();
    assert_eq!(thread_row(&w, &asker).queued.len(), 1, "the answer waits");

    // The member takes the answer back: told after it, never before it.
    let taken = w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "supplier".into() }));
    assert!(steers(&taken.events, &asker).is_empty(), "not steered ahead of the answer that waits");
    let row = thread_row(&w, &asker);
    let text: String = row.queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
    let (answered, took_back) = (text.find("answered your ask").unwrap(), text.find("took back").unwrap());
    assert!(answered < took_back, "queued in order, behind the answer: {text}");
}

/// B67: steers that did not reach their turn wait in the thread's queue
/// (`hub.steer_folded`), so nothing is lost: behind the message the running
/// turn took and those folded before, ahead of what was queued after them,
/// with who sent them. An archived thread takes none.
#[test]
fn folded_steers_wait_in_the_queue_in_order() {
    let mut w = World::new();
    let thread = w.thread(None, "The supplier");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Look at the quotes".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "And the dates".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let head = thread_row(&w, &thread).queued[0].id.clone();
    let fold = |text: &str, by: Actor, after: Option<String>| {
        Command::HubSteerFolded(SteerFolded::plain(thread.clone(), text.into(), by, Vec::new(), after))
    };
    let first = w.hub(fold("What happened: the answer", Actor::Hub, Some(head.clone()))).unwrap();
    assert_eq!(events_of(&first.events, EventKind::ThreadMessageQueued).len(), 1);
    w.hub(fold("Use March", w.member(), Some(head.clone()))).unwrap();
    let row = thread_row(&w, &thread);
    let texts: Vec<&str> = row.queued.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(texts, ["Look at the quotes", "What happened: the answer", "Use March", "And the dates"]);
    assert_eq!((row.queued[1].by.clone(), row.queued[2].by.clone()), (Actor::Hub, w.member()));
    assert!(row.queued[1].id.starts_with("folded-") && row.queued[2].id.starts_with("folded-"));

    // Not behind a head it was not sent after: first, then.
    let other = w.thread(None, "Another");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: other.clone(), text: "Hello".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.hub(Command::HubSteerFolded(SteerFolded::plain(other.clone(), "Folded".into(), Actor::Hub, Vec::new(), None))).unwrap();
    let texts: Vec<String> = thread_row(&w, &other).queued.into_iter().map(|m| m.text).collect();
    assert_eq!(texts, ["Folded", "Hello"]);

    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: other.clone() }));
    let skipped = w.hub(Command::HubSteerFolded(SteerFolded::plain(other.clone(), "Late".into(), Actor::Hub, Vec::new(), None))).unwrap();
    assert!(matches!(skipped.output, Output::Skipped { .. }), "{:?}", skipped.output);
}
