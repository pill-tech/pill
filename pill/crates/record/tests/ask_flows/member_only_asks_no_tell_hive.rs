//! An ask that is the member's never tells Hive of it
//! (`itm_01MA5BZ3MFFRE7ZT87ZDGKDDNQ`, `bugs/triage #27165`). Hive could
//! not answer it, so no hidden check-in is opened or woken for it.
//!
//! This covers every kind of ask only the member answers: a job Hive may
//! not decide, a spend, a draft, a secret, computer use, another setting,
//! a gate the member set to `ask`, and a reader's leave to act. Each one
//! emits no `hive.told` and opens no check-in. Its `via` is the live Hive
//! thread that started the asker, or nothing for a worker the hub
//! dispatched. A job Hive may decide still goes to a check-in, which says
//! yes. A Hive thread of the ask's project folds a dispatched worker's
//! drafts, which have no `via`, and never across a sealed wall.
//!
//! Run with `cargo test -p pill-record --test ask_flows member_only_asks_no_tell_hive::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::sandbox_jobs::JobPull;
use pill_proto::*;
use serde_json::json;

fn heavy_provider(w: &mut World) {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
}

fn in_sandbox(thread: &ThreadId, sandbox: JobSandbox) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(sandbox), notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// The project's hidden hub threads (check-ins and scoped Hive workers),
/// archived or not: any opened for an ask is counted.
fn hidden_threads(w: &World, project: &ProjectId) -> usize {
    w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub()).count()
}

/// Every message queued in the project's threads: a check-in woken for an
/// ask is told something.
fn queued(w: &World, project: &ProjectId) -> usize {
    w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)).map(|t| t.queued.len()).sum()
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
}

fn part(spec: serde_json::Value) -> NewPart {
    serde_json::from_value(spec).expect("a part")
}

fn example(kind: PartKind, id: &str) -> NewPart {
    let mut spec = kind.example();
    spec["id"] = id.into();
    part(spec)
}

fn draft(id: &str, text: &str) -> NewPart {
    part(json!({ "id": id, "kind": "draft", "recipient": "Dana Reyes", "text": text }))
}

fn secret(id: &str) -> NewPart {
    part(json!({
        "id": id,
        "kind": "secret",
        "name": "GITHUB_TOKEN",
        "what": "A GitHub token that can open pull requests on the website repository",
        "service": "GitHub",
        "setup_url": "https://github.com/settings/tokens",
        "env": "GITHUB_TOKEN"
    }))
}

fn question(thread: &ThreadId, title: &str, parts: Vec<NewPart>) -> AskRaise {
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
        brief: Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    }
}

fn answer(ask: &Ask, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value, through: "the app".into(), note: String::new(), expect_rev: None })
}

fn set_role(w: &mut World, role: &RoleId, asks_first: Option<AsksFirst>) {
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: role.clone(),
            name: None,
            model: None,
            harness: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: None,
            may_use: None,
            drafts_outward: None,
            asks_first,
            at_once: None,
            compact: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            speed: None,
            source: None,
        }),
    );
}

/// A worker the hub dispatched on an item itself (hub-direct dispatch), in
/// `role`: no Hive thread started it.
fn dispatched(w: &mut World, project: &ProjectId, role: &RoleId, title: &str) -> ThreadId {
    let outcome = w.outcome(project, &format!("Ship {title}"));
    let (item, _) = w.file(w.member(), item_under(&outcome, title));
    let mut create = new_thread(Some(project), title);
    create.role = Some(role.clone());
    create.origin = Some(ThreadOrigin::Hub { why: format!("Dispatched: {item}"), hidden: false, scope: Some(ReactionScope::Item { item }) });
    let thread: ThreadId = made(&w.hub(Command::ThreadCreate(create)).expect("the hub dispatches a worker"));
    assert!(row(w, &thread).origin.is_dispatched_worker());
    thread
}

/// What raising did, asserted for an ask that is the member's. Nothing is
/// told to Hive, no check-in is opened, nothing is queued for any thread
/// of the project, and the ask's `via` is `via`.
fn members_untold(w: &mut World, project: &ProjectId, by: Actor, command: Command, via: Option<&ThreadId>, what: &str) -> Ask {
    let (hidden, waiting) = (hidden_threads(w, project), queued(w, project));
    let applied = w.ok(by, command);
    let told = events_of(&applied.events, EventKind::HiveTold);
    assert!(told.is_empty(), "{what}: Hive was told: {told:?}");
    let ask = raised(&applied);
    assert_eq!((ask.for_hive.as_ref(), ask.via.as_ref()), (None, via), "{what}: the member's, through the Hive that started the asker");
    assert_eq!(hidden_threads(w, project), hidden, "{what}: no check-in opened");
    assert_eq!(queued(w, project), waiting, "{what}: no thread woken");
    ask
}

/// The member's ask: any Hive thread answering it is refused, as it is for
/// the member (in Inbox); the member answers it.
fn member_answers(w: &mut World, ask: &Ask, hive: &ThreadId, what: &str) {
    let refused = w.refused(World::agent(hive), answer(ask, AnswerValue::Yes));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{what}: {refused}");
    assert!(refused.to_string().contains("for the member (in Inbox), not Hive"), "{what}: {refused}");
    w.ok(w.member(), answer(ask, AnswerValue::Yes));
    assert_eq!(w.ask(&ask.id).state, AskState::Answered, "{what}");
}

/// A job Hive may not decide, raised by a worker Hive started or one the
/// hub dispatched: the member's, with no Hive told. This covers bringing
/// files back outside its folder, a kept sandbox, a running sandbox, and
/// a Hive whose approvals ask first.
#[test]
fn a_job_hive_may_not_decide_tells_no_hive() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let p = w.project("Web");
    let hive = w.hive(&p);
    // Careful workers: their own approvals ask before commands, so each
    // sandbox job is asked, never run unasked.
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.asks_first = Some(AsksFirst::Commands);
    });
    let worker = w.thread_in(&p, &careful, "Worker");
    let loose = dispatched(&mut w, &p, &careful, "Loose worker");
    let elsewhere = JobSandbox { pull: Some(JobPull { paths: vec!["out".into()], to: Some("/srv/elsewhere/out".into()) }), ..JobSandbox::default() };
    let kept = JobSandbox { keep: true, ..JobSandbox::default() };
    let running = JobSandbox { sandbox: Some("sb-1".into()), ..JobSandbox::default() };
    for (by, via) in [(&worker, Some(&hive)), (&loose, None)] {
        for (what, sandbox) in [("pull outside its folder", elsewhere.clone()), ("kept", kept.clone()), ("a running sandbox", running.clone())] {
            let what = format!("{what}, by {}", row(&w, by).title);
            let ask = members_untold(&mut w, &p, World::agent(by), in_sandbox(by, sandbox), via, &what);
            member_answers(&mut w, &ask, &hive, &what);
        }
    }

    // Hive's approvals ask first: every job is the member's.
    let hive_role = w.project_role(&p, ProjectRole::Hive);
    set_role(&mut w, &hive_role, Some(AsksFirst::Commands));
    for (by, via) in [(&worker, Some(&hive)), (&loose, None)] {
        let what = format!("Hive asks first, by {}", row(&w, by).title);
        let ask = members_untold(&mut w, &p, World::agent(by), in_sandbox(by, JobSandbox::default()), via, &what);
        member_answers(&mut w, &ask, &hive, &what);
    }
}

/// A job Hive may decide (a new sandbox, destroyed after, its own folder,
/// Hive's approvals asking nothing first) still goes to a check-in, told
/// of it, which says yes.
#[test]
fn a_job_hive_may_decide_still_goes_to_a_check_in() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let p = w.project("Web");
    let hive = w.hive(&p);
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.asks_first = Some(AsksFirst::Commands);
    });
    let worker = w.thread_in(&p, &careful, "Careful");
    let applied = w.ok(World::agent(&worker), in_sandbox(&worker, JobSandbox::default()));
    let ask = raised(&applied);
    let check_in = ask.for_hive.clone().expect("Hive's to decide");
    assert_eq!(ask.via, None);
    assert!(row(&w, &check_in).origin.is_hidden_hub(), "a check-in, never the discussion");
    assert_ne!(check_in, hive);
    let told = events_of(&applied.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].detail["thread"].as_str(), Some(check_in.as_str()));
    // The member does not answer Hive's ask; the check-in does.
    assert!(matches!(w.refused(w.member(), answer(&ask, AnswerValue::Yes)), Rejected::NotAllowed { .. }));
    w.ok(World::agent(&check_in), answer(&ask, AnswerValue::Yes));
    assert_eq!(w.ask(&ask.id).state, AskState::Answered);
}

/// Every other kind of ask only the member answers tells no Hive either:
/// a spend, a secret, another setting, a gate the member set to `ask`, a
/// reader's leave to act, and a draft that goes outside. This holds for a
/// worker Hive started (`via` is that Hive) and for one the hub dispatched
/// (no `via`).
#[test]
fn every_member_only_ask_tells_no_hive() {
    let mut w = World::new();
    let p = w.project("Spring launch");
    let hive = w.hive(&p);
    let press = w.role("Press", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.drafts_outward = true;
    });
    let reader = w.role("Reader", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.reads_only = true;
    });
    let started = w.thread_in(&p, &press, "Started by Hive");
    let loose = dispatched(&mut w, &p, &press, "Dispatched by the hub");
    let started_reader = w.thread_in(&p, &reader, "Reader started by Hive");
    let loose_reader = dispatched(&mut w, &p, &reader, "Reader dispatched by the hub");
    for (by, reads, via) in [(&started, &started_reader, Some(&hive)), (&loose, &loose_reader, None)] {
        let who = row(&w, by).title;
        let spend = members_untold(&mut w, &p, World::agent(by), Command::AskRaise(question(by, "Pay for the print run?", vec![example(PartKind::Spend, "p1")])), via, &format!("a spend, by {who}"));
        let refused = w.refused(World::agent(&hive), answer(&spend, AnswerValue::Yes));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "a spend, by {who}: {refused}");

        let secret = members_untold(&mut w, &p, World::agent(by), Command::AskRaise(question(by, "The deploy token", vec![secret("p1")])), via, &format!("a secret, by {who}"));
        let refused = w.refused(World::agent(&hive), answer(&secret, AnswerValue::Text { text: "Use the deploy key.".into() }));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "a secret, by {who}: {refused}");

        let setting = members_untold(&mut w, &p, World::agent(by), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Everything }), via, &format!("a setting, by {who}"));
        let refused = w.refused(World::agent(&hive), answer(&setting, AnswerValue::Yes));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "a setting, by {who}: {refused}");

        let mut gated = question(by, "May it spend on the print run?", vec![example(PartKind::Text, "p1")]);
        gated.gate = Some("spends".into());
        let gated = members_untold(&mut w, &p, World::agent(by), Command::AskRaise(gated), via, &format!("a gate the member decides, by {who}"));
        let refused = w.refused(World::agent(&hive), answer(&gated, AnswerValue::Text { text: "Yes".into() }));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "a gate, by {who}: {refused}");

        // A reader's leave to act, as the hub raises a harness's approval.
        let leave = Command::AskRaise(question(reads, "Run `rm -rf build`?", vec![example(PartKind::Approve, "p1")]));
        let reader_via = via;
        let what = format!("a reader's leave, by {}", row(&w, reads).title);
        let (hidden, waiting) = (hidden_threads(&w, &p), queued(&w, &p));
        let applied = w.hub(leave).unwrap();
        assert!(events_of(&applied.events, EventKind::HiveTold).is_empty(), "{what}");
        let leave = raised(&applied);
        assert_eq!((leave.for_hive.as_ref(), leave.via.as_ref()), (None, reader_via), "{what}");
        assert_eq!((hidden_threads(&w, &p), queued(&w, &p)), (hidden, waiting), "{what}");
        member_answers(&mut w, &leave, &hive, &what);

        let draft = members_untold(&mut w, &p, World::agent(by), Command::AskRaise(question(by, "To send", vec![draft("p1", &format!("From {who}."))])), via, &format!("a draft, by {who}"));
        let refused = w.refused(World::agent(&hive), answer(&draft, AnswerValue::Yes));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "a draft, by {who}: {refused}");
        w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: draft.id.clone(), note: String::new() }));
    }
}

/// Computer use, set up on the machine by the member alone, tells no Hive.
#[test]
fn computer_use_tells_no_hive() {
    let mut w = World::new();
    let mac: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "01".repeat(32)) })));
    let p = w.project("Supplies");
    let hive = w.hive(&p);
    // A thread that runs on the Mac now: pinned to its place, a turn
    // started there.
    let place = w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(&mac)).expect("the machine's place").id;
    let worker = w.thread(Some(&p), "Orders the parts");
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: worker.clone(), place: Some(place) }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = row(&w, &worker).turn.expect("a turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: worker.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    let cua = part(json!({ "id": "cu", "kind": "computer_use", "what": "Fill in the supplier's order form in Safari" }));
    let ask = members_untold(&mut w, &p, World::agent(&worker), Command::AskRaise(question(&worker, "Turn on computer use", vec![cua])), Some(&hive), "computer use");
    let refused = w.refused(World::agent(&hive), answer(&ask, AnswerValue::Yes));
    assert!(refused.to_string().contains("for the member (in Inbox), not Hive"), "{refused}");
}

/// A question to a member (`to`) by a dispatched worker: no Hive told, no
/// `via`.
#[test]
fn an_ask_to_a_member_by_a_dispatched_worker_tells_no_hive() {
    let mut w = World::new();
    let p = w.project("Web");
    w.hive(&p);
    let workhorse = w.project_role(&p, ProjectRole::Workhorse);
    let loose = dispatched(&mut w, &p, &workhorse, "Loose worker");
    let member = w.member().member().cloned().unwrap();
    let mut to = question(&loose, "Which copy?", vec![example(PartKind::Text, "p1")]);
    to.to = Some(member);
    members_untold(&mut w, &p, World::agent(&loose), Command::AskRaise(to), None, "to a member");
}

/// A kept job, which is the member's, wakes no Hive in any project, and
/// another project's Hive may not answer it. This raises no ask about
/// another project's item: a setting's ask carries no item, so `across`
/// never arises through commands. The cross-project job pre-check
/// (`hive_takes_job` with `across`) is covered in the crate, in
/// `reduce::ask::member_ask_routing_tests`.
#[test]
fn a_kept_job_wakes_no_hive_in_any_project() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let p = w.project("Web");
    w.hive(&p);
    let other = w.project("Elsewhere");
    let theirs = w.hive(&other);
    let worker = w.thread(Some(&p), "Worker");
    let (hidden, waiting) = (hidden_threads(&w, &other), queued(&w, &other));
    let applied = w.ok(World::agent(&worker), in_sandbox(&worker, JobSandbox { keep: true, ..JobSandbox::default() }));
    let ask = raised(&applied);
    assert!(events_of(&applied.events, EventKind::HiveTold).is_empty());
    assert_eq!((hidden_threads(&w, &other), queued(&w, &other)), (hidden, waiting), "the other project's Hive is never woken");
    assert!(matches!(w.refused(World::agent(&theirs), answer(&ask, AnswerValue::Yes)), Rejected::NotAllowed { .. } | Rejected::NotFound { .. }));
}

/// A dispatched worker's draft has no `via`. Its project's Hive still folds
/// it into one message, as it may change the ask. A worker, another
/// project's Hive, and the Hive once the asker is moved behind a sealed
/// wall may not.
#[test]
fn a_projects_hive_folds_a_dispatched_workers_drafts_but_not_across_a_wall() {
    let mut w = World::new();
    let p = w.project("Spring launch");
    let hive = w.hive(&p);
    // A workspace role, so the asker may move to another project.
    let press = w.role("press", |r| r.drafts_outward = true);
    let loose = dispatched(&mut w, &p, &press, "The announcement");
    let other_worker = dispatched(&mut w, &p, &press, "The invoice");
    let other = w.project("The office move");
    let theirs = w.hive(&other);
    let ask = members_untold(&mut w, &p, World::agent(&loose), Command::AskRaise(question(&loose, "To send", vec![draft("p1", "The launch is on the 4th.")])), None, "a dispatched worker's draft");
    let combine = |text: &str| Command::AskCombine(AskCombine { retention_sources: Default::default(), ask: ask.id.clone(), text: text.into() });

    w.ok(World::agent(&hive), combine("Dana: the launch is on the 4th."));
    assert_eq!(w.ask(&ask.id).combined.as_deref(), Some("Dana: the launch is on the 4th."));
    assert!(matches!(w.refused(World::agent(&other_worker), combine("Mine")), Rejected::NotAllowed { .. }), "a worker never folds it");
    assert!(matches!(w.refused(World::agent(&loose), combine("Mine")), Rejected::NotAllowed { .. }), "nor does the asker");
    let refused = w.refused(World::agent(&theirs), combine("Theirs"));
    assert!(matches!(refused, Rejected::NotAllowed { .. } | Rejected::NotFound { .. }), "{refused}");

    // The asker moved into a sealed project: its old project's Hive no
    // longer sees its work, so it never writes the message.
    let vault = w.project("Client books");
    let compartment: CompartmentId = made(&w.ok(w.member(), serde_json::from_value(json!({ "name": "compartment.create", "args": { "name": "Client", "sealed": true } })).unwrap()));
    w.ok(w.member(), serde_json::from_value(json!({ "name": "project.set_compartment", "args": { "project": vault, "compartment": compartment } })).unwrap());
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: loose.clone(), project: Some(vault.clone()) }));
    let refused = w.refused(World::agent(&hive), combine("Across the wall"));
    assert!(matches!(refused, Rejected::NotAllowed { .. } | Rejected::NotFound { .. }), "{refused}");
    assert_eq!(w.ask(&ask.id).combined.as_deref(), Some("Dana: the launch is on the 4th."), "nothing written across the wall");
    // The member still writes it.
    w.ok(w.member(), combine("Hi Dana: the 4th."));
}
