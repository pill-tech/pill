//! Stories about turns: each has an id, ends once, is cut short by a crash,
//! and goes quiet.
//!
//! Run with `cargo test -p pill-record --test threads turns::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted {
        thread: thread.clone(),
        person_waiting: false,
        move_up_only_if_queued: false,
    })
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn turn_of(w: &World, thread: &ThreadId) -> TurnId {
    row(w, thread).turn.expect("the thread has a turn")
}

fn ends(thread: &ThreadId, turn: &TurnId, how: HowEnded, reason: Option<&str>) -> Command {
    Command::HubTurnEnd(TurnEnd {
        thread: thread.clone(),
        turn: Some(turn.clone()),
        how,
        reason: reason.map(str::to_owned),
    })
}

fn skipped(output: &Output) -> bool {
    matches!(output, Output::Skipped { .. })
}

fn question(title: &str) -> AskRaise {
    AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: None,
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(PartKind::Text.example()).expect("an example is a part")],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    }
}

fn raised(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("raising gave {other:?}"),
    }
}

/// A thread drafting a software release's notes takes a turn. The turn has
/// an id from the moment it is wanted. Where it runs is written when the
/// hub says it started there. It ends once: a report of its end that
/// comes late, after the next turn has begun, ends nothing. A turn that
/// waits in the queue keeps its id when it is let in.
#[test]
fn a_turn_has_an_id_and_a_late_end_ends_nothing() {
    let mut w = World::new();
    let office = w.place("The office machine", 1);
    let release = w.project("Version 4 release");
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: release.clone(),
            threads: Some(vec![PlaceSwitch {
                place: office.clone(),
                on: true,
            }]),
            jobs: None,
            job_box: None,
        }),
    );
    let notes = w.thread(Some(&release), "The notes");
    let site = w.thread(Some(&release), "The website");

    let started = w.hub(wants(&notes)).unwrap();
    assert_eq!(started.output, Output::Started);
    let first = turn_of(&w, &notes);
    // The event that lets the turn in names it, so the hub knows which.
    let let_in = events_of(&started.events, EventKind::TurnStarted);
    assert_eq!(let_in[0].detail["turn"], first.to_string());
    // Wanted again while it runs, it is the same turn.
    assert!(skipped(&w.hub(wants(&notes)).unwrap().output));
    assert_eq!(turn_of(&w, &notes), first);

    // Where it runs: its row takes what the hub says.
    let runs_on = |turn: &TurnId| {
        Command::HubTurnStarted(TurnStart {
            thread: notes.clone(),
            turn: turn.clone(),
            node: None,
            harness: Some("a harness".into()),
            model: Some("a careful model".into()),
            after: None,
            place: None,
            message: None,
            sandbox_provider: None,
            sandbox_workspace: None,
            in_vm: false,
        })
    };
    w.hub(runs_on(&first)).unwrap();
    assert_eq!(row(&w, &notes).model.as_deref(), Some("a careful model"));
    assert_eq!(row(&w, &notes).harness.as_deref(), Some("a harness"));

    // The other thread waits for the place, with a turn of its own.
    let queued = w.hub(wants(&site)).unwrap();
    let waiting = match queued.output {
        Output::Queued {
            turn: Some(turn), ..
        } => turn,
        other => panic!("wanting a turn gave {other:?}"),
    };
    assert_eq!(turn_of(&w, &site), waiting);
    assert_ne!(waiting, first);

    // An interrupted or failed turn says why.
    assert!(matches!(
        w.refused(Actor::Hub, ends(&notes, &first, HowEnded::Failed, None)),
        Rejected::Invalid { .. }
    ));
    // The first turn ends. Its thread keeps how; the place is free, so the
    // waiting turn is let in, under the id it waited with.
    let ended = w
        .hub(ends(&notes, &first, HowEnded::Completed, None))
        .unwrap();
    let over = row(&w, &notes)
        .last_turn
        .expect("it says how its turn ended");
    assert_eq!((over.turn, over.how), (first.clone(), HowEnded::Completed));
    assert_eq!(row(&w, &notes).turn, None);
    assert_eq!(row(&w, &notes).state, ThreadState::Warm);
    let admitted = events_of(&ended.events, EventKind::TurnStarted);
    assert_eq!(admitted.len(), 1);
    assert_eq!(admitted[0].detail["turn"], waiting.to_string());
    assert_eq!(row(&w, &site).state, ThreadState::Running);

    // The notes thread takes its next turn when the place is free again.
    w.hub(ends(&site, &waiting, HowEnded::Completed, None))
        .unwrap();
    w.hub(wants(&notes)).unwrap();
    let second = turn_of(&w, &notes);
    assert_ne!(second, first);

    // The first turn's end, reported again late, ends nothing; nor does a
    // late word of where it ran.
    assert!(skipped(
        &w.hub(ends(
            &notes,
            &first,
            HowEnded::Interrupted,
            Some("the node was away")
        ))
        .unwrap()
        .output
    ));
    assert!(skipped(&w.hub(runs_on(&first)).unwrap().output));
    assert_eq!(row(&w, &notes).state, ThreadState::Running);
    assert_eq!(turn_of(&w, &notes), second);

    // A turn ended by the hub on its own: the project is stopped.
    w.ok(
        w.member(),
        Command::ProjectStop(ProjectPause {
            project: release.clone(),
            reason: "The release is called off".into(),
            keep: Keep::default(),
        }),
    );
    let over = row(&w, &notes).last_turn.unwrap();
    assert_eq!((over.turn, over.how), (second, HowEnded::Interrupted));
    assert_eq!(over.reason.as_deref(), Some("its project was stopped"));
}

/// A legal matter's thread is checking a clause when the machine it runs
/// on crashes. In that turn it had asked the member something it waits on
/// (blocking), something it does not (non-blocking), and its harness had
/// asked leave to act; it had asked one more thing a turn before. The turn
/// is recorded as interrupted with the reason. The blocking ask and the
/// harness's request are withdrawn, saying why the turn was cut (nobody
/// should answer a question the thread no longer waits on, nor leave for a
/// process that is gone); the non-blocking ask, the older one and the
/// member's stay open; and a turn is wanted again, which starts like any
/// other.
#[test]
fn a_turn_cut_short_withdraws_its_asks_and_is_wanted_again() {
    let mut w = World::new();
    let matter = w.project("The lease dispute");
    let clause = w.thread(Some(&matter), "Clause 9");

    w.hub(wants(&clause)).unwrap();
    let earlier = turn_of(&w, &clause);
    let older = raised(&w.ok(
        World::agent(&clause),
        Command::AskRaise(question("Which version of the lease is signed?")),
    ));
    assert_eq!(w.ask(&older).turn, Some(earlier.clone()));
    w.hub(ends(&clause, &earlier, HowEnded::Completed, None))
        .unwrap();

    w.hub(wants(&clause)).unwrap();
    let cut = turn_of(&w, &clause);
    let mut blocking = question("May I write to the other side?");
    blocking.blocking = true;
    let first = raised(&w.ok(World::agent(&clause), Command::AskRaise(blocking)));
    let second = raised(&w.ok(
        World::agent(&clause),
        Command::AskRaise(question("Is the deadline the 3rd or the 30th?")),
    ));
    // The harness's own request: the hub raises it for the thread, never
    // blocking.
    let mut leave = question("Leave to act");
    leave.thread = Some(clause.clone());
    let harness = raised(&w.hub(Command::AskRaise(leave)).unwrap());
    assert_eq!(w.ask(&harness).from, AskFrom::Harness);
    assert!(!w.ask(&harness).blocking);
    assert_eq!(w.ask(&harness).turn, Some(cut.clone()));
    assert_eq!(w.ask(&second).from, AskFrom::Pill);
    // An ask a member raises for the thread belongs to no turn of its own.
    let mut for_it = question("Anything else?");
    for_it.thread = Some(clause.clone());
    let members = raised(&w.ok(w.member(), Command::AskRaise(for_it)));
    assert_eq!(w.ask(&members).turn, None);

    let crash = |turn: &TurnId| {
        Command::HubTurnCut(TurnCut {
            thread: clause.clone(),
            turn: turn.clone(),
            reason: "the machine it ran on\n  restarted".into(),
        })
    };
    let again = w.hub(crash(&cut)).unwrap();
    // It is wanted again at once, and starts: its blocking ask is gone.
    assert_eq!(again.output, Output::Started);
    for ask in [&first, &harness] {
        let row = w.ask(ask);
        assert_eq!(row.state, AskState::Withdrawn, "{ask}");
        let note = row.withdrawn.expect("withdrawn says why").note;
        assert!(note.starts_with("the turn it was asked in was cut short"), "{note}");
        assert!(note.contains("(the machine it ran on restarted)"), "the reason, on one line: {note}");
    }
    // What the thread does not wait on stays for the member to answer.
    assert_eq!(w.ask(&second).state, AskState::Open);
    assert_eq!(w.ask(&older).state, AskState::Open);
    assert_eq!(w.ask(&members).state, AskState::Open);
    let over = row(&w, &clause).last_turn.unwrap();
    assert_eq!((over.turn, over.how), (cut.clone(), HowEnded::Interrupted));
    assert_eq!(
        over.reason.as_deref(),
        Some("the machine it ran on\n  restarted")
    );
    let next = turn_of(&w, &clause);
    assert_ne!(next, cut);
    // Reported again, the cut changes nothing.
    assert!(skipped(&w.hub(crash(&cut)).unwrap().output));
    assert_eq!(turn_of(&w, &clause), next);
    assert_eq!(w.ask(&second).state, AskState::Open);
    // Only the hub reports a crash.
    assert!(matches!(
        w.refused(World::agent(&clause), crash(&next)),
        Rejected::HubOnly { .. }
    ));
}

/// The reason a withdrawn ask is told is kept to one short line, however
/// long the cut's reason.
#[test]
fn a_cut_says_its_reason_short_on_the_asks_it_withdraws() {
    let mut w = World::new();
    let desk = w.thread(None, "The desk");
    w.hub(wants(&desk)).unwrap();
    let cut = turn_of(&w, &desk);
    let mut blocking = question("May I send it?");
    blocking.blocking = true;
    let ask = raised(&w.ok(World::agent(&desk), Command::AskRaise(blocking)));
    let reason = format!("provider said:\n{}", "word ".repeat(200));
    w.hub(Command::HubTurnCut(TurnCut { thread: desk.clone(), turn: cut, reason })).unwrap();
    let note = w.ask(&ask).withdrawn.expect("withdrawn").note;
    let why = note.strip_prefix("the turn it was asked in was cut short (").and_then(|rest| rest.strip_suffix(')')).expect("the reason in brackets");
    assert_eq!(why.chars().count(), 300, "{why}");
    assert!(why.starts_with("provider said: word word"), "{why}");
    assert!(!why.contains('\n'));
}

/// A desk thread outside any project proposes a routine, a non-blocking
/// ask the record raises for it, and its machine crashes in that turn. The
/// proposal stays open across the cut; the member's yes afterwards still
/// makes the routine.
#[test]
fn a_routine_proposed_in_a_cut_turn_stays_open_and_still_applies() {
    let mut w = World::new();
    let desk = w.thread(None, "The desk");
    w.hub(wants(&desk)).unwrap();
    let cut = turn_of(&w, &desk);
    let create = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: "Check the inbox".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Every { interval: 15 * MINUTE },
        does: RoutineDoes::Check { name: "inbox".into() },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let proposal = raised(&w.ok(World::agent(&desk), Command::RoutinePropose(create)));
    let asked = w.ask(&proposal);
    assert_eq!((asked.from, asked.blocking, asked.turn.as_ref()), (AskFrom::Pill, false, Some(&cut)));

    let again = w
        .hub(Command::HubTurnCut(TurnCut {
            thread: desk.clone(),
            turn: cut.clone(),
            reason: "Request contains an invalid argument.".into(),
        }))
        .unwrap();
    assert_eq!(again.output, Output::Started);
    assert_eq!(w.ask(&proposal).state, AskState::Open, "the proposal outlives the cut");
    assert_ne!(turn_of(&w, &desk), cut);

    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: proposal.clone(),
            part: "p1".into(),
            value: AnswerValue::Yes,
            through: "the app".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    assert_eq!(w.ask(&proposal).state, AskState::Answered);
    let routine = w.store.all::<Routine>().unwrap().into_iter().find(|r| r.name == "Check the inbox").expect("the routine is made");
    assert_eq!(routine.proposed_in.as_ref(), Some(&desk));
}

/// A product launch's thread is writing the press kit. Its row moves with
/// the turn: the last line, the last piece, the context in use. Then it
/// goes quiet. It is nudged once; a piece arrives and it is moving again.
/// It goes quiet a second time, is nudged, and stays quiet: the hub says it
/// is stuck. Its claims are released, each item it held says, in words,
/// that the thread went quiet, and the stuck turn ends as failed so its
/// room is free.
#[test]
fn a_quiet_turn_is_nudged_then_stuck() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let writer = w.thread(Some(&launch), "The press kit");
    let mut text = item_under(&kit, "Write the release text");
    text.holder = Some(Holder::Agent { role: None });
    let mut photos = item_under(&kit, "Pick the photos");
    photos.holder = Some(Holder::Agent { role: None });
    let (text, _) = w.file(w.member(), text);
    let (photos, _) = w.file(w.member(), photos);
    w.claim(&writer, &text, HOUR).unwrap();
    w.claim(&writer, &photos, HOUR).unwrap();
    w.hub(wants(&writer)).unwrap();
    let turn = turn_of(&w, &writer);
    let on = |turn: &TurnId| OnTurn {
        thread: writer.clone(),
        turn: turn.clone(),
        reason: Some("the decision model judged it stuck".into()),
    };
    let piece = |seq: u64, line: &str| {
        Command::HubProgress(TurnProgress {
            thread: writer.clone(),
            turn: turn.clone(),
            last_seq: seq,
            last_line: Some(line.into()),
            last_at: Some(START + seq as Millis),
            context: Some(ContextUse {
                used: 1_000 * seq,
                limit: 200_000,
                compacts_at: None,
            }),
        })
    };

    w.hub(piece(12, "Reading the product sheet")).unwrap();
    let now = row(&w, &writer);
    assert_eq!(
        (now.last_seq, now.last_line.as_str()),
        (12, "Reading the product sheet")
    );
    assert_eq!(now.context.map(|c| c.used), Some(12_000));
    // A piece older than the one the row has is not written.
    assert!(skipped(&w.hub(piece(9, "An older line")).unwrap().output));
    assert_eq!(row(&w, &writer).last_line, "Reading the product sheet");

    // Stuck comes only after a nudge.
    assert!(matches!(
        w.refused(Actor::Hub, Command::HubStuck(on(&turn))),
        Rejected::Conflict { .. }
    ));
    w.hub(Command::HubNudged(on(&turn))).unwrap();
    assert_eq!(row(&w, &writer).quiet.unwrap().nudged_at, w.now);
    // Nudged once a turn.
    assert!(skipped(
        &w.hub(Command::HubNudged(on(&turn))).unwrap().output
    ));
    // A piece comes: it is not quiet any more.
    w.pass(MINUTE);
    w.hub(piece(30, "Writing the headline")).unwrap();
    assert_eq!(row(&w, &writer).quiet, None);

    // Quiet again, nudged, and still quiet.
    w.pass(10 * MINUTE);
    w.hub(Command::HubNudged(on(&turn))).unwrap();
    w.pass(10 * MINUTE);
    let stuck = w.hub(Command::HubStuck(on(&turn))).unwrap();
    assert_eq!(events_of(&stuck.events, EventKind::ItemReleased).len(), 2);
    // The stuck turn ends, as failed, with the verdict: the thread is warm
    // again and its room is free.
    assert_eq!(events_of(&stuck.events, EventKind::TurnStuck).len(), 1);
    let ended = events_of(&stuck.events, EventKind::TurnEnded);
    assert_eq!(ended.len(), 1, "{:?}", stuck.events);
    assert_eq!(ended[0].detail["how"], "failed");
    let over = row(&w, &writer);
    assert_eq!(over.state, ThreadState::Warm);
    assert_eq!((over.turn, over.quiet), (None, None));
    let last = over.last_turn.unwrap();
    assert_eq!((last.turn, last.how), (turn.clone(), HowEnded::Failed));
    assert_eq!(last.reason.as_deref(), Some("the decision model judged it stuck"));
    for item in [&text, &photos] {
        let row = w.item(item);
        assert_eq!(row.claim, None);
        assert_eq!(row.stuck.unwrap().by, Actor::Hub);
        let status = w.store.item_status(item, w.now).unwrap().unwrap();
        assert_eq!(status.status, Status::Stuck);
        assert_eq!(status.stuck_for, Some(StuckFor::Quiet));
    }
    assert_eq!(w.store.outcome_counts(&kit, w.now).unwrap().stuck, 2);
    // Another thread takes one of them: it moved, and the cause goes.
    let other = w.thread(Some(&launch), "The press kit, again");
    w.claim(&other, &text, HOUR).unwrap();
    assert_eq!(w.item(&text).stuck, None);
    assert_eq!(w.status(&text), Some(Status::Moving));

    // Reports about a turn that has ended change nothing: its end from the
    // node comes too late.
    assert!(skipped(&w.hub(ends(&writer, &turn, HowEnded::Completed, None)).unwrap().output));
    assert_eq!(row(&w, &writer).last_turn.unwrap().how, HowEnded::Failed);
    assert!(skipped(&w.hub(piece(40, "Too late")).unwrap().output));
    assert!(skipped(
        &w.hub(Command::HubNudged(on(&turn))).unwrap().output
    ));
    assert_eq!(row(&w, &writer).last_line, "Writing the headline");
}

/// A turn waiting on its cloud sandbox: the hub says it is being started or
/// woken, its row says so for the turn running now alone, and says nothing
/// once the hub says it is ready or the turn ends.
#[test]
fn a_turns_sandbox_status_is_its_running_turns_alone_and_gone_once_it_ends() {
    let mut w = World::new();
    let site = w.project("Site");
    let builder = w.thread(Some(&site), "Build the site");
    w.hub(wants(&builder)).unwrap();
    let turn = turn_of(&w, &builder);
    let said = |turn: &TurnId, status: Option<SandboxReadying>| Command::HubSandboxStatus(SandboxStatusSet { thread: builder.clone(), turn: turn.clone(), status });
    assert_eq!(row(&w, &builder).sandbox_status, None);
    w.hub(said(&turn, Some(SandboxReadying::Starting))).unwrap();
    assert_eq!(row(&w, &builder).sandbox_status, Some(SandboxReadying::Starting));
    assert!(skipped(&w.hub(said(&turn, Some(SandboxReadying::Starting))).unwrap().output), "said once");
    w.hub(said(&turn, None)).unwrap();
    assert_eq!(row(&w, &builder).sandbox_status, None, "ready: said no more");
    // Another turn's word is not this one's.
    let other = TurnId::parse("trn_01JD0000000000000000000009").unwrap();
    assert!(skipped(&w.hub(said(&other, Some(SandboxReadying::Waking))).unwrap().output));
    // Started, then its pill-node updated on the way, then ready.
    w.hub(said(&turn, Some(SandboxReadying::Starting))).unwrap();
    w.hub(said(&turn, Some(SandboxReadying::Updating))).unwrap();
    assert_eq!(row(&w, &builder).sandbox_status, Some(SandboxReadying::Updating));
    assert_eq!(serde_json::to_value(row(&w, &builder)).unwrap()["sandbox_status"], "updating", "as a client reads it");
    assert!(skipped(&w.hub(said(&turn, Some(SandboxReadying::Updating))).unwrap().output), "said once");
    w.hub(said(&turn, None)).unwrap();
    assert_eq!(row(&w, &builder).sandbox_status, None);
    // Waking, then updating, then ready.
    w.hub(said(&turn, Some(SandboxReadying::Waking))).unwrap();
    w.hub(said(&turn, Some(SandboxReadying::Updating))).unwrap();
    assert_eq!(row(&w, &builder).sandbox_status, Some(SandboxReadying::Updating));
    w.hub(said(&turn, None)).unwrap();
    assert_eq!(row(&w, &builder).sandbox_status, None);
    // Waking, then updating as the turn ends: gone with it.
    w.hub(said(&turn, Some(SandboxReadying::Waking))).unwrap();
    assert_eq!(row(&w, &builder).sandbox_status, Some(SandboxReadying::Waking));
    w.hub(said(&turn, Some(SandboxReadying::Updating))).unwrap();
    w.hub(ends(&builder, &turn, HowEnded::Completed, None)).unwrap();
    assert_eq!(row(&w, &builder).sandbox_status, None, "gone once the thread leaves running");
    assert!(skipped(&w.hub(said(&turn, Some(SandboxReadying::Starting))).unwrap().output), "an ended turn's word is skipped");
    assert!(skipped(&w.hub(said(&turn, Some(SandboxReadying::Updating))).unwrap().output), "an update's too");
}

/// A turn held by the hub for its harness's account lease: the hub says why
/// and when it asks again, each time it asks, for the turn running now
/// alone; its row says so until the hub says it is over, the turn is
/// handed on (`hub.turn_started`), or it ends however it ends.
#[test]
fn a_turns_lease_wait_is_its_running_turns_alone_and_gone_once_handed_on_or_ended() {
    let mut w = World::new();
    let site = w.project("Site");
    let builder = w.thread(Some(&site), "Build the site");
    w.hub(wants(&builder)).unwrap();
    let turn = turn_of(&w, &builder);
    let wait = |attempt: u32, retry_at: Millis| LeaseWait {
        harness: "codex".into(),
        kind: LeaseWaitKind::Quota,
        reason: "every account is at its quota (429)".into(),
        since: 1_000,
        retry_at: Some(retry_at),
        reset_at: Some(retry_at + 600_000),
        attempt,
    };
    let said = |turn: &TurnId, wait: Option<LeaseWait>| Command::HubLeaseWait(LeaseWaitSet { thread: builder.clone(), turn: turn.clone(), wait });
    assert_eq!(row(&w, &builder).lease_wait, None);
    w.hub(said(&turn, Some(wait(1, 31_000)))).unwrap();
    assert_eq!(row(&w, &builder).lease_wait, Some(wait(1, 31_000)));
    assert!(skipped(&w.hub(said(&turn, Some(wait(1, 31_000)))).unwrap().output), "said once");
    // Asked again: the attempt and when it asks next move on.
    w.hub(said(&turn, Some(wait(2, 61_000)))).unwrap();
    let held = row(&w, &builder).lease_wait.expect("still held");
    assert_eq!((held.attempt, held.retry_at, held.kind), (2, Some(61_000), LeaseWaitKind::Quota));
    // Its wire form names the kind as the screen reads it.
    let wire = serde_json::to_value(&held).unwrap();
    assert_eq!(wire["kind"], "quota");
    assert_eq!(wire["harness"], "codex");
    // Another turn's word is not this one's.
    let other = TurnId::parse("trn_01JD0000000000000000000009").unwrap();
    assert!(skipped(&w.hub(said(&other, None)).unwrap().output));
    assert!(row(&w, &builder).lease_wait.is_some(), "another turn's clearing clears nothing");
    // Leased: the hub says it is over.
    w.hub(said(&turn, None)).unwrap();
    assert_eq!(row(&w, &builder).lease_wait, None, "leased: said no more");
    // Held again, then handed on: gone as the turn starts where it runs.
    w.hub(said(&turn, Some(wait(1, 31_000)))).unwrap();
    w.hub(Command::HubTurnStarted(TurnStart {
        thread: builder.clone(),
        turn: turn.clone(),
        node: None,
        harness: Some("codex".into()),
        model: None,
        after: None,
        place: None,
        message: None,
        sandbox_provider: None,
        sandbox_workspace: None,
        in_vm: false,
    }))
    .unwrap();
    assert_eq!(row(&w, &builder).lease_wait, None, "gone once the turn is handed on");
    // Held, then stopped: gone once the thread leaves running.
    w.hub(said(&turn, Some(wait(3, 91_000)))).unwrap();
    assert!(row(&w, &builder).lease_wait.is_some());
    w.hub(ends(&builder, &turn, HowEnded::Interrupted, Some("stopped while it waited for its lease"))).unwrap();
    assert_eq!(row(&w, &builder).lease_wait, None, "gone once the thread leaves running");
    assert!(skipped(&w.hub(said(&turn, Some(wait(4, 121_000)))).unwrap().output), "an ended turn's word is skipped");
    // Another thread's turn that fails while held: gone with it too.
    let writer = w.thread(Some(&site), "Write the copy");
    w.hub(wants(&writer)).unwrap();
    let next = turn_of(&w, &writer);
    assert_eq!(row(&w, &writer).lease_wait, None, "a turn starts with none");
    w.hub(Command::HubLeaseWait(LeaseWaitSet { thread: writer.clone(), turn: next.clone(), wait: Some(wait(1, 31_000)) })).unwrap();
    assert!(row(&w, &writer).lease_wait.is_some());
    assert_eq!(row(&w, &builder).lease_wait, None, "one thread's wait is its own");
    w.hub(ends(&writer, &next, HowEnded::Failed, Some("the account could not be leased"))).unwrap();
    assert_eq!(row(&w, &writer).lease_wait, None, "gone once the turn fails");
}

/// A steer with no turn to take it is refused, naming the tool that does
/// send, and is never sent for the caller: nothing waits and no turn is
/// wanted.
#[test]
fn a_steer_to_an_idle_thread_names_thread_send_and_sends_nothing() {
    let mut w = World::new();
    let p = w.project("Launch");
    let thread = w.thread(Some(&p), "Worker");
    let before = row(&w, &thread);
    let steer = Command::ThreadSteer(ThreadText { thread: thread.clone(), text: "Look here".into(), mentions: Vec::new(), execution_target: None, draft: None });
    for by in [w.member(), World::agent(&thread)] {
        match w.refused(by, steer.clone()) {
            Rejected::Conflict { reason } => assert_eq!(reason, "no turn is running in this thread; send the message instead (`thread_send`)"),
            other => panic!("{other:?}"),
        }
    }
    let after = row(&w, &thread);
    assert!(after.queued.is_empty() && after.turn.is_none(), "{after:?}");
    assert_eq!((after.state, after.rev), (before.state, before.rev), "nothing changed");
}
