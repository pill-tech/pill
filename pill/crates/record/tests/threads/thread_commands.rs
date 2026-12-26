//! Stories about a thread's remaining commands: steering and interrupting a
//! turn, answering what its agent asked in the thread, removing a thread
//! and what it holds, pairing nodes and devices, and the recalls a device
//! is sent.
//!
//! Run with `cargo test -p pill-record --test threads thread_commands::`.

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

fn row(w: &World, thread: &ThreadId) -> Option<Thread> {
    w.store.find::<Thread>(thread.as_str()).unwrap()
}

fn steer(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSteer(ThreadText {
        thread: thread.clone(),
        text: text.into(),
        mentions: Vec::new(),
        execution_target: None,
        draft: None,
    })
}

fn interrupt(thread: &ThreadId) -> Command {
    Command::ThreadInterrupt(OnThread {
        thread: thread.clone(),
    })
}

fn text_part(id: &str) -> NewPart {
    let mut part = PartKind::Text.example();
    part["id"] = id.into();
    serde_json::from_value(part).expect("an example is a part")
}

fn question(thread: &ThreadId, title: &str, parts: &[&str]) -> AskRaise {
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
        parts: parts.iter().map(|id| text_part(id)).collect(),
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

fn made<T: std::str::FromStr>(applied: &Applied) -> T
where
    T::Err: std::fmt::Debug,
{
    match &applied.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("expected a row, got {other:?}"),
    }
}

fn key(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

/// A thread writing a quarterly report is in the middle of a turn when the
/// member remembers the figures changed. He steers it: the words go to the
/// running turn, which goes on. With no turn running there is nothing to
/// steer, and he sends instead. He then stops it; a later thread waiting
/// for the only place has its wanted turn dropped at once, and a thread
/// with no turn has nothing to stop.
#[test]
fn a_running_turn_is_steered_and_interrupted_and_a_waiting_one_dropped() {
    let mut w = World::new();
    let office = w.place("The office machine", 1);
    let report = w.project("Quarterly report");
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: report.clone(),
            threads: Some(vec![PlaceSwitch {
                place: office.clone(),
                on: true,
            }]),
            jobs: None,
            job_box: None,
        }),
    );
    let writer = w.thread(Some(&report), "The writer");
    let charts = w.thread(Some(&report), "The charts");

    // Nothing runs yet: there is nothing to steer.
    let refused = w.refused(w.member(), steer(&writer, "Use the March figures"));
    assert!(
        matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains("send"),
        "{refused}"
    );
    assert!(matches!(
        w.ok(w.member(), interrupt(&writer)).output,
        Output::Skipped { .. }
    ));

    w.hub(wants(&writer)).unwrap();
    let turn = row(&w, &writer).unwrap().turn.unwrap();
    assert!(matches!(
        w.refused(w.member(), steer(&writer, "  ")),
        Rejected::Invalid { .. }
    ));
    let steered = w.ok(w.member(), steer(&writer, "Use the March figures"));
    let told = events_of(&steered.events, EventKind::ThreadSteered);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].detail["turn"], turn.to_string());
    assert_eq!(told[0].detail["text"], "Use the March figures");
    // The member's words outlive the turn: one that ends first carries
    // them into the next.
    assert_eq!(told[0].detail["ephemeral"], false);
    // The turn goes on, and nothing is queued.
    let now = row(&w, &writer).unwrap();
    assert_eq!(
        (now.state, now.turn.clone()),
        (ThreadState::Running, Some(turn.clone()))
    );
    assert!(now.queued.is_empty());

    // The charts thread waits for the place.
    w.hub(wants(&charts)).unwrap();
    let waiting = row(&w, &charts).unwrap();
    assert_eq!(waiting.state, ThreadState::Queued);

    // Interrupting the running turn asks the hub to stop it; the turn ends
    // when the hub says so.
    let asked = w.ok(w.member(), interrupt(&writer));
    assert_eq!(
        events_of(&asked.events, EventKind::ThreadInterruptAsked)[0].detail["turn"],
        turn.to_string()
    );
    assert_eq!(row(&w, &writer).unwrap().state, ThreadState::Running);

    // The waiting turn is dropped at once: nothing of it ran.
    let dropped = w.ok(w.member(), interrupt(&charts));
    assert_eq!(events_of(&dropped.events, EventKind::TurnEnded).len(), 1);
    let charts_now = row(&w, &charts).unwrap();
    assert_eq!(
        (charts_now.state, charts_now.turn),
        (ThreadState::Warm, None)
    );
    let queue = w.store.all::<QueueEntry>().unwrap();
    assert!(queue.is_empty(), "{queue:?}");
}

/// A thread checking a contract asks the member two things, and earlier one
/// thing. He answers in the thread: words for the ask with one part open,
/// and each part by name for the other. An ask of another thread, or one
/// no longer open, is not his to answer there; nor is an agent's.
#[test]
fn a_member_answers_in_the_thread_what_its_agent_asked() {
    let mut w = World::new();
    let matter = w.project("The supplier contract");
    // Two discussions with Hive: only Hive asks the member.
    let clause = w.discussion(&matter, "Clause 12");
    let other = w.discussion(&matter, "Clause 14");

    let one = raised(&w.ok(
        World::agent(&clause),
        Command::AskRaise(question(&clause, "Which jurisdiction?", &["where"])),
    ));
    let two = raised(&w.ok(
        World::agent(&clause),
        Command::AskRaise(question(&clause, "Two things", &["who", "when"])),
    ));
    let respond = |thread: &ThreadId, ask: &AskId, response: serde_json::Value| {
        Command::ThreadRespond(ThreadRespond {
            kept_files: Vec::new(),
            thread: thread.clone(),
            request: ask.to_string(),
            response,
        })
    };

    // Only a member answers.
    assert!(matches!(
        w.refused(
            World::agent(&other),
            respond(&clause, &one, "England".into())
        ),
        Rejected::MembersOnly { .. }
    ));
    // Not in another thread.
    assert!(matches!(
        w.refused(w.member(), respond(&other, &one, "England".into())),
        Rejected::Invalid { .. }
    ));
    // Words for the one open part.
    w.ok(
        w.member(),
        respond(&clause, &one, "England and Wales".into()),
    );
    let answered = w.ask(&one);
    assert_eq!(answered.state, AskState::Answered);
    assert_eq!(
        answered.parts[0].answer.as_ref().unwrap().value,
        AnswerValue::Text {
            text: "England and Wales".into()
        }
    );
    // No longer open.
    assert!(matches!(
        w.refused(w.member(), respond(&clause, &one, "Scotland".into())),
        Rejected::Conflict { .. }
    ));
    // Two parts open: words alone do not say which.
    let refused = w.refused(w.member(), respond(&clause, &two, "Tomorrow".into()));
    assert!(refused.to_string().contains("who, when"), "{refused}");
    w.ok(
        w.member(),
        respond(
            &clause,
            &two,
            serde_json::json!({ "who": "The buyer", "when": { "kind": "text", "text": "By Friday" } }),
        ),
    );
    assert_eq!(w.ask(&two).state, AskState::Answered);
}

/// A member removes a thread that went wrong. It was running a turn, held
/// an item and a place in a resource, had raised an ask, had a wake set,
/// had been seen, was its project's Hive, had started a helper and handed
/// off to another thread. The helper goes too; the thread handed off stays,
/// as its own. What it did stays in the log.
#[test]
fn a_removed_thread_takes_what_it_holds_with_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let press = w.outcome(&launch, "Press kit ready");
    let hive = w.hive(&launch);
    let gone = w.thread(Some(&launch), "Draft the release");
    let (item, _) = w.file(World::agent(&gone), item_under(&press, "Write it"));
    w.claim(&gone, &item, 60_000).unwrap();
    let printer = w.resource("The printer", 1);
    w.ok(
        World::agent(&gone),
        Command::ResourceTake(ResourceTake {
            resource: printer.clone(),
            by: None,
            lease: Some(60_000),
            amount: None,
        }),
    );
    let ask = raised(&w.ok(
        World::agent(&gone),
        Command::AskRaise(question(&gone, "Which quote?", &["which"])),
    ));
    // An earlier question, already answered by Hive and not yet acted on.
    let answered = raised(&w.ok(
        World::agent(&gone),
        Command::AskRaise(question(&gone, "Which printer?", &["printer"])),
    ));
    w.ok(
        World::agent(&hive),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: answered.clone(),
            part: "printer".into(),
            value: AnswerValue::Text {
                text: "The one upstairs".into(),
            },
            through: "the phone".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    w.ok(
        World::agent(&gone),
        Command::WakeSet(WakeSet {
            id: None,
            target: WakeTarget::Thread {
                thread: gone.clone(),
            },
            due_at: Some(w.now + 3_600_000),
            event: None,
        }),
    );
    let mut helper = new_thread(Some(&launch), "Check the quotes");
    helper.parent = Some(ThreadParent {
        thread: gone.clone(),
        parent_as: ParentAs::Helper,
    });
    let helper: ThreadId = made(&w.ok(World::agent(&gone), Command::ThreadCreate(helper)));
    let mut handed = new_thread(Some(&launch), "Carry on the release");
    handed.parent = Some(ThreadParent {
        thread: gone.clone(),
        parent_as: ParentAs::Handoff,
    });
    let handed: ThreadId = made(&w.ok(World::agent(&gone), Command::ThreadCreate(handed)));
    w.hub(wants(&gone)).unwrap();
    let rev = w.store.revision();
    w.ok(
        w.member(),
        Command::ThreadSeen(ThreadSeen {
            thread: gone.clone(),
            rev,
        }),
    );

    let remove = |thread: &ThreadId| {
        Command::ThreadRemove(OnThread { thread: thread.clone() }.into())
    };
    // A member's alone: a thread's call, even Hive's, asks him first.
    assert!(matches!(
        w.ok(World::agent(&hive), remove(&gone)).output,
        Output::Raised { .. }
    ));
    assert!(row(&w, &gone).is_some());
    let removed = w.ok(w.member(), remove(&gone));
    let said = events_of(&removed.events, EventKind::ThreadRemoved);
    assert_eq!(said.len(), 2, "the thread and its helper");
    assert!(row(&w, &gone).is_none());
    assert!(row(&w, &helper).is_none());
    let kept = row(&w, &handed).expect("a thread handed off stays");
    assert_eq!(kept.parent, None);
    // What it held.
    assert_eq!(w.item(&item).claim, None);
    let printer_now = w.store.find::<Resource>(printer.as_str()).unwrap().unwrap();
    assert!(printer_now.holders.is_empty());
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn);
    // Its answered question is neither acted on nor taken back: either
    // would open it again for a thread that is gone.
    let used = w
        .hub(Command::HubAnswerUsed(AnswerUse {
            ask: answered.clone(),
            part: "printer".into(),
            draft: None,
            spend: None,
            last_message: None,
            unapplied: None,
        }))
        .unwrap();
    assert!(
        matches!(&used.output, Output::AnswerNotUsed { reason, .. } if reason.contains("removed")),
        "{:?}",
        used.output
    );
    assert!(matches!(
        w.refused(
            w.member(),
            Command::AskTakeBack(AskTakeBack {
                ask: answered.clone(),
                part: "printer".into(),
            })
        ),
        Rejected::Conflict { .. }
    ));
    assert_eq!(w.ask(&answered).state, AskState::Answered);
    assert!(w
        .store
        .all::<Wake>()
        .unwrap()
        .iter()
        .all(|wake| wake.state != WakeState::Pending));
    assert!(w.store.all::<Seen>().unwrap().is_empty());
    assert!(w.store.all::<QueueEntry>().unwrap().is_empty());
    // A Hive discussion is removed like any thread; the member's next one
    // is with Hive as well.
    w.ok(w.member(), remove(&hive));
    let next = w.discussion(&launch, "Start again");
    assert_eq!(
        row(&w, &next).unwrap().role,
        Some(w.project_role(&launch, ProjectRole::Hive))
    );
    // An id is never used again.
    let mut again = new_thread(None, "Again");
    again.id = Some(gone.clone());
    assert!(matches!(
        w.refused(w.member(), Command::ThreadCreate(again)),
        Rejected::Exists { .. }
    ));
}

/// The member pairs his office machine as a node and his phone as a
/// device, renames them, and revokes the phone when he loses it. A key is
/// the digest of the node's key or the device's token; no two pairings
/// share one; an agent pairs nothing.
#[test]
fn nodes_and_devices_are_paired_renamed_and_revoked_by_the_member() {
    let mut w = World::new();
    let worker = w.thread(None, "Anything");
    let node_pair = |name: &str, key: String| {
        Command::NodePair(NodePair {
            id: None,
            name: name.into(),
            public_key: key,
        })
    };
    let device_pair = |name: &str, key: String| {
        Command::DevicePair(DevicePair {
            id: None,
            name: name.into(),
            public_key: key,
        })
    };
    // A thread's is asked of the member first.
    assert!(matches!(
        w.ok(World::agent(&worker), node_pair("Office", key(1)))
            .output,
        Output::Raised { .. }
    ));
    for bad in [
        "sha256:abc".to_owned(),
        "office".to_owned(),
        format!("sha1:{}", "a".repeat(64)),
        format!("sha256:{}", "z".repeat(64)),
    ] {
        assert!(matches!(
            w.refused(w.member(), node_pair("Office", bad)),
            Rejected::Invalid { .. }
        ));
    }
    assert!(matches!(
        w.refused(w.member(), node_pair(" ", key(1))),
        Rejected::Invalid { .. }
    ));
    let office: NodeId = made(&w.ok(w.member(), node_pair("Office", key(1))));
    let phone: DeviceId = made(&w.ok(w.member(), device_pair("Phone", key(2))));
    // One key, one pairing, of either kind.
    assert!(matches!(
        w.refused(w.member(), device_pair("Laptop", key(1))),
        Rejected::Conflict { .. }
    ));
    assert!(matches!(
        w.refused(
            w.member(),
            node_pair("Spare", key(2).to_uppercase().replace("SHA256", "sha256"))
        ),
        Rejected::Conflict { .. }
    ));
    let device = w.store.find::<Device>(phone.as_str()).unwrap().unwrap();
    assert_eq!(device.member, w.member().member().cloned());

    w.ok(
        w.member(),
        Command::NodeRename(NodeRename {
            node: office.clone(),
            name: "The office machine".into(),
        }),
    );
    assert_eq!(
        w.store.find::<Node>(office.as_str()).unwrap().unwrap().name,
        "The office machine"
    );
    // A thread's is asked of the member first.
    assert!(matches!(
        w.ok(
            World::agent(&worker),
            Command::DeviceRename(DeviceRename {
                device: phone.clone(),
                name: "Lost".into()
            })
        )
        .output,
        Output::Raised { .. }
    ));
    let revoke = || {
        Command::DeviceRevoke(OnDevice {
            device: phone.clone(),
        })
    };
    let revoked = w.ok(w.member(), revoke());
    assert_eq!(
        events_of(&revoked.events, EventKind::DeviceRevoked).len(),
        1
    );
    assert!(
        w.store
            .find::<Device>(phone.as_str())
            .unwrap()
            .unwrap()
            .revoked
    );
    assert!(matches!(
        w.ok(w.member(), revoke()).output,
        Output::Skipped { .. }
    ));
    // Found again, the phone pairs with a new token it makes, never the old.
    assert!(matches!(
        w.refused(w.member(), device_pair("Phone", key(2))),
        Rejected::Conflict { .. }
    ));
    let again: DeviceId = made(&w.ok(w.member(), device_pair("Phone", key(3))));
    assert_ne!(again, phone);

    // A node revoked while it runs a turn names the turns the hub ends.
    let thread = w.thread(None, "On the office machine");
    w.hub(wants(&thread)).unwrap();
    let turn = row(&w, &thread).unwrap().turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart {
        thread: thread.clone(),
        turn,
        node: Some(office.clone()),
        harness: None,
        model: None,
        after: None,
        place: None,
        message: None,
        sandbox_provider: None,
        sandbox_workspace: None,
        in_vm: false,
    }))
    .unwrap();
    let revoked = w.ok(
        w.member(),
        Command::NodeRevoke(OnNode {
            node: office.clone(),
        }),
    );
    let said = events_of(&revoked.events, EventKind::NodeRevoked);
    assert_eq!(
        said[0].detail["running"],
        serde_json::json!([thread.to_string()])
    );
}

/// Memory's `Recent` lists what was asked of it. A device is sent the
/// newest 200 recalls in its catch-up, newest first in the list it reads,
/// and told when one falls out of them.
#[test]
fn a_device_is_sent_the_newest_recalls() {
    let mut w = World::new();
    let member = w.member().member().cloned().unwrap();
    for n in 0..205u64 {
        w.pass(1);
        w.hub(Command::HubRecalled(Recalled {
            id: None,
            question: format!("Question {n}"),
            by: Actor::Member {
                member: member.clone(),
            },
            answer: format!("Answer {n}"),
            from: Vec::new(),
        }))
        .unwrap();
    }
    let changes = w
        .store
        .changes_since(SyncCollection::Open, Revision::ZERO)
        .unwrap();
    let sent: Vec<String> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Put {
                row: AnyRow::Recall(r),
            } => Some(r.question.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(sent.len(), pill_record::RECALLS_HELD as usize);
    assert!(sent.contains(&"Question 204".to_owned()));
    assert!(!sent.contains(&"Question 4".to_owned()));
    // A new one, since a revision, is sent.
    let at = w.store.revision();
    w.pass(1);
    w.hub(Command::HubRecalled(Recalled {
        id: None,
        question: "Question 205".into(),
        by: Actor::Member { member },
        answer: "Answer 205".into(),
        from: Vec::new(),
    }))
    .unwrap();
    // ... and the one it pushes out of the 200 is sent as gone, so a device
    // holds the same 200.
    let since = w.store.changes_since(SyncCollection::Open, at).unwrap();
    assert_eq!(since.len(), 2, "{since:?}");
    assert!(since.iter().any(
        |c| matches!(c, Change::Put { row: AnyRow::Recall(r) } if r.question == "Question 205")
    ));
    let left = since
        .iter()
        .find_map(|c| match c {
            Change::Gone { row, .. } => Some(row.id.clone()),
            _ => None,
        })
        .expect("a recall gone");
    let left: Recall = w.store.find(&left).unwrap().unwrap();
    assert_eq!(left.question, "Question 5");
}

/// Only a project's Hive, of its threads, pauses the project; a thread in
/// its workhorse role asks instead.
#[test]
fn only_hive_pauses_its_project() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let worker = w.thread(Some(&launch), "Draft the release");
    let pause = || {
        Command::ProjectPause(ProjectPause {
            project: launch.clone(),
            reason: "Waiting for the budget.".into(),
            keep: Keep::default(),
        })
    };
    let refused = w.refused(World::agent(&worker), pause());
    assert!(
        matches!(
            refused,
            Rejected::MembersOnly { .. } | Rejected::NotAllowed { .. }
        ),
        "{refused:?}"
    );
    w.ok(World::agent(&hive), pause());
    let project = w.store.find::<Project>(launch.as_str()).unwrap().unwrap();
    assert_eq!(project.state, ProjectState::Paused);
}

/// The member names no role for a thread: in a project his thread is a
/// discussion with its Hive, which starts threads in the other roles.
#[test]
fn a_member_names_no_role() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let mut named = new_thread(Some(&launch), "Draft the release");
    named.role = Some(workhorse.clone());
    let refused = w.refused(w.member(), Command::ThreadCreate(named));
    assert!(
        matches!(refused, Rejected::Invalid { .. })
            && refused.to_string().contains("names no role"),
        "{refused}"
    );
    let mine: ThreadId = made(&w.ok(
        w.member(),
        Command::ThreadCreate(new_thread(Some(&launch), "Talk it through")),
    ));
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    assert_eq!(row(&w, &mine).unwrap().role, Some(hive_role));
    // Hive starts one in the workhorse role.
    w.thread_in(&launch, &workhorse, "Draft the release");
}

/// The `changes` points the transcripts offer, as the hub's store would.
#[derive(Clone, Default)]
struct Points(std::sync::Arc<std::sync::Mutex<Vec<(ThreadId, String)>>>);

impl pill_record::Transcripts for Points {
    fn message(&self, _thread: &ThreadId, _seq: u64) -> Option<pill_record::Said> {
        None
    }
    fn restore_point(&self, thread: &ThreadId, point: &str) -> bool {
        self.0
            .lock()
            .unwrap()
            .iter()
            .any(|(t, p)| t == thread && p == point)
    }
}

/// A thread drafting a release runs a turn on the office machine. The
/// member moves it to a stronger model from its next turn; it moves itself
/// to the spare machine; it compacts its context and goes back to what it
/// had before its last edit. None of it happens while a turn runs or
/// waits; a model is the member's to choose; another thread that is not
/// the project's Hive moves nothing; and a point its transcript does not
/// offer is not one to go back to.
#[test]
fn a_thread_is_handed_off_compacted_and_restored_between_turns() {
    let points = Points::default();
    let mut w = World::with(
        pill_record::SqliteStore::in_memory()
            .unwrap()
            .with_transcripts(Box::new(points.clone())),
    );
    w.account("the main account");
    w.runs_on("the main account");
    for name in ["the everyday model", "the strong model"] {
        w.ok(
            w.member(),
            Command::ModelAdd(ModelAdd {
                name: name.into(),
                names: ModelNames::default(),
                efforts: Vec::new(),
                accounts: vec!["the main account".into()],
            }),
        );
    }
    // What its threads start on, so the strong one is a move.
    w.ok(
        w.member(),
        Command::WorkspaceSetDefaultModel(SetDefaultModel {
            model: "the everyday model".into(),
            harness: None,
            effort: None,
            speed: None,
        }),
    );
    let office = w.place("The office machine", 1);
    let spare = w.place("The spare machine", 1);
    let launch = w.project("Spring launch");
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: launch.clone(),
            threads: Some(vec![PlaceSwitch {
                place: office.clone(),
                on: true,
            }]),
            jobs: None,
            job_box: None,
        }),
    );
    let hive = w.hive(&launch);
    let draft = w.thread(Some(&launch), "Draft the release");
    let other = w.thread(Some(&launch), "The charts");
    let handoff = |model: Option<&str>, place: Option<&PlaceId>| {
        Command::ThreadHandoff(ThreadHandoff {
            thread: draft.clone(),
            model: model.map(str::to_owned),
            harness: None,
            place: place.cloned(),
            effort: None,
            speed: None,
            source: None,
        })
    };
    let compact = || {
        Command::ThreadCompact(ThreadCompact {
            thread: draft.clone(),
            handoff: None,
        })
    };
    let restore = |point: &str| {
        Command::ThreadRestore(ThreadRestore {
            thread: draft.clone(),
            point: point.into(),
        })
    };

    // Before it has run there is nothing to compact.
    assert!(matches!(
        w.ok(w.member(), compact()).output,
        Output::Skipped { .. }
    ));
    assert!(matches!(
        w.refused(w.member(), handoff(None, None)),
        Rejected::Invalid { .. }
    ));

    // A turn runs: nothing moves.
    w.hub(wants(&draft)).unwrap();
    let turn = row(&w, &draft).unwrap().turn.unwrap();
    for command in [
        handoff(Some("the strong model"), None),
        compact(),
        restore("before the edit"),
    ] {
        let refused = w.refused(w.member(), command);
        assert!(
            matches!(refused, Rejected::Conflict { .. })
                && refused.to_string().contains("interrupt"),
            "{refused}"
        );
    }
    w.hub(Command::HubTurnEnd(TurnEnd {
        thread: draft.clone(),
        turn: Some(turn),
        how: HowEnded::Completed,
        reason: None,
    }))
    .unwrap();

    // A model: the member's, the thread's own, a thread's that started it
    // or its Hive's to choose; another thread's not.
    assert!(matches!(
        w.refused(
            World::agent(&other),
            handoff(Some("the strong model"), None)
        ),
        Rejected::NotAllowed { .. }
    ));
    let moved = w.ok(World::agent(&draft), handoff(Some("the strong model"), None));
    let told = events_of(&moved.events, EventKind::ThreadHandedOff);
    assert_eq!(told[0].detail["to"]["model"], "the strong model");
    let now = row(&w, &draft).unwrap();
    assert_eq!(now.model.as_deref(), Some("the strong model"));
    assert!(now.chosen);
    assert!(matches!(
        w.ok(w.member(), handoff(Some("the strong model"), None))
            .output,
        Output::Skipped { .. }
    ));

    // A place: the thread itself or its Hive may move it; another may not.
    assert!(matches!(
        w.refused(World::agent(&other), handoff(None, Some(&spare))),
        Rejected::NotAllowed { .. }
    ));
    w.ok(World::agent(&draft), handoff(None, Some(&spare)));
    assert_eq!(row(&w, &draft).unwrap().pinned_place, Some(spare.clone()));
    assert!(matches!(
        w.ok(World::agent(&hive), handoff(None, Some(&spare)))
            .output,
        Output::Skipped { .. }
    ));
    // Not to a place its role may not use.
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    w.ok(
        w.member(),
        Command::RoleUpdate(
            serde_json::from_value(
                serde_json::json!({ "role": workhorse, "may_use": { "places": [office] } }),
            )
            .unwrap(),
        ),
    );
    let refused = w.refused(World::agent(&draft), handoff(None, Some(&spare)));
    assert!(refused.to_string().contains("may not use"), "{refused}");

    // Compacting: asked of the hub, for before the next turn.
    let asked = w.ok(World::agent(&draft), compact());
    assert_eq!(
        events_of(&asked.events, EventKind::ThreadCompactAsked).len(),
        1
    );
    assert!(matches!(
        w.refused(World::agent(&other), compact()),
        Rejected::NotAllowed { .. }
    ));
    // A role that compacts only when asked: its own agent does not decide.
    w.ok(
        w.member(),
        Command::RoleUpdate(
            serde_json::from_value(serde_json::json!({ "role": workhorse, "compact": "ask" }))
                .unwrap(),
        ),
    );
    assert!(matches!(
        w.refused(World::agent(&draft), compact()),
        Rejected::NotAllowed { .. }
    ));
    w.ok(w.member(), compact());

    // Restoring: only to a point the transcript offers.
    assert!(matches!(
        w.refused(w.member(), restore("before the edit")),
        Rejected::Invalid { .. }
    ));
    points
        .0
        .lock()
        .unwrap()
        .push((draft.clone(), "before the edit".into()));
    assert!(matches!(
        w.refused(World::agent(&other), restore("before the edit")),
        Rejected::NotAllowed { .. }
    ));
    let back = w.ok(World::agent(&draft), restore("before the edit"));
    assert_eq!(
        events_of(&back.events, EventKind::ThreadRestoreAsked)[0].detail["point"],
        "before the edit"
    );
}

/// `thread.remove` with `only_if_empty` (a composer taking back the thread it
/// opened for a first message the hub refused): a thread that holds nothing
/// goes; one with anything in its transcript, its queue or a turn stays, the
/// removal refused and nothing of it touched. Left out, or false, a removal
/// takes a thread whatever it holds, as it always did.
#[test]
fn a_removal_only_if_empty_leaves_a_thread_that_holds_anything() {
    let mut w = World::new();
    let office = w.place("The office machine", 2);
    let report = w.project("Quarterly report");
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: report.clone(),
            threads: Some(vec![PlaceSwitch { place: office.clone(), on: true }]),
            jobs: None,
            job_box: None,
        }),
    );
    let remove = |thread: &ThreadId, only_if_empty: bool| {
        Command::ThreadRemove(ThreadRemove { thread: thread.clone(), only_if_empty })
    };
    let not_empty = |w: &mut World, thread: &ThreadId, why: &str| {
        let before = row(w, thread).expect(why);
        let refused = w.refused(w.member(), remove(thread, true));
        assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains("not empty"), "{why}: {refused}");
        assert_eq!(row(w, thread).as_ref(), Some(&before), "{why}: left whole");
    };

    // Fresh: nothing in it, nothing queued, no turn, asleep. It goes.
    let fresh = w.thread(Some(&report), "Fresh");
    let r = row(&w, &fresh).unwrap();
    assert_eq!((r.last_seq, r.queued.len(), r.turn.is_none(), r.state), (0, 0, true, ThreadState::Asleep));
    let gone = w.ok(w.member(), remove(&fresh, true));
    assert_eq!(events_of(&gone.events, EventKind::ThreadRemoved).len(), 1);
    assert!(row(&w, &fresh).is_none());

    // (ii) A message waits in its queue.
    let queued = w.thread(Some(&report), "Queued");
    w.ok(
        w.member(),
        Command::ThreadSend(ThreadText {
            thread: queued.clone(),
            text: "Use the March figures".into(),
            mentions: Vec::new(),
            execution_target: None,
            draft: None,
        }),
    );
    assert!(!row(&w, &queued).unwrap().queued.is_empty(), "the message waits");
    not_empty(&mut w, &queued, "a message queued");

    // (iii) A turn is wanted, then runs.
    let busy = w.thread(Some(&report), "Busy");
    w.hub(wants(&busy)).unwrap();
    let turn = row(&w, &busy).unwrap().turn.clone().expect("a turn");
    not_empty(&mut w, &busy, "a turn");

    // (i) Its transcript holds something, the turn that wrote it ended.
    w.hub(Command::HubProgress(TurnProgress {
        thread: busy.clone(),
        turn: turn.clone(),
        last_seq: 3,
        last_line: Some("Reading the figures".into()),
        last_at: Some(w.now),
        context: None,
    }))
    .unwrap();
    w.hub(Command::HubTurnEnd(TurnEnd { thread: busy.clone(), turn: Some(turn), how: HowEnded::Completed, reason: None })).unwrap();
    let r = row(&w, &busy).unwrap();
    assert_eq!((r.last_seq, r.queued.len(), r.turn.is_none(), r.state), (3, 0, true, ThreadState::Warm), "its transcript, and warm");
    not_empty(&mut w, &busy, "a transcript, warm");

    // Its transcript alone: settled, then brought back, it is asleep again
    // with nothing queued and no turn; only `last_seq` keeps it.
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: busy.clone() }));
    w.ok(w.member(), Command::ThreadUnarchive(OnThread { thread: busy.clone() }));
    let r = row(&w, &busy).unwrap();
    assert_eq!(
        (r.last_seq, r.queued.len(), r.turn.is_none(), r.state, r.joined_at),
        (3, 0, true, ThreadState::Asleep, None),
        "only its transcript holds anything"
    );
    not_empty(&mut w, &busy, "a transcript alone");

    // Settled, never run: nothing in it, but archived; only its state keeps it.
    let settled = w.thread(Some(&report), "Settled");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: settled.clone() }));
    let r = row(&w, &settled).unwrap();
    assert_eq!(
        (r.last_seq, r.queued.len(), r.turn.is_none(), r.state, r.joined_at),
        (0, 0, true, ThreadState::Archived, None),
        "only its state holds anything"
    );
    not_empty(&mut w, &settled, "archived");

    // Left out, or false: removed whatever it holds.
    w.ok(w.member(), remove(&busy, false));
    assert!(row(&w, &busy).is_none());
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: queued.clone() }.into()));
    assert!(row(&w, &queued).is_none());
    w.ok(w.member(), remove(&settled, false));
    assert!(row(&w, &settled).is_none());
}
