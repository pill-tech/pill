//! Routines and connections: a routine is made by asking, and what keeps a
//! run safe (invariant 9) holds whoever sends the commands.
//!
//! Run with `cargo test -p pill-record --test routines routines::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const MINUTE: Millis = 60_000;

fn team_chat(what: &str) -> Command {
    Command::ConnectionMake(ConnectionMake {
        id: None,
        name: "The team chat".into(),
        reader: "blob:reader-1".into(),
        runs_on: RunsOn::Kind { kind: "any".into() },
        declares: Declares {
            reads: vec![Readable {
                what: what.into(),
                options: Vec::new(),
            }],
            ..Declares::default()
        },
        // A thread's reader is code of its choosing, asked of the member
        // first (`integrations.rs`): the member makes these.
        credential: None,
        kind: None,
        backend: ConnectionBackend::Reader,
        summary: None,
        use_when: None,
        reach: None,
        reader_text: None,
    })
}

fn sweep(
    scope: Scope,
    name: &str,
    connection: &ConnectionId,
    what: &str,
    every: Millis,
) -> RoutineCreate {
    RoutineCreate {
        id: None,
        scope,
        name: name.into(),
        note: "The member asks for this every morning.".into(),
        reads: Some(Reads {
            connection: connection.clone(),
            what: what.into(),
        }),
        when: RoutineWhen::Every { interval: every },
        does: RoutineDoes::File { outcome: None },
        settings: RoutineSettings::default(),
        gate: None,
    }
}

fn in_project(project: &ProjectId) -> Scope {
    Scope::Project {
        project: project.clone(),
    }
}

fn raised(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("raising gave {other:?}"),
    }
}

fn answer(ask: &AskId, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: "p1".into(),
        value,
        through: "the app".into(),
        note: String::new(),
        expect_rev: None,
    })
}

fn routines(w: &World) -> Vec<Routine> {
    w.store.all::<Routine>().unwrap()
}

fn routine(w: &World, id: &RoutineId) -> Routine {
    w.store.find::<Routine>(id.as_str()).unwrap().unwrap()
}

fn start(routine: &RoutineId) -> Command {
    Command::HubRunStarted(RunStart {
        id: None,
        routine: routine.clone(),
        asked: false,
        cause: None,
    })
}

fn end(run: &RunId, position: Option<&str>) -> Command {
    Command::HubRunEnded(RunEnd {
        run: run.clone(),
        result: RunResult::Ok,
        counts: RunCounts::default(),
        summary: "Read the morning's messages.".into(),
        error: None,
        items: Vec::new(),
        position: position.map(str::to_owned),
    })
}

fn checked(connection: &ConnectionId, version: u32, state: ConnectionState) -> Command {
    Command::HubConnectionChecked(ConnectionChecked {
        connection: connection.clone(),
        version,
        state,
        reason: None,
    })
}

fn as_routine(routine: &RoutineId) -> Actor {
    Actor::Routine {
        routine: routine.clone(),
    }
}

/// The member asks Hive each morning to sweep the team chat for the launch.
/// Hive proposes a routine that does it; the member's yes makes it, on. A
/// workhorse thread proposes nothing, the member proposes nothing (he makes
/// one directly), and a routine is not raised as a plain ask. Hive's second
/// proposal, a weekly report, is declined and not offered there again. A
/// workspace's routine is proposed from a thread outside any project.
#[test]
fn a_routine_is_made_by_asking_and_the_members_yes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Draft the release");
    let chat: ConnectionId = made(&w.ok(w.member(), team_chat("#launch")));
    let connection = w.store.find::<Connection>(chat.as_str()).unwrap().unwrap();
    assert_eq!(connection.state, ConnectionState::Test);
    // A reader is code: the member makes it, so it is no thread's.
    assert_eq!(connection.made_by, None);
    let propose = |scope: Scope, name: &str, what: &str, every: Millis| {
        Command::RoutinePropose(sweep(scope, name, &chat, what, every))
    };

    // Who proposes, and what.
    assert!(matches!(
        w.refused(
            World::agent(&worker),
            propose(in_project(&launch), "Sweep", "#launch", 15 * MINUTE)
        ),
        Rejected::NotAllowed { .. }
    ));
    assert!(matches!(
        w.refused(
            w.member(),
            propose(in_project(&launch), "Sweep", "#launch", 15 * MINUTE)
        ),
        Rejected::NotAllowed { .. }
    ));
    assert!(matches!(
        w.refused(
            World::agent(&hive),
            propose(in_project(&launch), "Sweep", "#general", 15 * MINUTE)
        ),
        Rejected::Invalid { .. }
    ));
    let refused = w.refused(
        World::agent(&hive),
        propose(in_project(&launch), "Sweep", "#launch", 30_000),
    );
    assert!(refused.to_string().contains("once a minute"), "{refused}");
    // A thread's is asked of the member first.
    assert!(matches!(
        w.ok(
            World::agent(&hive),
            Command::RoutineCreate(sweep(
                in_project(&launch),
                "Sweep",
                &chat,
                "#launch",
                15 * MINUTE
            ))
        )
        .output,
        Output::Raised { .. }
    ));

    let ask = raised(&w.ok(
        World::agent(&hive),
        propose(
            in_project(&launch),
            "Sweep the launch chat",
            "#launch",
            15 * MINUTE,
        ),
    ));
    assert!(
        routines(&w).is_empty(),
        "nothing is made until the member says yes"
    );
    assert!(matches!(
        w.refused(
            World::agent(&hive),
            propose(
                in_project(&launch),
                "sweep the  launch chat",
                "#launch",
                15 * MINUTE
            )
        ),
        Rejected::Conflict { .. }
    ));
    // Not as a plain ask.
    let plain = w.ask(&ask);
    let refused = w.refused(
        World::agent(&hive),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(hive.clone()),
            to: None,
            title: "A routine".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![NewPart {
                id: None,
                spec: plain.parts[0].spec.clone(),
                required: true,
                recommended: None,
                on: None,
                blocks: Vec::new(),
                when: None,
            }],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    );
    assert!(refused.to_string().contains("routine.propose"), "{refused}");

    let yes = w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert_eq!(events_of(&yes.events, EventKind::RoutineCreated).len(), 1);
    let made = routines(&w);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].state, RoutineState::On);
    assert_eq!(made[0].name, "Sweep the launch chat");
    assert_eq!(made[0].scope, in_project(&launch));
    assert!(w.ask(&ask).parts[0].answer.as_ref().unwrap().used.is_some());

    // Declined: not offered in this thread again.
    let weekly = raised(&w.ok(
        World::agent(&hive),
        propose(
            in_project(&launch),
            "Weekly report",
            "#launch",
            7 * 24 * 60 * MINUTE,
        ),
    ));
    w.ok(w.member(), answer(&weekly, AnswerValue::No));
    assert_eq!(routines(&w).len(), 1);
    let refused = w.refused(
        World::agent(&hive),
        propose(
            in_project(&launch),
            "Weekly report",
            "#launch",
            7 * 24 * 60 * MINUTE,
        ),
    );
    assert!(refused.to_string().contains("declined"), "{refused}");

    // The workspace's: from a thread outside any project, not from Hive.
    let outside = w.thread(None, "Morning things");
    assert!(matches!(
        w.refused(
            World::agent(&hive),
            propose(Scope::Workspace, "Sweep all", "#launch", 15 * MINUTE)
        ),
        Rejected::NotAllowed { .. }
    ));
    w.ok(
        World::agent(&outside),
        propose(Scope::Workspace, "Sweep all", "#launch", 15 * MINUTE),
    );
}

/// The sweep reads the team chat through a new connection. It is tried in
/// test first: it reads, and what it would file is not filed. Once the hub
/// finds the reader sound, the routine runs: it files the items it finds,
/// posts in a thread and sets a wake, and nothing else; once at a time,
/// once a minute at most, not set off by what a run did, cut after ten
/// minutes, and only inside its project.
#[test]
fn a_routine_files_posts_and_wakes_and_nothing_else() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let press = w.outcome(&launch, "Press kit ready");
    let hive = w.hive(&launch);
    let elsewhere = w.project("The office move");
    let far = w.thread(Some(&elsewhere), "Boxes");
    let chat: ConnectionId = made(&w.ok(w.member(), team_chat("#launch")));
    let mut create = sweep(
        in_project(&launch),
        "Sweep the launch chat",
        &chat,
        "#launch",
        15 * MINUTE,
    );
    create.does = RoutineDoes::File {
        outcome: Some(press.clone()),
    };
    let sweep: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    let me = as_routine(&sweep);
    let file = |title: &str| Command::ItemFile(item_under(&press, title));

    // Outside a run it does nothing.
    assert!(matches!(
        w.refused(me.clone(), file("Reply to the printer")),
        Rejected::Conflict { .. }
    ));
    // Its connection is still in test: only a test run reads through it.
    let refused = w.refused(Actor::Hub, start(&sweep));
    assert!(refused.to_string().contains("not ready"), "{refused}");
    w.ok(
        w.member(),
        Command::RoutineTest(OnRoutine {
            routine: sweep.clone(),
        }),
    );
    let run: RunId = made(&w.hub(start(&sweep)).unwrap());
    let items_before = w.store.all::<Item>().unwrap().len();
    assert!(matches!(
        w.ok(me.clone(), file("Reply to the printer")).output,
        Output::Skipped { .. }
    ));
    assert_eq!(w.store.all::<Item>().unwrap().len(), items_before);
    w.hub(end(&run, Some("message 40"))).unwrap();
    let ran = w.store.find::<Run>(run.as_str()).unwrap().unwrap();
    assert_eq!(ran.result, Some(RunResult::Test));
    assert_eq!(
        routine(&w, &sweep).position,
        None,
        "a test keeps no position"
    );

    // The hub finds the reader sound; only the latest version counts, and a
    // test does not end `failing`.
    assert!(matches!(
        w.refused(Actor::Hub, checked(&chat, 2, ConnectionState::Ok)),
        Rejected::Conflict { .. }
    ));
    assert!(matches!(
        w.refused(
            Actor::Hub,
            checked(&chat, 1, ConnectionState::Failing { since: w.now })
        ),
        Rejected::Conflict { .. }
    ));
    w.hub(checked(&chat, 1, ConnectionState::Ok)).unwrap();
    w.ok(
        w.member(),
        Command::RoutineTurnOn(OnRoutine {
            routine: sweep.clone(),
        }),
    );

    // Once a minute at most.
    assert!(w
        .refused(Actor::Hub, start(&sweep))
        .to_string()
        .contains("once a minute"));
    w.pass(MINUTE);
    let run: RunId = made(&w.hub(start(&sweep)).unwrap());
    // One at a time.
    w.pass(MINUTE);
    assert!(matches!(
        w.refused(Actor::Hub, start(&sweep)),
        Rejected::Conflict { .. }
    ));

    // What it may do.
    let filed = w.ok(me.clone(), file("Reply to the printer"));
    let item = match &filed.output {
        Output::Filed { item, .. } => item.clone(),
        other => panic!("filing gave {other:?}"),
    };
    assert_eq!(
        w.item(&item).sources[0].from,
        SourceOf::Run { run: run.clone() }
    );
    w.ok(
        me.clone(),
        Command::ThreadSend(ThreadText {
            thread: hive.clone(),
            text: "One new message about the press kit.".into(),
            mentions: Vec::new(),
            execution_target: None,
            draft: None,
        }),
    );
    w.ok(
        me.clone(),
        Command::WakeSet(WakeSet {
            id: None,
            target: WakeTarget::Item { item: item.clone() },
            due_at: Some(w.now + 60 * MINUTE),
            event: None,
        }),
    );
    // And nothing else.
    for command in [
        Command::RoutineRunNow(OnRoutine {
            routine: sweep.clone(),
        }),
        Command::ConnectionTest(OnConnection {
            connection: chat.clone(),
        }),
        Command::ThreadCreate(new_thread(Some(&launch), "Anything")),
        Command::ThreadPin(ThreadPin {
            thread: hive.clone(),
            on: true,
        }),
    ] {
        let name = command.name();
        let refused = w.refused(me.clone(), command);
        assert!(
            matches!(refused, Rejected::NotAllowed { .. }),
            "{name}: {refused}"
        );
    }
    // Only inside its project.
    assert!(matches!(
        w.refused(
            me.clone(),
            Command::ThreadSend(ThreadText {
                thread: far.clone(),
                text: "Hello".into(),
                mentions: Vec::new(),
                execution_target: None,
                draft: None,
            })
        ),
        Rejected::NotAllowed { .. }
    ));
    // What a run did never sets off a routine.
    let by_run = filed.events[0].seq;
    w.hub(end(&run, Some("message 52"))).unwrap();
    let now = routine(&w, &sweep);
    assert_eq!((now.position.as_deref(), now.runs), (Some("message 52"), 1));
    w.pass(MINUTE);
    let refused = w.refused(
        Actor::Hub,
        Command::HubRunStarted(RunStart {
            id: None,
            routine: sweep.clone(),
            asked: false,
            cause: Some(by_run),
        }),
    );
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused}");

    // Cut after ten minutes.
    let run: RunId = made(&w.hub(start(&sweep)).unwrap());
    w.pass(10 * MINUTE + 1);
    assert!(w
        .refused(me.clone(), file("A late one"))
        .to_string()
        .contains("ten minutes"));
    w.hub(end(&run, Some("message 60"))).unwrap();
    let cut = w.store.find::<Run>(run.as_str()).unwrap().unwrap();
    assert_eq!(cut.result, Some(RunResult::Failed));
    assert_eq!(cut.error.as_deref(), Some("cut after ten minutes"));
    let now = routine(&w, &sweep);
    assert_eq!(
        (now.position.as_deref(), now.failures),
        (Some("message 52"), 1)
    );

    // A paused project starts it only when it is kept.
    w.pass(MINUTE);
    w.ok(
        w.member(),
        Command::ProjectPause(ProjectPause {
            project: launch.clone(),
            reason: "Waiting for the budget.".into(),
            keep: Keep::default(),
        }),
    );
    assert!(w
        .refused(Actor::Hub, start(&sweep))
        .to_string()
        .contains("paused"));
    let missed = w
        .hub(Command::HubRunMissed(RunMissed {
            routine: sweep.clone(),
            why: "the project is paused".into(),
        }))
        .unwrap();
    let missed: RunId = made(&missed);
    assert_eq!(
        w.store
            .find::<Run>(missed.as_str())
            .unwrap()
            .unwrap()
            .result,
        Some(RunResult::Missed)
    );

    // A connection in use is not removed; a routine goes with its runs kept.
    let refused = w.refused(
        w.member(),
        Command::ConnectionRemove(ConnectionRemove {
            connection: chat.clone(),
            then: None,
        }),
    );
    assert!(
        refused.to_string().contains("Sweep the launch chat"),
        "{refused}"
    );
    w.ok(
        w.member(),
        Command::RoutineRemove(OnRoutine {
            routine: sweep.clone(),
        }),
    );
    w.ok(
        w.member(),
        Command::ConnectionRemove(ConnectionRemove {
            connection: chat.clone(),
            then: None,
        }),
    );
    assert_eq!(w.store.all::<Run>().unwrap().len(), 4);
}

/// A reader that breaks because its tool changed is `broken` and stays so
/// until a thread gives it a new version, which is tested again; a failed
/// sign-in is `sign_in`, which a member's sign-in clears.
#[test]
fn a_broken_reader_is_repaired_by_a_new_version() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let chat: ConnectionId = made(&w.ok(w.member(), team_chat("#launch")));
    w.hub(checked(&chat, 1, ConnectionState::Ok)).unwrap();
    w.hub(checked(&chat, 1, ConnectionState::Broken)).unwrap();
    assert!(matches!(
        w.refused(Actor::Hub, checked(&chat, 1, ConnectionState::Ok)),
        Rejected::Conflict { .. }
    ));
    // A new reader is code: a thread's is asked of the member, whose own
    // is his at once.
    let repair = Command::ConnectionUpdate(ConnectionUpdate {
        connection: chat.clone(),
        reader: "blob:reader-2".into(),
        declares: None,
        runs_on: None,
        kind: None,
        backend: None,
        summary: None,
        use_when: None,
        reader_text: None,
    });
    assert!(matches!(w.ok(World::agent(&hive), repair.clone()).output, Output::Raised { .. }));
    assert_eq!(w.store.find::<Connection>(chat.as_str()).unwrap().unwrap().reader.versions.len(), 1);
    w.ok(w.member(), repair);
    let row = w.store.find::<Connection>(chat.as_str()).unwrap().unwrap();
    assert_eq!(row.state, ConnectionState::Test);
    assert_eq!(row.reader.versions.len(), 2);
    assert!(matches!(
        w.refused(Actor::Hub, checked(&chat, 1, ConnectionState::Ok)),
        Rejected::Conflict { .. }
    ));
    w.hub(checked(&chat, 2, ConnectionState::Ok)).unwrap();
    w.hub(checked(&chat, 2, ConnectionState::SignIn)).unwrap();
    // A thread's is asked of the member first.
    assert!(matches!(
        w.ok(
            World::agent(&hive),
            Command::ConnectionSignIn(OnConnection {
                connection: chat.clone()
            })
        )
        .output,
        Output::Raised { .. }
    ));
    w.ok(
        w.member(),
        Command::ConnectionSignIn(OnConnection {
            connection: chat.clone(),
        }),
    );
    w.hub(checked(&chat, 2, ConnectionState::Ok)).unwrap();
    // Two connections are not called the same.
    assert!(matches!(
        w.refused(w.member(), team_chat("#launch")),
        Rejected::Conflict { .. }
    ));
}

// ------------------------------- Routines S3: S1 Review 2 carryover tests

fn on_closed(scope: Scope, name: &str, gate: Option<RoutineGate>) -> RoutineCreate {
    RoutineCreate {
        id: None,
        scope,
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::On { event: "item.closed".into(), filter: None, debounce_ms: Some(2_000), coalesce: true },
        does: RoutineDoes::turn("Sum up what closed."),
        settings: RoutineSettings::default(),
        gate,
    }
}

fn set_off(routine: &RoutineId, event: &str, seq: u64, payload: &str) -> Command {
    Command::HubRoutineTriggerEvent(RoutineTriggerEvent {
        routine: routine.clone(),
        event: event.into(),
        payload: Some(payload.into()),
        cause: Some(seq),
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    })
}

fn the_routine(w: &World, id: &RoutineId) -> Routine {
    w.store.find::<Routine>(id.as_str()).unwrap().unwrap()
}

fn its_runs(w: &World, id: &RoutineId) -> Vec<Run> {
    let mut all: Vec<Run> = w.store.all::<Run>().unwrap().into_iter().filter(|r| &r.routine == id).collect();
    all.sort_by_key(|r| (r.started, r.id.to_string()));
    all
}

/// A member's item closed, by its event's place in the history.
fn an_item_closed(w: &mut World, project: &ProjectId, title: &str) -> u64 {
    let outcome = w.outcome(project, &format!("{title} outcome"));
    let (item, _) = w.file(w.member(), item_under(&outcome, title));
    w.close(&item, "Done.").events.iter().find(|e| e.kind == EventKind::ItemClosed).expect("item.closed").seq
}

#[test]
fn what_an_assistants_or_a_contacts_held_conversation_does_never_sets_off_an_on_routine() {
    let mut w = World::new();
    let id: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            when: RoutineWhen::On { event: "thread.message_queued".into(), filter: None, debounce_ms: Some(1_000), coalesce: true },
            ..on_closed(Scope::Workspace, "Every message", None)
        }),
    ));
    // A conversation held apart: the owner's assistant, on his line.
    let line = |kind: &str, address: &str| ChannelAddress { kind: kind.into(), address: address.into() };
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(line("phone", "+15550100")), ..ChannelAdd::default() }),
    );
    let held = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant");
    let said = w.ok(w.member(), Command::ThreadSend(ThreadText { thread: held.clone(), text: "Private words".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let seq = said.events.iter().find(|e| e.kind == EventKind::ThreadMessageQueued).expect("the message").seq;
    let refused = w.hub(set_off(&id, "thread.message_queued", seq, "Private words"));
    assert!(matches!(refused, Err(Rejected::Invalid { .. })), "as if there were no such event: {refused:?}");
    assert!(its_runs(&w, &id).is_empty());
    // A thread of the member's own sets it off.
    let mine = w.thread(None, "Mine");
    let said = w.ok(w.member(), Command::ThreadSend(ThreadText { thread: mine, text: "Hello".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let seq = said.events.iter().find(|e| e.kind == EventKind::ThreadMessageQueued).unwrap().seq;
    assert!(matches!(w.hub(set_off(&id, "thread.message_queued", seq, "Hello")).unwrap().output, Output::Created { .. }));
}

#[test]
fn run_now_takes_the_events_folded_for_the_next_run() {
    let mut w = World::new();
    let project = w.project("Ops");
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(on_closed(Scope::Workspace, "Closed work", None))));
    let first = an_item_closed(&mut w, &project, "First");
    assert!(matches!(w.hub(set_off(&id, "item.closed", first, "first")).unwrap().output, Output::Created { .. }));
    w.pass(500);
    let second = an_item_closed(&mut w, &project, "Second");
    assert!(matches!(w.hub(set_off(&id, "item.closed", second, "second")).unwrap().output, Output::Skipped { .. }));
    assert!(the_routine(&w, &id).pending.is_some(), "folded");
    // Past its debounce, before the tick fires the fold: run by hand, it
    // takes what was folded, so nothing is dropped or run twice.
    w.pass(2_000);
    assert!(matches!(w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: id.clone() })).output, Output::Created { .. }));
    let ran = its_runs(&w, &id);
    assert_eq!(ran.len(), 2);
    assert_eq!(ran[1].trigger.as_ref().map(|t| t.payloads.clone()), Some(vec!["second".to_owned()]));
    assert!(ran[1].asked);
    assert!(the_routine(&w, &id).pending.is_none());
    w.pass(5_000);
    w.tick();
    assert_eq!(its_runs(&w, &id).len(), 2, "no second run of the same events");
}

#[test]
fn a_run_abandoned_while_its_gate_ran_leaves_what_was_folded_to_run_later() {
    let mut w = World::new();
    let project = w.project("Ops");
    let gate = RoutineGate {
        script: RoutineScript::Argv { program: "/usr/local/bin/has-news".into(), args: Vec::new(), cwd: None },
        runs_on: RoutineRunsOn::ProjectDefault,
        timeout_ms: None,
        mode: GateMode::Output,
        env_keys: Vec::new(),
        env_secrets: Default::default(),
        integration_poll: None,
    };
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(on_closed(Scope::Project { project: project.clone() }, "Closed work", Some(gate)))));
    let first = an_item_closed(&mut w, &project, "First");
    w.hub(set_off(&id, "item.closed", first, "first")).unwrap();
    let waiting = the_routine(&w, &id).running.expect("its gate runs");
    assert_eq!(waiting.stage, Some(RunStage::Gate));
    // An event while the gate runs folds into the next run.
    w.pass(500);
    let second = an_item_closed(&mut w, &project, "Second");
    w.hub(set_off(&id, "item.closed", second, "second")).unwrap();
    assert!(the_routine(&w, &id).pending.is_some());
    // Its project is paused while the gate runs; the gate says go: nothing
    // is done, and what was folded waits to run, not dropped.
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "A break".into(), keep: Keep::default() }));
    w.hub(Command::HubRoutineGateFinished(RoutineGateFinished { run: waiting.run.clone(), evaluation: GateEvaluation::Triggered { payload: "news".into(), truncated: false }, gate_ms: 30, node: None, infra: false })).unwrap();
    let row = the_routine(&w, &id);
    assert!(row.running.is_none());
    assert_eq!(its_runs(&w, &id)[0].result, Some(RunResult::Missed));
    assert!(row.pending.is_some(), "kept");
    assert!(row.next_at.is_some(), "rescheduled");
    // Resumed, the tick runs it: its gate first, with the folded event.
    w.ok(w.member(), Command::ProjectResume(OnProject { project: project.clone() }));
    w.pass(3_000);
    w.tick();
    let ran = its_runs(&w, &id);
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert_eq!(ran[1].trigger.as_ref().map(|t| t.payloads.clone()), Some(vec!["second".to_owned()]));
    assert_eq!(the_routine(&w, &id).running.and_then(|open| open.stage), Some(RunStage::Gate));
}

// ------------------------------- Routines S3 fix round 1: held threads

/// The owner's line set up, with the place contacts run at: his assistant
/// thread.
fn owners_line(w: &mut World) -> (ThreadId, PlaceId) {
    let line = |kind: &str, address: &str| ChannelAddress { kind: kind.into(), address: address.into() };
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(line("phone", "+15550100")), ..ChannelAdd::default() }),
    );
    let place = w.place("Guests", 4);
    (w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant"), place)
}

fn queued_seq(applied: &Applied, thread: &ThreadId) -> u64 {
    applied
        .events
        .iter()
        .find(|e| e.kind == EventKind::ThreadMessageQueued && e.row.id == thread.as_str())
        .unwrap_or_else(|| panic!("a message queued in {thread}: {:?}", applied.events))
        .seq
}

#[test]
fn the_owners_assistant_helpers_contacts_and_channel_threads_never_set_off_an_on_routine() {
    let mut w = World::new();
    let id: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            when: RoutineWhen::On { event: "thread.message_queued".into(), filter: None, debounce_ms: Some(1_000), coalesce: true },
            ..on_closed(Scope::Workspace, "Every message", None)
        }),
    ));
    let (assistant, place) = owners_line(&mut w);
    let mut held: Vec<(&str, u64)> = Vec::new();

    // A helper of the owner's assistant, outside any project: his too.
    let mut helper = new_thread(None, "Look it up");
    helper.parent = Some(ThreadParent { thread: assistant.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&assistant), Command::ThreadCreate(helper)));
    let said = w.ok(w.member(), Command::ThreadSend(ThreadText { thread: helper.clone(), text: "Private".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    held.push(("the assistant's helper", queued_seq(&said, &helper)));

    // A contact's own conversation, and what they write in it.
    let from = ChannelAddress { kind: "phone".into(), address: "+15550142".into() };
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from.clone(), "hi it's Sam", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == from.address).expect("a request").id;
    let contact: ContactId = made(&w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place)),
            name: Some("Sam".into()),
            contact: None,
            confirm_preapproval: false,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    let conversation = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact))
        .expect("their conversation")
        .id;
    let wrote = w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from, "Are we still on for Friday?", 2)));
    held.push(("a contact's conversation", queued_seq(&wrote, &conversation)));

    // A thread a channel opened for that contact.
    let mut opened = new_thread(None, "From the line");
    opened.origin = Some(ThreadOrigin::Channel { channel: "imessage".into(), contact: contact.clone() });
    let opened: ThreadId = made(&w.ok(Actor::Hub, Command::ThreadCreate(opened)));
    let said = w.ok(w.member(), Command::ThreadSend(ThreadText { thread: opened.clone(), text: "Noted".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    held.push(("a thread a channel opened", queued_seq(&said, &opened)));

    for (what, seq) in held {
        let refused = w.hub(set_off(&id, "thread.message_queued", seq, "Private"));
        assert!(matches!(refused, Err(Rejected::Invalid { .. })), "{what}: {refused:?}");
    }
    assert!(its_runs(&w, &id).is_empty());
    // A thread of the member's own work still sets it off.
    let mine = w.thread(None, "Mine");
    let said = w.ok(w.member(), Command::ThreadSend(ThreadText { thread: mine.clone(), text: "Hello".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert!(matches!(w.hub(set_off(&id, "thread.message_queued", queued_seq(&said, &mine), "Hello")).unwrap().output, Output::Created { .. }));
}

#[test]
fn a_program_cut_short_because_its_routine_was_turned_off_ends_with_nothing_done() {
    let mut w = World::new();
    let project = w.project("Ops");
    let gate = RoutineGate {
        script: RoutineScript::Argv { program: "/usr/local/bin/has-news".into(), args: Vec::new(), cwd: None },
        runs_on: RoutineRunsOn::ProjectDefault,
        timeout_ms: None,
        mode: GateMode::Output,
        env_keys: Vec::new(),
        env_secrets: Default::default(),
        integration_poll: None,
    };
    let id: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(on_closed(Scope::Project { project: project.clone() }, "Closed work", Some(gate)))));
    let seq = an_item_closed(&mut w, &project, "First");
    w.hub(set_off(&id, "item.closed", seq, "first")).unwrap();
    let open = the_routine(&w, &id).running.expect("its gate runs");
    // Turned off while the gate runs; the hub cancels the gate on its node,
    // which says so: no run, no failure, no wake used.
    w.ok(w.member(), Command::RoutineTurnOff(OnRoutine { routine: id.clone() }));
    w.hub(Command::HubRoutineGateFinished(RoutineGateFinished {
        run: open.run.clone(),
        evaluation: GateEvaluation::Error { message: "cancelled: it was turned off".into() },
        gate_ms: 20,
        node: None,
        infra: false,
    }))
    .unwrap();
    let row = the_routine(&w, &id);
    let ran = its_runs(&w, &id);
    assert_eq!(ran[0].result, Some(RunResult::Missed), "{:?}", ran[0]);
    assert!(ran[0].summary.contains("turned off while its gate ran"), "{}", ran[0].summary);
    assert_eq!((row.runs, row.failures), (0, 0));
    assert!(row.running.is_none());
}
