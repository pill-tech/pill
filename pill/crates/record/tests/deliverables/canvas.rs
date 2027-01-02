//! Slice F2's record side: a message that carries comments, references and
//! view events (`thread.send_attached`); commands run for a thread (`job.*`,
//! the hub's `hub.job_state`); and how Play reads aloud
//! (`workspace.set_read_aloud`).
//!
//! Run with `cargo test -p pill-record --test deliverables canvas::`.

use crate::common;

use common::*;
use pill_proto::attach::{Anchor, DiffSide, Note as Comment, RefKind, Reference, SendAttached, Shape, ViewEvent, NOTES_MOST};
use pill_proto::command::*;
use pill_proto::*;

fn thread(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn job(w: &World, id: &str) -> Job {
    w.store.find::<Job>(id).unwrap().unwrap()
}

fn last_text(w: &World, id: &ThreadId) -> String {
    thread(w, id).queued.last().map(|m| m.text.clone()).unwrap_or_default()
}

fn diff_note(line: u32, text: &str) -> Comment {
    Comment {
        anchor: Anchor::Diff { path: "src/app.ts".into(), line, end_line: None, side: DiffSide::New, quote: Some("let x = 1;".into()) },
        text: text.into(),
        voice: false,
    }
}

fn attached(to: &ThreadId) -> SendAttached {
    SendAttached { thread: to.clone(), text: String::new(), notes: Vec::new(), refs: Vec::new(), events: Vec::new(), steer: false, mentions: Vec::new(), attachments: Vec::new(), files: Vec::new(), stored: Vec::new(), promoted_files: Vec::new(), execution_target: None, draft: None }
}

#[test]
fn a_message_carries_its_comments_and_references_as_words_and_a_block() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let plans = w.discussion(&launch, "Launch plans");
    let to = w.thread(None, "");
    let mut a = attached(&to);
    a.notes = vec![
        diff_note(12, "This should be a const"),
        Comment { anchor: Anchor::Image { name: "shots/home.png".into(), shape: Some(Shape::Box { x: 0.1, y: 0.2, w: 0.3, h: 0.25 }) }, text: "Too much space here".into(), voice: true },
    ];
    a.refs = vec![Reference { kind: RefKind::Thread, id: plans.to_string() }, Reference { kind: RefKind::Project, id: launch.to_string() }];
    w.ok(w.member(), Command::ThreadSendAttached(a));
    let text = last_text(&w, &to);
    assert!(text.contains("Attached:\n"), "{text}");
    assert!(text.contains("src/app.ts, line 12"), "{text}");
    assert!(text.contains("Launch plans"), "{text}");
    assert!(text.contains("Spring launch"), "{text}");
    assert!(text.trim_end().ends_with("```"), "{text}");
    let block = text.split("```pill-attached\n").nth(1).unwrap().trim_end().trim_end_matches("```");
    let json: serde_json::Value = serde_json::from_str(block).unwrap();
    assert_eq!(json["v"], 1);
    assert_eq!(json["notes"].as_array().unwrap().len(), 2);
    assert_eq!(json["notes"][1]["voice"], true);
    let refs = json["refs"].as_array().unwrap();
    assert_eq!(refs[0]["kind"], "discussion");
    assert_eq!(refs[0]["title"], "Launch plans");
    assert_eq!(refs[0]["project_name"], "Spring launch");
    assert!(refs[0]["read_with"].as_array().unwrap().iter().any(|r| r == "recall_read"));
    assert_eq!(refs[1]["kind"], "project");
    // No words of its own: the thread is named from what it carries.
    assert_eq!(thread(&w, &to).title, "About Launch plans");
}

#[test]
fn words_with_a_backtick_fence_cannot_end_the_block() {
    let mut w = World::new();
    let to = w.thread(None, "Review");
    let mut a = attached(&to);
    a.text = "Look at this".into();
    a.notes = vec![diff_note(3, "Ends with ``` and more")];
    w.ok(w.member(), Command::ThreadSendAttached(a));
    let text = last_text(&w, &to);
    assert!(text.starts_with("Look at this"), "{text}");
    // The fence appears once to open and once to close, never in the words.
    assert_eq!(text.matches("```").count(), 2, "{text}");
    assert_eq!(text.matches("```pill-attached").count(), 1);
    let block = text.split("```pill-attached\n").nth(1).unwrap();
    assert!(!block.trim_end().trim_end_matches("```").contains("```"));
}

#[test]
fn what_a_message_carries_is_checked() {
    let mut w = World::new();
    let to = w.thread(None, "Review");
    // A comment that says nothing.
    let mut a = attached(&to);
    a.notes = vec![diff_note(1, "   ")];
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(a)), Rejected::Invalid { .. }));
    // A box past the edge.
    let mut a = attached(&to);
    a.notes = vec![Comment { anchor: Anchor::Image { name: "a.png".into(), shape: Some(Shape::Box { x: 0.8, y: 0.0, w: 0.5, h: 0.1 }) }, text: "here".into(), voice: false }];
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(a)), Rejected::Invalid { .. }));
    // A check needs no words of its own: its own text is what it says.
    let mut a = attached(&to);
    a.notes = vec![Comment { anchor: Anchor::Check { path: "src/a.rs".into(), line: 4, kind: "check".into(), text: "clippy: unused".into(), by: None, link: None }, text: String::new(), voice: false }];
    w.ok(w.member(), Command::ThreadSendAttached(a));
    assert!(last_text(&w, &to).contains("clippy: unused"));
    // Nothing at all.
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(attached(&to))), Rejected::Invalid { .. }));
    // A thread is not a reference of its own.
    let mut a = attached(&to);
    a.refs = vec![Reference { kind: RefKind::Thread, id: to.to_string() }];
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(a)), Rejected::Invalid { .. }));
    // A reference to nothing is nothing.
    let mut a = attached(&to);
    a.refs = vec![Reference { kind: RefKind::Thread, id: "th_01JZZZZZZZZZZZZZZZZZZZZZZZ".into() }];
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(a)), Rejected::NotFound { .. } | Rejected::Invalid { .. }));
    // Too many comments.
    let mut a = attached(&to);
    a.notes = (0..=NOTES_MOST as u32).map(|n| diff_note(n + 1, "x")).collect();
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(a)), Rejected::Invalid { .. }));
}

#[test]
fn a_reference_never_crosses_a_sealed_compartment() {
    let mut w = World::new();
    let ours = w.project("Daybreak");
    let theirs = w.project("Other client");
    let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Other client".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: theirs.clone(), compartment: Some(sealed) }));
    let here = w.discussion(&ours, "Plans");
    let there = w.discussion(&theirs, "Their plans");
    // Into a discussion of ours, a reference to theirs is as if it were not there.
    let mut a = attached(&here);
    a.refs = vec![Reference { kind: RefKind::Thread, id: there.to_string() }];
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(a)), Rejected::NotFound { .. }));
    let mut a = attached(&here);
    a.refs = vec![Reference { kind: RefKind::Project, id: theirs.to_string() }];
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(a)), Rejected::NotFound { .. }));
    // And theirs is not told of ours.
    let mut a = attached(&there);
    a.refs = vec![Reference { kind: RefKind::Thread, id: here.to_string() }];
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(a)), Rejected::NotFound { .. }));
    // Inside one side it goes.
    let other_here = w.discussion(&ours, "Copy");
    let mut a = attached(&here);
    a.refs = vec![Reference { kind: RefKind::Thread, id: other_here.to_string() }];
    w.ok(w.member(), Command::ThreadSendAttached(a));
}

#[test]
fn a_view_event_goes_as_a_message() {
    let mut w = World::new();
    let to = w.thread(None, "Pricing");
    let mut a = attached(&to);
    a.events = vec![ViewEvent { view: "tiers".into(), event: "chose".into(), data: serde_json::json!({ "tier": "team" }) }];
    w.ok(w.member(), Command::ThreadSendAttached(a));
    let text = last_text(&w, &to);
    assert!(text.contains("tiers"), "{text}");
    assert!(text.contains("chose"), "{text}");
    let mut a = attached(&to);
    a.events = vec![ViewEvent { view: "tiers".into(), event: "no spaces allowed".into(), data: serde_json::Value::Null }];
    assert!(matches!(w.refused(w.member(), Command::ThreadSendAttached(a)), Rejected::Invalid { .. }));
}

#[test]
fn the_member_runs_a_command_at_once_and_a_thread_asks_him_first() {
    let mut w = World::new();
    let t = w.thread(None, "Build");
    let start = |command: &str| Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: t.clone(), command: command.into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false });
    let applied = w.ok(w.member(), start("cargo test"));
    let Output::Created { row } = &applied.output else { panic!("{:?}", applied.output) };
    let id = row.id.clone();
    assert_eq!(events_of(&applied.events, EventKind::JobAsked).len(), 1);
    let j = job(&w, &id);
    assert_eq!(j.state, JobState::Queued);
    assert_eq!(j.command, "cargo test");
    assert_eq!(j.thread, t);
    assert!(matches!(j.by, Some(Actor::Member { .. })));

    // A thread's call raises an ask with the command; nothing runs yet.
    let before = w.store.all::<Job>().unwrap().len();
    let asked = w.ok(World::agent(&t), start("rm -rf build"));
    assert!(matches!(asked.output, Output::Raised { .. }), "{:?}", asked.output);
    assert_eq!(w.store.all::<Job>().unwrap().len(), before);

    // An empty command is refused.
    assert!(matches!(w.refused(w.member(), start("   ")), Rejected::Invalid { .. }));
}

#[test]
fn the_hub_says_how_a_job_stands_and_an_ended_one_stays_ended() {
    let mut w = World::new();
    let t = w.thread(None, "Build");
    let id: String = match w.ok(w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: t.clone(), command: "ls".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })).output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    let jid = JobId::parse(&id).unwrap();
    let set = |state: JobState, exit_code: Option<i32>| Command::HubJobState(JobStateSet { job: jid.clone(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false });
    let ran = w.hub(set(JobState::Running, None)).unwrap();
    assert_eq!(events_of(&ran.events, EventKind::JobStarted).len(), 1);
    assert_eq!(job(&w, &id).state, JobState::Running);
    assert!(job(&w, &id).started.is_some());
    let done = w.hub(set(JobState::Done, Some(0))).unwrap();
    assert_eq!(events_of(&done.events, EventKind::JobEnded).len(), 1);
    let j = job(&w, &id);
    assert_eq!(j.state, JobState::Done);
    assert_eq!(j.exit_code, Some(0));
    assert!(j.ended.is_some());
    // Late word of the job does not bring it back.
    w.hub(set(JobState::Running, None)).unwrap();
    assert_eq!(job(&w, &id).state, JobState::Done);
    // Only the hub says it: the member cannot.
    assert!(w.send(w.member(), set(JobState::Failed, Some(1))).is_err());
}

#[test]
fn a_queued_job_stops_at_once() {
    let mut w = World::new();
    let t = w.thread(None, "Build");
    let id = match w.ok(w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: t.clone(), command: "sleep 100".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })).output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    w.ok(w.member(), Command::JobStop(OnJob { job: JobId::parse(&id).unwrap() }));
    assert_eq!(job(&w, &id).state, JobState::Stopped);
}

/// A thread that runs in an Isolated VM never has a command run on its
/// machine: neither the member's Play nor a thread's ask is taken, and no
/// ask is raised.
#[test]
fn a_thread_in_an_isolated_vm_never_runs_a_job_on_its_machine() {
    let mut w = World::new();
    let mac: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "01".repeat(32)) })));
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report })).unwrap();
    let t = w.thread(None, "Sandboxed");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(format!("vm:{mac}").parse().unwrap()), continue_with: None }));
    let start = || Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: t.clone(), command: "ls".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false });
    let before = w.store.all::<Job>().unwrap().len();
    match w.refused(w.member(), start()) {
        Rejected::NotAllowed { reason } => assert_eq!(reason, "Commands for this thread run only in its Isolated VM"),
        other => panic!("{other:?}"),
    }
    // A thread's call is refused too, and the member is not asked.
    let asks = w.store.all::<Ask>().unwrap().len();
    assert!(matches!(w.refused(World::agent(&t), start()), Rejected::NotAllowed { .. }));
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks);
    assert_eq!(w.store.all::<Job>().unwrap().len(), before);
    // Inherited from its project as well.
    let p = w.project("Locked down");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: p.clone(), target: Some(format!("vm:{mac}").parse().unwrap()) }));
    let d = w.discussion(&p, "In the VM");
    assert!(matches!(w.refused(w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: d, command: "ls".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })), Rejected::NotAllowed { .. }));
    // On its machine again, it runs.
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(format!("node:{mac}").parse().unwrap()), continue_with: None }));
    w.ok(w.member(), start());
}

/// A thread's job is checked before the member is asked: an empty, long or
/// NUL command, or one for a thread it does not answer for (as if there
/// were none), raises nothing.
#[test]
fn a_threads_job_is_checked_before_the_member_is_asked() {
    let mut w = World::new();
    let t = w.thread(None, "Build");
    let other = w.thread(None, "Someone else's");
    let asks = w.store.all::<Ask>().unwrap().len();
    let start = |thread: &ThreadId, command: String| Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command, place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false });
    assert!(matches!(w.refused(World::agent(&t), start(&t, "  ".into())), Rejected::Invalid { .. }));
    // One past the ceiling `job_start`'s schema says (`maxLength`).
    let most = pill_proto::command::JOB_COMMAND_MOST;
    assert!(matches!(w.refused(World::agent(&t), start(&t, "x".repeat(most + 1))), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(World::agent(&t), start(&t, "echo a\0b".into())), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(World::agent(&t), start(&other, "ls".into())), Rejected::NotFound { .. }));
    let nowhere = ThreadId::parse("thr_01JD0000000000000000000099").unwrap();
    assert!(matches!(w.refused(World::agent(&t), start(&nowhere, "ls".into())), Rejected::NotFound { .. }));
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "no ask was raised");
    // Its own, well formed, is asked, at the ceiling too.
    assert!(matches!(w.ok(World::agent(&t), start(&t, "ls".into())).output, Output::Raised { .. }));
    assert!(matches!(w.ok(World::agent(&t), start(&t, "x".repeat(most))).output, Output::Raised { .. }));
}

/// B116: the ceiling on a command counts characters, not bytes: one of
/// multi-byte characters (`é` is two bytes in UTF-8) is taken at the
/// ceiling and refused one past it. What is counted is the command trimmed,
/// so whitespace around one at the ceiling does not tip it over. The
/// refusal says the remedy in `job_start`'s schema's words, for a harness
/// that drops a field's description.
#[test]
fn a_commands_ceiling_counts_characters_of_the_trimmed_command() {
    let mut w = World::new();
    let t = w.thread(None, "Build");
    let start = |command: String| Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: t.clone(), command, place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false });
    let most = pill_proto::command::JOB_COMMAND_MOST;
    let wide = "é".repeat(most);
    assert_eq!(wide.len(), 2 * most, "more bytes than the ceiling");
    assert!(matches!(w.ok(World::agent(&t), start(wide)).output, Output::Raised { .. }));
    let Rejected::Invalid { reason } = w.refused(World::agent(&t), start("é".repeat(most + 1))) else { panic!("one past the ceiling is invalid") };
    assert_eq!(reason, "A command is at most 8,000 characters; put a longer script in a file the command runs");
    // Padded past the ceiling, but at it once trimmed.
    assert!(matches!(w.ok(World::agent(&t), start(format!("  \n{}\t ", "x".repeat(most)))).output, Output::Raised { .. }));
    assert!(matches!(w.refused(World::agent(&t), start(format!("  {}  ", "x".repeat(most + 1)))), Rejected::Invalid { .. }));
}

fn heavy_provider(w: &mut World) -> SandboxProviderId {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone()
}

fn in_sandbox(thread: &ThreadId, command: &str, sandbox: JobSandbox) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: command.into(), place: None, sandbox: Some(sandbox), notify_on_end: None, node: None, folder: None, if_allowed: false })
}

/// A heavy job a thread sends to a sandbox runs on no machine of the
/// member's: with approvals that ask nothing first (the default), it runs
/// at once, as the thread's; asking before commands, it is asked. A job on
/// the thread's machine is asked of the member either way.
#[test]
fn a_threads_sandbox_job_is_asked_only_as_its_approvals_ask_before_commands() {
    let mut w = World::new();
    let provider = heavy_provider(&mut w);
    let t = w.thread(None, "Build");
    let applied = w.ok(World::agent(&t), in_sandbox(&t, "cargo test --locked", JobSandbox::default()));
    let Output::Created { row } = &applied.output else { panic!("{:?}", applied.output) };
    let j = job(&w, &row.id);
    assert_eq!((j.state, j.command.as_str()), (JobState::Queued, "cargo test --locked"));
    assert_eq!(j.sandbox, Some(JobSandbox::default()));
    assert!(matches!(j.by, Some(Actor::Thread { .. })), "kept as the thread's: {:?}", j.by);
    // On its machine, the member is still asked.
    let plain = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: t.clone(), command: "ls".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false });
    assert!(matches!(w.ok(World::agent(&t), plain).output, Output::Raised { .. }));
    // Approvals that ask before commands: the sandbox job is asked too.
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    let named = JobSandbox { provider: Some(provider), keep: true, ..JobSandbox::default() };
    assert!(matches!(w.ok(World::agent(&t), in_sandbox(&t, "cargo build", named)).output, Output::Raised { .. }));
}

fn outcome(applied: &Applied) -> &'static str {
    match &applied.output {
        Output::Created { .. } => "ran",
        Output::Raised { .. } => "asked",
        other => panic!("{other:?}"),
    }
}

/// A thread's sandbox job runs unasked only when it does no more than the
/// thread could do itself: its own job, a sandbox of its own that is
/// destroyed once it ends, a folder it may send (B98: any a task may name,
/// as it reads any file on any node), a thread that does not only read,
/// and approvals that ask nothing. Anything else is asked; a folder no
/// task names is refused, never asked.
#[test]
fn a_sandbox_job_runs_unasked_only_for_a_folder_it_may_send_and_a_new_sandbox() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let mut create = new_thread(None, "Build");
    create.folder = Some("/srv/work/app".into());
    create.paths = vec!["/srv/data".into()];
    let t: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let folder = |f: &str| JobSandbox { folder: Some(f.into()), ..JobSandbox::default() };
    for (sandbox, want) in [
        (JobSandbox::default(), "ran"),
        (folder("/srv/work/app"), "ran"),
        (folder("/srv/work/app/crates/hub"), "ran"),
        (folder("/srv/data/fixtures"), "ran"),
        // Outside its folder and its task's paths: a repo or a worktree it
        // reads all the same, sent unasked.
        (folder("/srv/work/application"), "ran"),
        (folder("/srv/other"), "ran"),
        (folder("/Volumes/External/pill-wt-b98-agent-paths"), "ran"),
        (folder("~/work/app"), "ran"),
        (folder("~/.config/nvim"), "ran"),
        (folder("/srv/work/app/library"), "ran"),
        (folder("/srv/work/app/Library/Application Support"), "ran"),
        // A folder that holds a login named in several parts: the pack
        // leaves out secrets by their names inside the folder sent, so
        // `auth.json` in `~/.codex` would go. Asked.
        (folder("~/.codex"), "asked"),
        (folder("~/.claude"), "asked"),
        (folder("~/.gemini"), "asked"),
        (folder("~/.config"), "asked"),
        (folder("/Users/ana/.config"), "asked"),
        (folder("~/.local"), "asked"),
        (folder("~/.local/share"), "asked"),
        (folder("~/.local/share/opencode"), "asked"),
        (folder("/Users/ana/Library/Application Support"), "asked"),
        (folder("~/Library/Application Support"), "asked"),
        (JobSandbox { sandbox: Some("sb-someone-elses".into()), ..JobSandbox::default() }, "asked"),
        (JobSandbox { upload: false, sandbox: Some("sb-1".into()), ..JobSandbox::default() }, "asked"),
        // Kept, a sandbox runs on until someone destroys it.
        (JobSandbox { keep: true, ..JobSandbox::default() }, "asked"),
        (JobSandbox { keep: true, upload: false, ..JobSandbox::default() }, "asked"),
    ] {
        let applied = w.ok(World::agent(&t), in_sandbox(&t, "make test", sandbox.clone()));
        assert_eq!(outcome(&applied), want, "{sandbox:?}");
    }
    // What no task names is refused, never asked nor run: a whole machine,
    // home or system folder, a folder of keys, Pill's own state, another
    // thread's folder there; and a whole volume, whose pack could fill the
    // machine's disk and is refused whoever gave it.
    let asks = w.store.all::<Ask>().unwrap().len();
    let jobs = w.store.all::<Job>().unwrap().len();
    for refused in ["/", "~", "/srv", "/Users/ana", "~/.ssh", "~/.aws", "/srv/work/app/.ssh", "~/.pill", "~/.pill/hub", "~/.pill/node/threads/thr_01JD0000000000000000000002", "/Volumes/External", "/volumes/external/", "/System/Volumes/Data", "/System/Volumes", "~/Library", "/Users/ana/Library"] {
        let why = w.refused(World::agent(&t), in_sandbox(&t, "make test", folder(refused)));
        assert!(matches!(why, Rejected::Invalid { .. }), "{refused}: {why:?}");
    }
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "nothing refused was asked");
    assert_eq!(w.store.all::<Job>().unwrap().len(), jobs, "nothing refused ran");
}

/// The paths of an item a thread claims are its own to send; claiming
/// gives the thread the item's paths to keep (`task_reaches`), so they stay
/// its own once the item is closed, as they stay its to read. A thread of
/// the owner's sends the paths of an item it does not claim too (B98): any
/// folder a task may name is one it reads.
#[test]
fn a_sandbox_job_may_send_the_paths_of_the_items_its_thread_claims() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let p = w.project("Web");
    let o = w.outcome(&p, "Ship");
    let t = w.thread(Some(&p), "Build");
    let other = w.thread(Some(&p), "Other");
    let file = |w: &mut World, title: &str, path: &str| -> ItemId {
        match w.ok(w.member(), Command::ItemFile(ItemFile { paths: vec![path.into()], ..item_under(&o, title) })).output {
            Output::Filed { item, .. } => item,
            other => panic!("{other:?}"),
        }
    };
    let mine = file(&mut w, "Mine", "/srv/claimed");
    let theirs = file(&mut w, "Theirs", "/srv/theirs");
    let done = file(&mut w, "Done", "/srv/done");
    file(&mut w, "Nobody's", "/srv/unclaimed");
    w.claim(&t, &mine, 600_000).unwrap();
    w.claim(&other, &theirs, 600_000).unwrap();
    // Claimed, then closed: no longer owed, but its paths were given to
    // the thread when it claimed it, and are still its own.
    w.claim(&t, &done, 600_000).unwrap();
    w.close(&done, "shipped");
    let paths = thread(&w, &t).paths;
    assert!(paths.contains(&"/srv/done".to_owned()), "{paths:?}");
    let folder = |f: &str| JobSandbox { folder: Some(f.into()), ..JobSandbox::default() };
    for (sandbox, want) in [(folder("/srv/claimed/app"), "ran"), (folder("/srv/theirs"), "ran"), (folder("/srv/unclaimed"), "ran"), (folder("/srv/done"), "ran")] {
        let applied = w.ok(World::agent(&t), in_sandbox(&t, "make test", sandbox.clone()));
        assert_eq!(outcome(&applied), want, "{sandbox:?}");
    }
}

/// A job for another thread, even one the caller answers for, is asked: it
/// would send that thread's folder, on its machine. Its project's Hive,
/// which decides the jobs of the threads under it, runs one in a new
/// sandbox unasked.
#[test]
fn a_sandbox_job_for_another_thread_is_asked_unless_by_its_hive() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let p = w.project("Web");
    let worker = w.thread(Some(&p), "Worker");
    let hive = w.hive(&p);
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&worker, "make", JobSandbox::default()))), "ran");
    assert_eq!(outcome(&w.ok(World::agent(&worker), in_sandbox(&worker, "make", JobSandbox::default()))), "ran");
    // A worker's job for another thread it answers for is still asked.
    let mut under = new_thread(Some(&p), "Under");
    under.role = Some(w.project_role(&p, ProjectRole::Workhorse));
    let under: ThreadId = made(&w.ok(World::agent(&worker), Command::ThreadCreate(under)));
    assert_eq!(outcome(&w.ok(World::agent(&worker), in_sandbox(&under, "make", JobSandbox::default()))), "asked");
}

/// A thread whose role only reads runs unasked only a throwaway sandbox
/// job of its own (a new sandbox destroyed once it ends, sending a folder
/// it may send, nothing pulled back, no secret); one it keeps is asked.
#[test]
fn a_sandbox_job_of_a_thread_that_only_reads_is_asked_unless_a_throwaway() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let p = w.project("Web");
    let reader = w.role("Reader", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.reads_only = true;
    });
    let t = w.thread_in(&p, &reader, "Reads");
    assert_eq!(outcome(&w.ok(World::agent(&t), in_sandbox(&t, "make", JobSandbox::default()))), "ran");
    let wider = JobSandbox { folder: Some("/srv/other".into()), ..JobSandbox::default() };
    assert_eq!(outcome(&w.ok(World::agent(&t), in_sandbox(&t, "make", wider))), "ran");
    let kept = JobSandbox { keep: true, ..JobSandbox::default() };
    assert_eq!(outcome(&w.ok(World::agent(&t), in_sandbox(&t, "make", kept))), "asked");
}

/// A role's own approvals win over the workspace's, either way.
#[test]
fn a_roles_own_approvals_decide_a_sandbox_job_over_the_workspaces() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let p = w.project("Web");
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.asks_first = Some(AsksFirst::Commands);
    });
    let bold = w.role("Bold", |r| {
        r.scope = Scope::Project { project: p.clone() };
        r.asks_first = Some(AsksFirst::Nothing);
    });
    let (c, b) = (w.thread_in(&p, &careful, "Careful"), w.thread_in(&p, &bold, "Bold"));
    let wider = || JobSandbox { folder: Some("/srv/other".into()), ..JobSandbox::default() };
    assert_eq!(outcome(&w.ok(World::agent(&c), in_sandbox(&c, "make", JobSandbox::default()))), "asked");
    // A folder it may send is no reason to skip the ask (B98).
    assert_eq!(outcome(&w.ok(World::agent(&c), in_sandbox(&c, "make", wider()))), "asked");
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Everything }));
    assert_eq!(outcome(&w.ok(World::agent(&b), in_sandbox(&b, "make", JobSandbox::default()))), "ran");
    assert_eq!(outcome(&w.ok(World::agent(&b), in_sandbox(&b, "make", wider()))), "ran");
}

/// The member is asked of a sandbox job in words: the command, where it
/// runs, what it sends, what becomes of the sandbox, and how long it may
/// run.
#[test]
fn a_sandbox_jobs_ask_says_where_it_runs_and_what_it_sends() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let t = w.thread(None, "Build");
    let asked = JobSandbox { folder: Some("/srv/other".into()), keep: true, timeout_s: Some(90), ..JobSandbox::default() };
    assert_eq!(outcome(&w.ok(World::agent(&t), in_sandbox(&t, "cargo test", asked))), "asked");
    let named = JobSandbox { sandbox: Some("sb-7".into()), upload: false, ..JobSandbox::default() };
    assert_eq!(outcome(&w.ok(World::agent(&t), in_sandbox(&t, "cargo build", named))), "asked");
    let mut asks: Vec<Ask> = w.store.all::<Ask>().unwrap();
    asks.sort_by_key(|a| a.created_rev);
    let words = |ask: &Ask| match &ask.parts[0].spec {
        PartSpec::Change { after, .. } => (ask.title.clone(), after.clone()),
        other => panic!("{other:?}"),
    };
    let (title, after) = words(&asks[asks.len() - 2]);
    assert_eq!(title, "Run a command for Build in a sandbox");
    assert_eq!(after, "cargo test\nRuns in a new boat.dev sandbox\nSends /srv/other\nKeeps the sandbox afterwards: it runs until it is destroyed, unless its provider ends it\nStops after 2 minutes");
    let (_, after) = words(&asks[asks.len() - 1]);
    assert_eq!(after, "cargo build\nRuns in the boat.dev sandbox sb-7, already running\nSends no folder\nStops after 60 minutes");
}

/// With more than one provider taking heavy jobs, the ask names each in the
/// order a new sandbox's job fails over to them; a job pinned to a provider
/// or run in a sandbox already running names that one alone.
#[test]
fn a_sandbox_jobs_ask_names_the_providers_it_may_fail_over_to_in_order() {
    let mut w = World::new();
    let boat = heavy_provider(&mut w);
    let t = w.thread(None, "Build");
    let kept = JobSandbox { keep: true, upload: false, ..JobSandbox::default() };
    let words = |w: &World| {
        let mut asks: Vec<Ask> = w.store.all::<Ask>().unwrap();
        asks.sort_by_key(|a| a.created_rev);
        match &asks.last().unwrap().parts[0].spec {
            PartSpec::Change { after, .. } => after.lines().nth(1).unwrap().to_owned(),
            other => panic!("{other:?}"),
        }
    };
    // One provider: that one, as ever.
    assert_eq!(outcome(&w.ok(World::agent(&t), in_sandbox(&t, "make", kept.clone()))), "asked");
    assert_eq!(words(&w), "Runs in a new boat.dev sandbox");
    // Two more take heavy jobs, one does not: each that does, in order.
    let attach = |program: &str, name: &str, heavy: bool| {
        let checked = PluginChecked::Sandbox { program: program.into(), name: name.into(), fields: SandboxFields::default(), capabilities: Default::default(), setup_url: None, tier: None };
        Command::PluginAttach(PluginAttach { kind: PluginAttachKind::Sandbox, path: format!("/opt/plugins/{name}"), name: None, credential: None, key: None, use_for_heavy_jobs: heavy, checked: Some(checked) })
    };
    w.ok(w.member(), attach("/opt/plugins/lab/bin/lab", "Lab", true));
    w.ok(w.member(), attach("/opt/plugins/spare/bin/spare", "Spare", false));
    w.ok(w.member(), attach("/opt/plugins/fly/bin/fly", "Fly", true));
    assert_eq!(outcome(&w.ok(World::agent(&t), in_sandbox(&t, "make", kept.clone()))), "asked");
    assert_eq!(words(&w), "Runs in a new boat.dev sandbox (or Lab, Fly if unavailable)");
    // Pinned to a provider: that one alone.
    let pinned = JobSandbox { provider: Some(boat.clone()), ..kept.clone() };
    assert_eq!(outcome(&w.ok(World::agent(&t), in_sandbox(&t, "make", pinned))), "asked");
    assert_eq!(words(&w), "Runs in a new boat.dev sandbox");
    // In a sandbox already running: the provider it is said to be on, alone.
    let named = JobSandbox { provider: Some(boat), sandbox: Some("sb-9".into()), upload: false, ..JobSandbox::default() };
    assert_eq!(outcome(&w.ok(World::agent(&t), in_sandbox(&t, "make", named))), "asked");
    assert_eq!(words(&w), "Runs in the boat.dev sandbox sb-9, already running");
}

/// Slice 1 P2-2 (P2-1): a sandbox provider whose reach leaves a thread's
/// work out is never named in the ask of its job (the hub never runs it
/// there); pinned to one, or with none in reach, the job is refused as it
/// is asked, by the id asked, and never asked of the member.
#[test]
fn a_sandbox_jobs_ask_names_only_providers_in_reach_and_one_out_of_reach_is_refused_unasked() {
    let mut w = World::new();
    let boat = heavy_provider(&mut w);
    let checked = PluginChecked::Sandbox { program: "/opt/plugins/lab/bin/lab".into(), name: "Lab".into(), fields: SandboxFields::default(), capabilities: Default::default(), setup_url: None, tier: None };
    w.ok(w.member(), Command::PluginAttach(PluginAttach { kind: PluginAttachKind::Sandbox, path: "/opt/plugins/Lab".into(), name: None, credential: None, key: None, use_for_heavy_jobs: true, checked: Some(checked) }));
    let lab = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == "Lab").unwrap().id;
    let (web, ops) = (w.project("Web"), w.project("Ops"));
    let only = |provider: &SandboxProviderId, project: &ProjectId| {
        Command::ReachSet(ReachSet {
            target: ReachTarget::SandboxProvider { provider: provider.clone() },
            reach: Some(Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, ..Reach::nowhere() }),
            force: true,
            inherit: false,
        })
    };
    w.ok(w.member(), only(&lab, &ops));
    let (in_web, in_ops) = (w.thread(Some(&web), "Web build"), w.thread(Some(&ops), "Ops build"));
    let kept = JobSandbox { keep: true, upload: false, ..JobSandbox::default() };
    let words = |w: &World| {
        let mut asks: Vec<Ask> = w.store.all::<Ask>().unwrap();
        asks.sort_by_key(|a| a.created_rev);
        match &asks.last().unwrap().parts[0].spec {
            PartSpec::Change { after, .. } => after.lines().nth(1).unwrap().to_owned(),
            other => panic!("{other:?}"),
        }
    };
    // In reach of both: each, in order. Lab leaves Web out: never named.
    assert_eq!(outcome(&w.ok(World::agent(&in_ops), in_sandbox(&in_ops, "make", kept.clone()))), "asked");
    assert_eq!(words(&w), "Runs in a new boat.dev sandbox (or Lab if unavailable)");
    assert_eq!(outcome(&w.ok(World::agent(&in_web), in_sandbox(&in_web, "make", kept.clone()))), "asked");
    assert_eq!(words(&w), "Runs in a new boat.dev sandbox");
    let asks = w.store.all::<Ask>().unwrap().len();
    // Pinned to Lab from Web: refused as asked, by its id, never asked.
    let pinned = JobSandbox { provider: Some(lab.clone()), ..kept.clone() };
    let why = format!("{:?}", w.refused(World::agent(&in_web), in_sandbox(&in_web, "make", pinned.clone())));
    assert!(why.contains(&pill_proto::sandbox_jobs::provider_not_in_reach(&lab)) && !why.contains("Lab"), "{why}");
    // The member's own start is held to the thread's reach too.
    let why = format!("{:?}", w.refused(w.member(), in_sandbox(&in_web, "make", pinned)));
    assert!(why.contains(&pill_proto::sandbox_jobs::provider_not_in_reach(&lab)), "{why}");
    // Both narrowed to Ops: none reaches Web, refused as asked.
    w.ok(w.member(), only(&boat, &ops));
    let why = format!("{:?}", w.refused(World::agent(&in_web), in_sandbox(&in_web, "make", kept.clone())));
    assert!(why.contains(pill_proto::sandbox_jobs::NO_HEAVY_PROVIDER_REACHES), "{why}");
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "nothing asked of the member for any of them");
    // Ops is still reached by both.
    assert_eq!(outcome(&w.ok(World::agent(&in_ops), in_sandbox(&in_ops, "make", kept))), "asked");
    assert_eq!(words(&w), "Runs in a new boat.dev sandbox (or Lab if unavailable)");
}

/// A sandbox job is checked before anything is made or asked: a provider
/// that takes it, and options a plugin can be given.
#[test]
fn a_sandbox_job_is_refused_before_it_is_asked_with_no_provider_or_bad_options() {
    let mut w = World::new();
    let t = w.thread(None, "Build");
    let asks = w.store.all::<Ask>().unwrap().len();
    match w.refused(World::agent(&t), in_sandbox(&t, "cargo test", JobSandbox::default())) {
        Rejected::Conflict { reason } => assert!(reason.contains(pill_proto::sandbox_jobs::NO_HEAVY_PROVIDER_REACHES), "{reason}"),
        other => panic!("{other:?}"),
    }
    // The member's own start is told that none is set up.
    let why = w.refused(w.member(), in_sandbox(&t, "cargo test", JobSandbox::default())).to_string();
    assert!(why.contains("no sandbox provider is set up"), "{why}");
    heavy_provider(&mut w);
    for bad in [
        JobSandbox { folder: Some("/".into()), ..JobSandbox::default() },
        JobSandbox { sandbox: Some("--kill".into()), ..JobSandbox::default() },
        JobSandbox { timeout_s: Some(0), ..JobSandbox::default() },
    ] {
        assert!(matches!(w.refused(World::agent(&t), in_sandbox(&t, "cargo test", bad.clone())), Rejected::Invalid { .. }), "{bad:?}");
    }
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "no ask was raised");
}

/// A thread in an Isolated VM runs a sandbox job that sends no folder (it
/// touches no machine), never one that reads its folder on the machine.
#[test]
fn a_thread_in_an_isolated_vm_runs_a_sandbox_job_only_without_its_folder() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let mac: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "MacBook Pro".into(), public_key: format!("sha256:{}", "01".repeat(32)) })));
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: mac.clone(), report })).unwrap();
    let t = w.thread(None, "Sandboxed");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: t.clone(), target: Some(format!("vm:{mac}").parse().unwrap()), continue_with: None }));
    assert!(matches!(w.refused(w.member(), in_sandbox(&t, "make", JobSandbox::default())), Rejected::NotAllowed { .. }));
    let bare = JobSandbox { upload: false, ..JobSandbox::default() };
    assert!(matches!(w.ok(w.member(), in_sandbox(&t, "make", bare)).output, Output::Created { .. }));
}

/// A thread stopping a job it does not answer for, or one not there, is
/// told the same: there is no such job.
#[test]
fn a_job_a_thread_may_not_stop_is_no_job_at_all() {
    let mut w = World::new();
    let mine = w.thread(None, "Mine");
    let theirs = w.thread(None, "Theirs");
    let id: JobId = made(&w.ok(w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: theirs.clone(), command: "sleep 100".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })));
    let not_mine = w.refused(World::agent(&mine), Command::JobStop(OnJob { job: id.clone() }));
    let missing = w.refused(World::agent(&mine), Command::JobStop(OnJob { job: JobId::parse("job_01JD0000000000000000000099").unwrap() }));
    assert!(matches!(not_mine, Rejected::NotFound { .. }), "{not_mine:?}");
    assert!(matches!(missing, Rejected::NotFound { .. }), "{missing:?}");
    // Its own thread stops it.
    w.ok(World::agent(&theirs), Command::JobStop(OnJob { job: id.clone() }));
    assert_eq!(job(&w, id.as_str()).state, JobState::Stopped);
}

#[test]
fn read_aloud_keeps_a_voice_a_pace_and_whether_it_listens() {
    let mut w = World::new();
    // Before anything is set, the workspace reads at the voice's own pace and listens after.
    let ws = |w: &World| w.store.all::<Workspace>().unwrap().into_iter().next().map(|w| w.read_aloud).unwrap_or_default();
    assert!(ws(&w).listen_after, "listens by default");
    assert_eq!(ws(&w).rate, 1.0);
    let set = |voice: Option<&str>, rate: Option<f32>, listen: Option<bool>| Command::WorkspaceSetReadAloud(SetReadAloud { voice: voice.map(Into::into), rate, listen_after: listen });
    let applied = w.ok(w.member(), set(Some("Samantha"), Some(1.25), Some(false)));
    assert_eq!(events_of(&applied.events, EventKind::WorkspaceReadAloudSet).len(), 1);
    let r = ws(&w);
    assert_eq!(r.voice.as_deref(), Some("Samantha"));
    assert_eq!(r.rate, 1.25);
    assert!(!r.listen_after);
    assert!(matches!(w.ok(w.member(), set(Some("Samantha"), Some(1.25), Some(false))).output, Output::Skipped { .. }));
    assert!(matches!(w.refused(w.member(), set(None, Some(3.0), None)), Rejected::Invalid { .. }));
    // No voice keeps the one held; a blank one ("Device default", as Settings sends it) lets it go.
    w.ok(w.member(), set(None, Some(1.5), None));
    assert_eq!(ws(&w).voice.as_deref(), Some("Samantha"), "no voice keeps it");
    w.ok(w.member(), set(Some(""), Some(1.5), Some(false)));
    let r = ws(&w);
    assert_eq!(r.voice, None, "a blank voice lets it go");
    assert_eq!((r.rate, r.listen_after), (1.5, false), "pace and listening kept");
    // A thread's call asks the member.
    let t = w.thread(None, "Voice");
    assert!(matches!(w.ok(World::agent(&t), set(None, Some(1.0), None)).output, Output::Raised { .. }));
}
