//! A turn whose cloud sandbox has no room waits in the queue for it, as a
//! turn waits for a place's (`Capacity::Sandbox`): the same turn, for whom
//! it was, in the place it had; and is let in by the hub alone, once it
//! kept room for it.
//!
//! Run with `cargo test -p pill-record --test sandboxes sandbox_room_wait::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::places::JobCap;
use pill_proto::*;
use pill_record::{Said, SqliteStore, Transcripts};

struct Lab {
    w: World,
    project: ProjectId,
    cloud: SandboxProviderId,
    spare: SandboxProviderId,
}

fn provider(w: &mut World, name: &str) -> SandboxProviderId {
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: format!("/opt/{name}"),
            name: Some(name.into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    workspace(w).sandbox_providers.into_iter().find(|p| p.name == name).expect("the provider added").id
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

/// Transcripts whose first piece is always the member's.
struct OneMessage;

impl Transcripts for OneMessage {
    fn message(&self, _thread: &ThreadId, seq: u64) -> Option<Said> {
        (seq == 1).then(|| Said { member: MemberId::parse("mem_01JD0000000000000000000001").unwrap(), text: "Go".into(), at: None })
    }
}

fn lab() -> Lab {
    lab_in(World::new())
}

fn lab_with(store: SqliteStore) -> Lab {
    lab_in(World::with(store))
}

fn lab_in(mut w: World) -> Lab {
    let cloud = provider(&mut w, "Cloud");
    let spare = provider(&mut w, "Spare");
    let project = w.project("Launch");
    Lab { w, project, cloud, spare }
}

impl Lab {
    fn row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
    }

    fn entry(&self, thread: &ThreadId) -> Option<QueueEntry> {
        self.w.store.find::<QueueEntry>(&Runner::Thread { thread: thread.clone() }.key()).unwrap()
    }

    /// A thread of the project whose target is `target`.
    fn thread(&mut self, title: &str, role: Option<&RoleId>, target: &str) -> ThreadId {
        let project = self.project.clone();
        let thread = match role {
            Some(role) => self.w.thread_in(&project, role, title),
            None => self.w.thread(Some(&project), title),
        };
        self.target(&thread, target);
        thread
    }

    fn target(&mut self, thread: &ThreadId, target: &str) {
        let target: ExecTarget = serde_json::from_value(serde_json::json!(target)).unwrap();
        self.w.ok(self.w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(target), continue_with: None }));
    }

    fn want(&mut self, thread: &ThreadId, person_waiting: bool) -> Output {
        self.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting, move_up_only_if_queued: false })).unwrap().output
    }

    /// The hub found no room for its running turn's sandbox.
    fn parks(&mut self, thread: &ThreadId, provider: Option<&SandboxProviderId>) -> Output {
        let turn = self.row(thread).turn.expect("a turn");
        self.w.hub(Command::HubTurnSandboxWait(TurnSandboxWait { thread: thread.clone(), turn, provider: provider.cloned() })).unwrap().output
    }

    fn admit(&mut self, thread: &ThreadId) -> Output {
        self.w.hub(Command::HubSandboxAdmit(OnThread { thread: thread.clone() })).unwrap().output
    }

    fn waiters(&self) -> Vec<ThreadId> {
        self.w.store.sandbox_waiters(self.w.now).unwrap().into_iter().map(|w| w.thread).collect()
    }

    fn who(thread: &ThreadId) -> OnQueued {
        OnQueued { who: Runner::Thread { thread: thread.clone() } }
    }
}

/// Parked, a turn is the same turn, waiting for its provider's room and
/// saying so; its role's room is another's meanwhile; nothing but the hub's
/// word lets it in.
#[test]
fn a_turn_with_no_sandbox_room_waits_in_the_queue_and_only_the_hub_lets_it_in() {
    let mut lab = lab();
    let one = lab.w.role("One at once", |r| r.at_once = Some(1));
    let cloud = lab.cloud.clone();
    let on = format!("sandbox:{cloud}");
    let a = lab.thread("A", Some(&one), &on);
    let b = lab.thread("B", Some(&one), &on);
    assert_eq!(lab.want(&a, false), Output::Started);
    assert!(matches!(lab.want(&b, false), Output::Queued { waits_for: Capacity::Role { .. }, .. }), "the role's one");
    let turn = lab.row(&a).turn.unwrap();
    lab.w.hub(Command::HubSandboxStatus(SandboxStatusSet { thread: a.clone(), turn: turn.clone(), status: Some(SandboxReadying::Starting) })).unwrap();

    let waits_for = Capacity::Sandbox { provider: Some(cloud.clone()) };
    assert_eq!(lab.parks(&a, Some(&cloud)), Output::Queued { who: Runner::Thread { thread: a.clone() }, waits_for: waits_for.clone(), turn: Some(turn.clone()) });
    let row = lab.row(&a);
    assert_eq!((row.state, row.turn.as_ref(), row.sandbox_status, row.running_since), (ThreadState::Queued, Some(&turn), None, None), "the same turn, not running");
    let entry = lab.entry(&a).expect("its place in the queue");
    assert_eq!((&entry.waits_for, entry.turn.as_ref(), entry.project.as_ref()), (&waits_for, Some(&turn), Some(&lab.project)));
    assert_eq!(entry.why.as_deref(), Some("Cloud has as many sandboxes awake as it may"));
    assert_eq!(entry.waits_for.key(), format!("sandbox:{cloud}"));
    assert_eq!(Capacity::Sandbox { provider: None }.key(), "sandbox");
    assert_eq!(lab.row(&b).state, ThreadState::Running, "its role's room is free at once");
    // Said again: skipped, nothing written twice.
    let wait = Command::HubTurnSandboxWait(TurnSandboxWait { thread: a.clone(), turn: turn.clone(), provider: Some(cloud.clone()) });
    assert!(matches!(lab.w.hub(wait).unwrap().output, Output::Skipped { .. }));

    // Room of any other kind, the limits changed, the queue weighed again:
    // it waits on, never let in to find none.
    lab.w.hub(Command::HubTurnEnded(OnThread { thread: b.clone() })).unwrap();
    lab.w.ok(lab.w.member(), Command::SandboxProviderReorder(SandboxProviderReorder { providers: Vec::new(), sandboxes_at_once: Some(JobCap::Count(9)), threads_at_once: None, jobs_at_once: None }));
    lab.w.ok(lab.w.member(), Command::QueueRunNext(Lab::who(&a)));
    assert!(matches!(lab.want(&a, true), Output::Queued { .. }));
    lab.w.tick();
    assert_eq!(lab.row(&a).state, ThreadState::Queued);
    assert_eq!(lab.waiters(), vec![a.clone()]);

    assert_eq!(lab.admit(&a), Output::Started);
    let row = lab.row(&a);
    assert_eq!((row.state, row.turn.as_ref(), row.place.as_ref()), (ThreadState::Running, Some(&turn), None));
    assert!(lab.entry(&a).is_none());
    assert!(matches!(lab.admit(&a), Output::Skipped { .. }), "it waits no more");
}

/// Let in and turned away again, it stands where it stood: since when, a
/// person waiting, said to run next.
#[test]
fn a_turn_turned_away_again_keeps_its_place_in_the_queue() {
    let mut lab = lab();
    let cloud = lab.cloud.clone();
    let on = format!("sandbox:{cloud}");
    let a = lab.thread("A", None, &on);
    assert_eq!(lab.want(&a, true), Output::Started);
    lab.parks(&a, Some(&cloud));
    lab.w.pass(60_000);
    lab.w.ok(lab.w.member(), Command::QueueRunNext(Lab::who(&a)));
    let before = lab.entry(&a).unwrap();
    assert!(before.run_next.is_some());
    lab.w.pass(60_000);
    assert_eq!(lab.admit(&a), Output::Started);
    lab.w.pass(1_000);
    lab.parks(&a, None);
    let after = lab.entry(&a).unwrap();
    assert_eq!((after.entered_at, after.run_next, after.resuming, after.person_waiting), (before.entered_at, before.run_next, before.resuming, before.person_waiting));
    assert_eq!(after.waits_for, Capacity::Sandbox { provider: None });
    assert_eq!(after.why.as_deref(), Some("as many cloud sandboxes are awake as may be"));
}

/// The hub serves them in the queue's order: said to run next, a person
/// waiting, then by age; one its project holds, or an ask blocks, is no
/// waiter for room, and says what holds it.
#[test]
fn the_waiters_are_in_the_queues_order_and_only_those_room_would_start() {
    let mut lab = lab();
    let cloud = lab.cloud.clone();
    let on = format!("sandbox:{cloud}");
    let mut threads = Vec::new();
    for (title, person) in [("Old", false), ("New", false), ("Asked", true), ("Said", false)] {
        let t = lab.thread(title, None, &on);
        assert_eq!(lab.want(&t, person), Output::Started);
        if person {
            // As the hub parks a turn a person waits on.
            lab.parks(&t, Some(&cloud));
            assert!(matches!(lab.want(&t, true), Output::Queued { .. }));
        } else {
            lab.parks(&t, Some(&cloud));
        }
        lab.w.pass(1_000);
        threads.push(t);
    }
    let [old, new, asked, said] = <[ThreadId; 4]>::try_from(threads).unwrap();
    lab.w.ok(lab.w.member(), Command::QueueRunNext(Lab::who(&said)));
    assert_eq!(lab.waiters(), vec![said.clone(), asked.clone(), old.clone(), new.clone()]);
    let waiters = lab.w.store.sandbox_waiters(lab.w.now).unwrap();
    assert_eq!(waiters[0].providers, vec![cloud]);
    assert_eq!(waiters.iter().map(|w| (w.run_next, w.person_waiting)).collect::<Vec<_>>(), [(true, false), (false, true), (false, false), (false, false)]);

    // Cancelled: gone from the line, its turn with it.
    lab.w.ok(lab.w.member(), Command::QueueCancel(Lab::who(&old)));
    assert_eq!((lab.row(&old).state, lab.row(&old).turn), (ThreadState::Asleep, None));
    assert!(lab.entry(&old).is_none());
    assert_eq!(lab.waiters(), vec![said.clone(), asked.clone(), new.clone()]);

    let project = lab.project.clone();
    lab.w.ok(lab.w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() }));
    assert!(lab.waiters().is_empty(), "room would start none");
    assert!(matches!(lab.entry(&new).unwrap().held, Some(QueueHold::Project { .. })), "and each says why");
    assert!(matches!(lab.admit(&new), Output::Skipped { .. }));
    assert_eq!(lab.row(&new).state, ThreadState::Queued);
    lab.w.ok(lab.w.member(), Command::ProjectResume(OnProject { project }));
    assert!(lab.entry(&new).unwrap().held.is_none(), "held no more");
    assert_eq!(lab.waiters(), vec![said, asked, new]);
}

/// One that runs elsewhere now waits for no sandbox: its target changed, or
/// its provider removed.
#[test]
fn a_waiter_whose_target_or_provider_went_is_weighed_as_any_other() {
    let mut lab = lab();
    let (cloud, spare) = (lab.cloud.clone(), lab.spare.clone());
    let a = lab.thread("A", None, &format!("sandbox:{cloud},{spare}"));
    assert_eq!(lab.want(&a, false), Output::Started);
    lab.parks(&a, None);
    assert_eq!(lab.w.store.sandbox_waiters(lab.w.now).unwrap()[0].providers, vec![cloud.clone(), spare.clone()]);
    lab.w.ok(lab.w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: cloud }));
    assert_eq!(lab.row(&a).state, ThreadState::Queued, "the other still runs it");
    assert_eq!(lab.w.store.sandbox_waiters(lab.w.now).unwrap()[0].providers, vec![spare.clone()]);
    lab.w.ok(lab.w.member(), Command::SandboxProviderRemove(OnSandboxProvider { provider: spare }));
    assert!(!lab.entry(&a).is_some_and(|e| matches!(e.waits_for, Capacity::Sandbox { .. })), "no provider is left to wait for: {:?}", lab.entry(&a));
}

/// A turn something took is never put back in the queue.
#[test]
fn a_turn_already_taken_is_never_parked() {
    let mut lab = lab();
    let cloud = lab.cloud.clone();
    let a = lab.thread("A", None, &format!("sandbox:{cloud}"));
    assert_eq!(lab.want(&a, false), Output::Started);
    let turn = lab.row(&a).turn.unwrap();
    lab.w
        .hub(Command::HubTurnStarted(TurnStart { thread: a.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: Some(cloud.clone()), sandbox_workspace: None, in_vm: false, node_begun: false }))
        .unwrap();
    assert!(matches!(lab.parks(&a, Some(&cloud)), Output::Skipped { .. }));
    assert_eq!(lab.row(&a).state, ThreadState::Running);
}

/// The limits, kept as set and cleared by 0, in all and by provider; any of
/// the three alone changes them and leaves the order.
#[test]
fn the_sandbox_limits_are_set_cleared_and_bounded() {
    let mut lab = lab();
    let (cloud, spare) = (lab.cloud.clone(), lab.spare.clone());
    let all = |sandboxes: Option<JobCap>, threads: Option<JobCap>| Command::SandboxProviderReorder(SandboxProviderReorder { providers: Vec::new(), sandboxes_at_once: sandboxes, threads_at_once: threads, jobs_at_once: None });
    let applied = lab.w.ok(lab.w.member(), all(Some(JobCap::Count(100)), Some(JobCap::Unlimited)));
    let said = &events_of(&applied.events, EventKind::SandboxProviderReordered)[0].detail;
    assert_eq!((&said["sandboxes_at_once"], &said["threads_at_once"]), (&serde_json::json!(100), &serde_json::json!("unlimited")));
    let kept = workspace(&lab.w).sandbox_jobs;
    assert_eq!((kept.sandboxes_at_once, kept.threads_at_once, kept.at_once), (Some(JobCap::Count(100)), Some(JobCap::Unlimited), None));
    assert_eq!(workspace(&lab.w).sandbox_providers.iter().map(|p| p.id.clone()).collect::<Vec<_>>(), vec![cloud.clone(), spare], "the order stays");
    lab.w.ok(lab.w.member(), all(None, Some(JobCap::Count(0))));
    assert_eq!(workspace(&lab.w).sandbox_jobs.threads_at_once, None);
    lab.w.refused(lab.w.member(), all(Some(JobCap::Count(10_001)), None));

    let one = |args: serde_json::Value| {
        let mut args = args;
        args["provider"] = serde_json::json!(cloud);
        serde_json::from_value::<Command>(serde_json::json!({ "name": "sandbox_provider.update", "args": args })).unwrap()
    };
    lab.w.ok(lab.w.member(), one(serde_json::json!({ "max_sandboxes": 50, "max_threads": 40 })));
    let limits = workspace(&lab.w).sandbox_jobs.of(&cloud);
    assert_eq!((limits.max_sandboxes(), limits.max_threads(), limits.max_jobs()), (JobCap::Count(50), JobCap::Count(40), JobCap::Count(50)));
    lab.w.refused(lab.w.member(), one(serde_json::json!({ "max_threads": 10_001 })));
    lab.w.ok(lab.w.member(), one(serde_json::json!({ "max_sandboxes": 0, "max_threads": 0 })));
    assert!(workspace(&lab.w).sandbox_jobs.of(&cloud).is_empty(), "all defaults again: nothing kept");
}

/// The hub's carry-on of a cut turn takes nothing of the queue: a message
/// heading it that cannot run now is not in its way, so it is offered room
/// as `hub.sandbox_admit` lets it in.
#[test]
fn a_carry_on_is_offered_room_whatever_heads_its_queue() {
    let mut lab = lab();
    // One router that serves the model to two harnesses (as
    // `model_scoping` has it), and the thread in one of them.
    for harness in ["opencode", "pi"] {
        lab.w.harness(harness);
    }
    let router = ApiProviderAdd {
        name: "shared-router".into(),
        preset: pill_proto::api::ApiPreset::Custom,
        label: None,
        base_url: Some("https://router.example".into()),
        wire: Some(pill_proto::api::ApiWire::OpenaiCompatible),
        models: [("gpt-6-sol".to_owned(), String::new())].into(),
        caps: Default::default(),
        harnesses: Some(vec!["opencode".into(), "pi".into()]),
        verify: false,
        credential: "keys/shared-router".into(),
        key: None,
        secret_ref: None,
    };
    lab.w.ok(lab.w.member(), Command::ApiProviderAdd(router));
    for harness in ["opencode", "pi"] {
        lab.w.ok(lab.w.member(), Command::HarnessSetAuth(HarnessSetAuth { harness: harness.into(), mode: AuthMode::Api, provider: Some("shared-router".into()) }));
    }
    let cloud = lab.cloud.clone();
    let a = lab.thread("A", None, &format!("sandbox:{cloud}"));
    let into = serde_json::json!({ "thread": a, "model": "gpt-6-sol", "harness": "pi" });
    lab.w.ok(lab.w.member(), Command::ThreadHandoff(serde_json::from_value(into).unwrap()));
    assert_eq!(lab.want(&a, false), Output::Started);
    let turn = lab.row(&a).turn.unwrap();
    let cut = lab.w.hub(Command::HubTurnCut(TurnCut { thread: a.clone(), turn, reason: "its sandbox was lost".into() })).unwrap().output;
    assert_eq!(cut, Output::Started, "the premise: it is carried on");
    assert!(matches!(lab.parks(&a, Some(&cloud)), Output::Queued { .. }));
    // The member's word for another harness, while the thread's own still
    // finishes work: held at the head of the queue.
    let elsewhere = ExecutionTarget { harness: Some("opencode".into()), ..ExecutionTarget::default() };
    lab.w.ok(lab.w.member(), Command::ThreadSend(ThreadText { thread: a.clone(), text: "Go on in OpenCode".into(), mentions: Vec::new(), execution_target: Some(elsewhere), draft: None }));
    lab.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: a.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    let before = lab.row(&a);
    assert_eq!(lab.waiters(), vec![a.clone()], "it takes none of the queue");
    assert_eq!(lab.admit(&a), Output::Started, "and is let in just so");
    assert_eq!(lab.row(&a).harness, before.harness, "never moved for a message it does not take");
}

/// Rewound while it waits for a cloud sandbox to have room, a thread waits
/// no more: its place in the queue goes and its turn with it, so the hub's
/// next look finds none to let in, and room it kept meanwhile is refused.
#[test]
fn a_waiter_rewound_leaves_the_queue_and_is_let_in_no_more() {
    // `thread.rewind` came after this wait's base: on a tree without it
    // there is nothing to rewind.
    let rewind = |thread: &ThreadId| serde_json::from_value::<Command>(serde_json::json!({ "name": "thread.rewind", "args": { "thread": thread, "message_seq": 1 } }));
    let mut lab = lab_with(SqliteStore::in_memory().unwrap().with_transcripts(Box::new(OneMessage)));
    let cloud = lab.cloud.clone();
    let on = format!("sandbox:{cloud}");
    let (a, b) = (lab.thread("A", None, &on), lab.thread("B", None, &on));
    if rewind(&a).is_err() {
        return;
    }
    for t in [&a, &b] {
        assert_eq!(lab.want(t, false), Output::Started);
        assert!(matches!(lab.parks(t, Some(&cloud)), Output::Queued { .. }));
        lab.w.pass(1_000);
    }
    assert_eq!(lab.waiters(), vec![a.clone(), b.clone()]);
    let applied = lab.w.ok(lab.w.member(), rewind(&a).unwrap());
    assert_eq!(events_of(&applied.events, EventKind::QueueCancelled).len(), 1);
    assert!(lab.entry(&a).is_none());
    let row = lab.row(&a);
    assert_eq!((row.state, row.turn), (ThreadState::Warm, None));
    assert_eq!(lab.waiters(), vec![b.clone()], "the other's turn now");
    assert!(matches!(lab.admit(&a), Output::Skipped { .. }), "the room kept for it is let go");
    assert_eq!(lab.admit(&b), Output::Started);
}
