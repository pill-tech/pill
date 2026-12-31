//! A thread's blind retry is the call it repeats, not a second one.
//!
//! A thread whose `ask.raise` timed out while the record kept it, and that
//! raises the very same ask again within two minutes, gets the ask it
//! raised back: no second ask, no second `AskRaised`, no second merge of a
//! draft, nothing told or woken again. Anything else raises a new ask: a
//! different title, part or context, another thread, a retry after the
//! window, one after the first was answered or withdrawn, a chosen id, or
//! the member's or the hub's raising.
//!
//! A `wake.set` with no id of its own on what already has the very same
//! pending wake (target, time, event) is that wake again, never a second.
//!
//! A `job.start` a thread repeats within two minutes, while the job it
//! started is still queued or running, is that job again.
//!
//! A board message a thread posts again, word for word, within two
//! minutes is the message it posted: no second message, nothing woken.
//! A retry is the call it repeats only while tainted by the same
//! integrations' data (`retention_sources`), so a purge still takes it.
//!
//! Run with `cargo test -p pill-record --test asks ask_retry_dedup::`.

use crate::common;

use std::collections::BTreeMap;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

const WINDOW: Millis = 120_000;
/// A job's window: shorter, so a run started again on purpose is not one.
const JOB_WINDOW: Millis = 60_000;
const CONTEXT: &str = "A thread asks so its work can go on: this ask is a test fixture.";

fn text_part(id: &str, required: bool) -> NewPart {
    let mut part = PartKind::Text.example();
    part["id"] = id.into();
    part["required"] = required.into();
    serde_json::from_value(part).expect("an example is a part")
}

fn draft(recipient: &str, text: &str) -> NewPart {
    NewPart {
        id: None,
        spec: PartSpec::Draft { recipient: recipient.into(), text: text.into(), quoted: String::new(), then: None, messages: Vec::new() },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn ask_of(thread: Option<&ThreadId>, title: &str, context: &str, parts: Vec<NewPart>) -> AskRaise {
    AskRaise {
        deliverables: Vec::new(),
        id: None,
        item: None,
        thread: thread.cloned(),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts,
        together: false,
        brief: pill_proto::Brief { context: context.into(), ..Default::default() },
        blocks: Vec::new(),
        kept_media: Vec::new(),
        project: None,
        retention_sources: Vec::new(),
    }
}

fn venue(thread: &ThreadId) -> AskRaise {
    ask_of(Some(thread), "Which venue for the launch?", CONTEXT, vec![text_part("p1", true)])
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("{other:?}"),
    }
}

fn raise(w: &mut World, by: Actor, a: AskRaise) -> Applied {
    w.ok(by, Command::AskRaise(a))
}

fn asks(w: &World) -> Vec<Ask> {
    w.store.all::<Ask>().unwrap()
}

fn open_asks(w: &World) -> usize {
    asks(w).iter().filter(|a| a.state == AskState::Open).count()
}

fn wakes(w: &World) -> Vec<Wake> {
    w.store.all::<Wake>().unwrap()
}

/// What a retry that is the first call again leaves: the same ask, and not
/// one row or event more.
fn same_again(w: &mut World, by: &ThreadId, a: AskRaise, first: &Ask) {
    let (before_asks, before_wakes) = (asks(w).len(), wakes(w).len());
    let again = raise(w, World::agent(by), a);
    let ask = raised(&again);
    assert_eq!(ask.id, first.id, "the retry is the ask raised");
    assert_eq!(ask.parts.len(), first.parts.len(), "no part added");
    assert!(again.events.is_empty(), "nothing written, told or woken again: {:?}", again.events);
    assert_eq!(asks(w).len(), before_asks, "no ask row more");
    assert_eq!(wakes(w).len(), before_wakes, "no wake more");
}

fn new_one(w: &mut World, by: Actor, a: AskRaise, first: &Ask) -> Ask {
    let applied = raise(w, by, a);
    let ask = raised(&applied);
    assert_ne!(ask.id, first.id, "a new ask");
    assert_eq!(events_of(&applied.events, EventKind::AskRaised).len(), 1);
    ask
}

/// Case 1: The same thread's exact retry within the window is the ask it raised.
#[test]
fn a_threads_exact_retry_within_the_window_is_the_ask_it_raised() {
    let mut w = World::new();
    let launch = w.project("Launch");
    let t = w.thread(Some(&launch), "Plan the launch");
    let applied = raise(&mut w, World::agent(&t), venue(&t));
    assert_eq!(events_of(&applied.events, EventKind::AskRaised).len(), 1);
    let first = raised(&applied);
    same_again(&mut w, &t, venue(&t), &first);
    // On a later turn of the same thread, a little later, still the same.
    w.pass(WINDOW - 1_000);
    same_again(&mut w, &t, venue(&t), &first);
    // The thread naming itself, or leaving itself out, is the same ask.
    let mut unnamed = venue(&t);
    unnamed.thread = None;
    same_again(&mut w, &t, unnamed, &first);
    // A title only padded differently is the same title.
    let mut padded = venue(&t);
    padded.title = "  Which venue for the launch?  ".into();
    same_again(&mut w, &t, padded, &first);
    assert_eq!(open_asks(&w), 1);
}

fn sheet(w: &mut World, project: &ProjectId, name: &str) -> DeliverableId {
    let member = w.member();
    let register = DeliverableRegister {
        project: Some(project.clone()),
        name: Some(name.into()),
        media_type: Some("text/markdown".into()),
        source: Some(DeliverableSource::Artifact { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) }),
        ..Default::default()
    };
    let id = match w.ok(member.clone(), Command::DeliverableRegister(register)).output {
        Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, .. } } => deliverable,
        other => panic!("{other:?}"),
    };
    edition(w, &id, 1);
    id
}

fn edition(w: &mut World, deliverable: &DeliverableId, n: u8) {
    let member = w.member();
    let expect_head = w.store.find::<Deliverable>(deliverable.as_str()).unwrap().unwrap().head_revision;
    let commit = DeliverableCommitRevision {
        deliverable: deliverable.clone(),
        state: None,
        parents: None,
        expect_head,
        content_ref: RevisionContentRef::Attachment { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) },
        sha256: format!("{n:02x}").repeat(32),
        byte_size: 12,
        summary: format!("revision {n}"),
        change_set_summary: None,
        external_version: None,
        hold_wake: false,
    };
    w.ok(member, Command::DeliverableCommitRevision(commit));
}

fn showing(mut a: AskRaise, deliverables: &[&DeliverableId]) -> AskRaise {
    a.deliverables = deliverables.iter().map(|d| DeliverableRefBlock { deliverable: (*d).clone(), revision: None, compare_from: None, title: None, summary: None }).collect();
    a
}

/// The same words showing other files, or none, or the same file at a later
/// revision, are another ask; the same files again, the same one.
#[test]
fn a_retry_shows_the_same_deliverables_or_it_is_a_new_ask() {
    let mut w = World::new();
    let launch = w.project("Launch");
    let t = w.thread(Some(&launch), "Plan the launch");
    let (a, b) = (sheet(&mut w, &launch, "Venue A.md"), sheet(&mut w, &launch, "Venue B.md"));
    let bare = raised(&raise(&mut w, World::agent(&t), venue(&t)));
    let with_a = new_one(&mut w, World::agent(&t), showing(venue(&t), &[&a]), &bare);
    let with_b = new_one(&mut w, World::agent(&t), showing(venue(&t), &[&b]), &with_a);
    let both = new_one(&mut w, World::agent(&t), showing(venue(&t), &[&a, &b]), &with_a);
    assert_eq!(open_asks(&w), 4);
    // Each blind retry finds its own, though the others say the very same words.
    same_again(&mut w, &t, venue(&t), &bare);
    same_again(&mut w, &t, showing(venue(&t), &[&a]), &with_a);
    same_again(&mut w, &t, showing(venue(&t), &[&b]), &with_b);
    same_again(&mut w, &t, showing(venue(&t), &[&a, &b]), &both);
    // Venue A's file moved on: the head shown now is not what the first shows.
    edition(&mut w, &a, 2);
    new_one(&mut w, World::agent(&t), showing(venue(&t), &[&a]), &with_a);
    assert_eq!(open_asks(&w), 5);
}

/// A draft bringing deliverables joins no `To send` ask, nor does another
/// join one that shows some: its files are never dropped, nor shown as
/// another draft's.
#[test]
fn a_draft_with_deliverables_is_never_merged() {
    let mut w = World::new();
    let launch = w.project("Launch");
    let press = w.role("press", |role| role.drafts_outward = true);
    let (t, u, v) = (w.thread_in(&launch, &press, "The announcement"), w.thread_in(&launch, &press, "The invoice"), w.thread_in(&launch, &press, "The menu"));
    let a = sheet(&mut w, &launch, "Invoice.md");
    let to_dana = |thread: &ThreadId, text: &str| ask_of(Some(thread), "To send", CONTEXT, vec![draft("Dana Reyes", text)]);

    // Shown on the first: the second does not join it.
    let shown = raised(&raise(&mut w, World::agent(&t), showing(to_dana(&t, "The launch is on the 4th."), &[&a])));
    let plain = new_one(&mut w, World::agent(&u), to_dana(&u, "Your invoice is attached."), &shown);
    assert_eq!((w.ask(&shown.id).parts.len(), plain.merged.len()), (1, 0));
    // Brought by the new one: it joins neither, and keeps its file.
    let own = new_one(&mut w, World::agent(&v), showing(to_dana(&v, "The menu, for you to check."), &[&a]), &plain);
    assert_eq!((own.pinned_deliverables_count, w.ask(&plain.id).parts.len()), (1, 1));
    same_again(&mut w, &v, showing(to_dana(&v, "The menu, for you to check."), &[&a]), &own);
    // With none on either, they are one as before.
    let joined = raised(&raise(&mut w, World::agent(&v), to_dana(&v, "And the wine list.")));
    assert_eq!((&joined.id, joined.parts.len()), (&plain.id, 2));
}

/// Case 2: Past the window it is a new ask.
#[test]
fn a_retry_after_the_window_is_a_new_ask() {
    let mut w = World::new();
    let launch = w.project("Launch");
    let t = w.thread(Some(&launch), "Plan the launch");
    let first = raised(&raise(&mut w, World::agent(&t), venue(&t)));
    w.pass(WINDOW + 1);
    new_one(&mut w, World::agent(&t), venue(&t), &first);
    assert_eq!(open_asks(&w), 2);
}

/// Case 3: A different title, part or context within the window is a new ask.
#[test]
fn a_different_ask_within_the_window_is_a_new_one() {
    let mut w = World::new();
    let launch = w.project("Launch");
    let t = w.thread(Some(&launch), "Plan the launch");
    let first = raised(&raise(&mut w, World::agent(&t), venue(&t)));

    let mut titled = venue(&t);
    titled.title = "Which caterer for the launch?".into();
    new_one(&mut w, World::agent(&t), titled, &first);

    let mut parted = venue(&t);
    parted.parts = vec![text_part("p1", true), text_part("p2", false)];
    new_one(&mut w, World::agent(&t), parted, &first);

    let mut optional = venue(&t);
    optional.parts = vec![text_part("q1", true)];
    new_one(&mut w, World::agent(&t), optional, &first);

    let mut context = venue(&t);
    context.brief.context = "The venue decides the date: the launch plan waits on it, so this ask is a test fixture too.".into();
    new_one(&mut w, World::agent(&t), context, &first);

    let mut blocking = venue(&t);
    blocking.blocking = true;
    new_one(&mut w, World::agent(&t), blocking, &first);
    assert_eq!(open_asks(&w), 6);
}

/// Case 4: Another thread raising the very same ask within the window raises its
/// own.
#[test]
fn another_threads_same_ask_is_its_own() {
    let mut w = World::new();
    let launch = w.project("Launch");
    let t = w.thread(Some(&launch), "Plan the launch");
    let u = w.thread(Some(&launch), "Book the venue");
    let first = raised(&raise(&mut w, World::agent(&t), venue(&t)));
    let theirs = new_one(&mut w, World::agent(&u), venue(&u), &first);
    assert_eq!(theirs.thread.as_ref(), Some(&u));
    assert_eq!(open_asks(&w), 2);
}

/// Case 5: Once the first is answered or withdrawn, the same ask again is new.
#[test]
fn after_an_answer_or_a_withdrawal_the_same_ask_is_new() {
    let mut w = World::new();
    // Outside projects: the member's to answer, with no Hive above it.
    let t = w.thread(None, "Plan the launch");
    let first = raised(&raise(&mut w, World::agent(&t), venue(&t)));
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Vec::new(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: first.id.clone(),
            part: "p1".into(),
            value: AnswerValue::Text { text: "The rooftop.".into() },
            through: "web".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    assert_eq!(w.ask(&first.id).state, AskState::Answered);
    let second = new_one(&mut w, World::agent(&t), venue(&t), &first);

    w.ok(World::agent(&t), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Vec::new(), ask: second.id.clone(), note: "No longer needed.".into() }));
    let third = new_one(&mut w, World::agent(&t), venue(&t), &second);
    assert_ne!(third.id, first.id);
    assert_eq!(open_asks(&w), 1);
}

/// Case 6: A chosen id, the member's raising and the hub's are never taken for a
/// retry.
#[test]
fn chosen_ids_and_other_raisers_are_never_deduped() {
    let mut w = World::new();
    let member = w.member();
    let launch = w.project("Launch");
    let t = w.thread(Some(&launch), "Plan the launch");
    let first = raised(&raise(&mut w, World::agent(&t), venue(&t)));

    let mut chosen = venue(&t);
    chosen.id = Some("ask_01JD0000000000000000000001".parse().unwrap());
    let kept = new_one(&mut w, member.clone(), chosen, &first);
    assert_eq!(kept.id.as_str(), "ask_01JD0000000000000000000001");

    let by_member = new_one(&mut w, member.clone(), venue(&t), &first);
    new_one(&mut w, member.clone(), venue(&t), &by_member);

    let by_hub = new_one(&mut w, Actor::Hub, venue(&t), &first);
    new_one(&mut w, Actor::Hub, venue(&t), &by_hub);
    assert_eq!(open_asks(&w), 6);
}

struct Desk {
    w: World,
    writer: ThreadId,
    billing: ThreadId,
}

fn desk() -> Desk {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let press = w.role("press", |role| role.drafts_outward = true);
    let writer = w.thread_in(&launch, &press, "The announcement");
    let billing = w.thread_in(&launch, &press, "The invoice");
    Desk { w, writer, billing }
}

fn to_send(thread: &ThreadId, text: &str) -> AskRaise {
    ask_of(Some(thread), "To send", CONTEXT, vec![draft("Dana Reyes", text)])
}

/// Case 7: A draft merged into another's `To send` ask, retried within the
/// window, is that ask again: no draft added, no second merge. So is the
/// first draft's own retry once another was merged into it. A different
/// draft still merges.
#[test]
fn a_merged_drafts_retry_is_the_ask_it_joined() {
    let Desk { mut w, writer, billing } = desk();
    let first = raised(&raise(&mut w, World::agent(&writer), to_send(&writer, "The launch is on the 4th.")));
    assert!(first.merged.is_empty());
    w.pass(MINUTE);
    let joined = raise(&mut w, World::agent(&billing), to_send(&billing, "Your invoice is attached."));
    assert_eq!(events_of(&joined.events, EventKind::AskDraftsMerged).len(), 1);
    let merged = raised(&joined);
    assert_eq!(merged.id, first.id);
    assert_eq!(merged.parts.len(), 2);

    w.pass(MINUTE / 2);
    same_again(&mut w, &billing, to_send(&billing, "Your invoice is attached."), &merged);
    // The first draft's thread retrying its own: the parts it raised are
    // there still, unanswered.
    same_again(&mut w, &writer, to_send(&writer, "The launch is on the 4th."), &merged);
    let kept = w.ask(&first.id);
    assert_eq!(kept.parts.len(), 2);
    assert_eq!(kept.merged.len(), 2);

    // A different draft from the same thread still merges.
    let other = raise(&mut w, World::agent(&billing), to_send(&billing, "The receipt follows."));
    assert_eq!(events_of(&other.events, EventKind::AskDraftsMerged).len(), 1);
    assert_eq!(raised(&other).parts.len(), 3);

    // Past the window (the drafts window too), the same draft is raised
    // again: an ask of its own.
    w.pass(WINDOW + 1);
    let late = new_one(&mut w, World::agent(&billing), to_send(&billing, "Your invoice is attached."), &merged);
    assert!(late.merged.is_empty());
    assert_eq!(w.ask(&first.id).parts.len(), 3);
    assert_eq!(open_asks(&w), 2);
}

/// Case 8: An ask of no project is found among the asks of no project.
#[test]
fn a_projectless_asks_retry_is_the_ask_it_raised() {
    let mut w = World::new();
    let t = w.thread(None, "Tidy the inbox");
    let first = raised(&raise(&mut w, World::agent(&t), venue(&t)));
    assert_eq!(first.project, None);
    same_again(&mut w, &t, venue(&t), &first);
    // An ask of a project with the same words is not one of no project's.
    let launch = w.project("Launch");
    let u = w.thread(Some(&launch), "Plan the launch");
    new_one(&mut w, World::agent(&u), venue(&u), &first);
    assert_eq!(open_asks(&w), 2);
}

fn set_wake(target: WakeTarget, due_at: Option<Millis>, event: Option<&str>) -> Command {
    Command::WakeSet(WakeSet { id: None, target, due_at, event: event.map(Into::into) })
}

fn made_wake(applied: &Applied) -> WakeId {
    made(applied)
}

fn pending(w: &World) -> Vec<Wake> {
    wakes(w).into_iter().filter(|wake| wake.state == WakeState::Pending).collect()
}

/// Case 9: A thread setting the very same wake on itself while it is pending
/// gets it back: one pending wake, one `WakeSet`.
#[test]
fn the_same_pending_thread_wake_is_set_once() {
    let mut w = World::new();
    let launch = w.project("Launch");
    let t = w.thread(Some(&launch), "Plan the launch");
    let target = WakeTarget::Thread { thread: t.clone() };
    let due = Some(START + HOUR);
    let first = w.ok(World::agent(&t), set_wake(target.clone(), due, None));
    assert_eq!(events_of(&first.events, EventKind::WakeSet).len(), 1);
    let again = w.ok(World::agent(&t), set_wake(target.clone(), due, None));
    assert_eq!(made_wake(&again), made_wake(&first));
    assert!(events_of(&again.events, EventKind::WakeSet).is_empty());
    assert_eq!(pending(&w).len(), 1);

    let on_event = w.ok(World::agent(&t), set_wake(target.clone(), None, Some("board.mentioned")));
    let on_event_again = w.ok(World::agent(&t), set_wake(target, None, Some("board.mentioned")));
    assert_eq!(made_wake(&on_event_again), made_wake(&on_event));
    assert!(events_of(&on_event_again.events, EventKind::WakeSet).is_empty());
    assert_eq!(pending(&w).len(), 2);
}

/// Case 10: The same on an item; a different time or event is a second wake, a
/// cancelled one is set anew, and a chosen id is never taken for another.
#[test]
fn the_same_pending_item_wake_is_set_once() {
    let mut w = World::new();
    let launch = w.project("Launch");
    let outcome = w.outcome(&launch, "The launch");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
    let target = WakeTarget::Item { item: item.clone() };
    let due = Some(START + HOUR);

    let first = w.ok(w.member(), set_wake(target.clone(), due, None));
    let first_id = made_wake(&first);
    let again = w.ok(w.member(), set_wake(target.clone(), due, None));
    assert_eq!(made_wake(&again), first_id);
    assert!(events_of(&again.events, EventKind::WakeSet).is_empty());
    assert_eq!(pending(&w).len(), 1);
    assert_eq!(w.item(&item).wake_due, due);

    let later = w.ok(w.member(), set_wake(target.clone(), Some(START + 2 * HOUR), None));
    assert_ne!(made_wake(&later), first_id);
    let on_event = w.ok(w.member(), set_wake(target.clone(), due, Some("board.mentioned")));
    assert_ne!(made_wake(&on_event), first_id);
    assert_eq!(pending(&w).len(), 3);

    w.ok(w.member(), Command::WakeCancel(OnWake { wake: first_id.clone() }));
    let anew = w.ok(w.member(), set_wake(target.clone(), due, None));
    assert_ne!(made_wake(&anew), first_id);
    assert_eq!(events_of(&anew.events, EventKind::WakeSet).len(), 1);
    assert_eq!(pending(&w).len(), 3);

    let chosen: WakeId = "wak_01JD0000000000000000000001".parse().unwrap();
    let applied = w.ok(w.member(), Command::WakeSet(WakeSet { id: Some(chosen.clone()), target, due_at: due, event: None }));
    assert_eq!(made_wake(&applied), chosen);
    assert_eq!(pending(&w).len(), 4);
}

fn heavy_provider(w: &mut World) {
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }),
    );
}

fn in_sandbox(thread: &ThreadId, command: &str, sandbox: JobSandbox) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: command.into(), place: None, sandbox: Some(sandbox), notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn started(applied: &Applied) -> String {
    match &applied.output {
        Output::Created { row } => row.id.clone(),
        other => panic!("no job started: {other:?}"),
    }
}

fn jobs(w: &World) -> usize {
    w.store.all::<Job>().unwrap().len()
}

fn job_state(w: &mut World, job: &str, state: JobState) {
    let exit_code = match state {
        JobState::Done => Some(0),
        JobState::Failed => Some(1),
        _ => None,
    };
    w.hub(Command::HubJobState(JobStateSet { job: job.parse().unwrap(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
}

/// What a job retry that is the first call again leaves: the same job, and
/// not one row or event more.
fn same_job(w: &mut World, t: &ThreadId, command: Command, first: &str) {
    let before = jobs(w);
    let again = w.ok(World::agent(t), command);
    assert_eq!(started(&again), first, "the retry is the job started");
    assert!(again.events.is_empty(), "nothing written or told again: {:?}", again.events);
    assert_eq!(jobs(w), before, "no job row more");
}

fn new_job(w: &mut World, by: Actor, command: Command, first: &str) -> String {
    let applied = w.ok(by, command);
    let job = started(&applied);
    assert_ne!(job, first, "a new job");
    assert_eq!(events_of(&applied.events, EventKind::JobAsked).len(), 1);
    job
}

/// Case 11: A thread's exact `job.start` retry within the window, while its job
/// is queued or running, is that job.
#[test]
fn a_threads_job_retry_while_it_is_active_is_the_job_it_started() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let t = w.thread(None, "Build");
    let start = || in_sandbox(&t, "cargo test --locked", JobSandbox::default());
    let applied = w.ok(World::agent(&t), start());
    assert_eq!(events_of(&applied.events, EventKind::JobAsked).len(), 1);
    let first = started(&applied);
    same_job(&mut w, &t, start(), &first);
    // A command only padded differently is the same command.
    same_job(&mut w, &t, in_sandbox(&t, "  cargo test --locked \n", JobSandbox::default()), &first);
    w.pass(JOB_WINDOW / 2);
    job_state(&mut w, &first, JobState::Running);
    same_job(&mut w, &t, start(), &first);
    w.pass(JOB_WINDOW / 2);
    same_job(&mut w, &t, start(), &first);
    assert_eq!(jobs(&w), 1);
}

/// Case 11b: A running job its own thread stopped is ending: the same
/// `job.start` within the window is a new run, never the dying one, whose
/// end by that stop would wake nobody.
#[test]
fn a_running_job_its_thread_stopped_is_started_anew() {
    let mut w = World::new();
    heavy_provider(&mut w);
    let t = w.thread(None, "Build");
    let start = || in_sandbox(&t, "cargo test --locked", JobSandbox::default());
    let first = started(&w.ok(World::agent(&t), start()));
    job_state(&mut w, &first, JobState::Running);
    w.ok(World::agent(&t), Command::JobStop(OnJob { job: first.parse().unwrap() }));
    let stopping = w.store.find::<Job>(&first).unwrap().unwrap();
    assert_eq!((stopping.state, stopping.self_stopped), (JobState::Running, true), "the premise: still running, stopped by its thread");
    let again = new_job(&mut w, World::agent(&t), start(), &first);
    // And that new run is the one a retry now finds.
    same_job(&mut w, &t, start(), &again);
}

/// Case 12: A new job: once the first ended (done, failed or stopped), past the
/// window, with another command or sandbox, from another caller, or under
/// a chosen id.
#[test]
fn a_job_that_ended_or_differs_is_started_anew() {
    let mut w = World::new();
    let member = w.member();
    heavy_provider(&mut w);
    let t = w.thread(None, "Build");
    let start = |t: &ThreadId| in_sandbox(t, "cargo test --locked", JobSandbox::default());
    let mut last = started(&w.ok(World::agent(&t), start(&t)));
    for ended in [JobState::Done, JobState::Failed, JobState::Stopped] {
        if ended == JobState::Stopped {
            w.ok(World::agent(&t), Command::JobStop(OnJob { job: last.parse().unwrap() }));
        } else {
            job_state(&mut w, &last, JobState::Running);
            job_state(&mut w, &last, ended);
        }
        last = new_job(&mut w, World::agent(&t), start(&t), &last);
    }
    // Past the window (a job's, 60 s), still queued: a new one.
    w.pass(JOB_WINDOW + 1);
    let late = new_job(&mut w, World::agent(&t), start(&t), &last);
    // Another command, another sandbox.
    new_job(&mut w, World::agent(&t), in_sandbox(&t, "cargo build --locked", JobSandbox::default()), &late);
    new_job(&mut w, World::agent(&t), in_sandbox(&t, "cargo test --locked", JobSandbox { folder: Some("/srv/other".into()), ..JobSandbox::default() }), &late);
    // Another thread's own, and the member's.
    let u = w.thread(None, "Build too");
    new_job(&mut w, World::agent(&u), start(&u), &late);
    let by_member = new_job(&mut w, member.clone(), start(&t), &late);
    new_job(&mut w, member.clone(), start(&t), &by_member);
    // A chosen id.
    let chosen = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: Some("job_01JD0000000000000000000001".parse().unwrap()), thread: t.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false });
    assert_eq!(new_job(&mut w, member.clone(), chosen, &late), "job_01JD0000000000000000000001");
}

fn board_out(applied: &Applied) -> BoardOut {
    match &applied.output {
        Output::Board { board } => board.clone(),
        other => panic!("not a board result: {other:?}"),
    }
}

fn posted_seq(applied: &Applied) -> u64 {
    board_out(applied).seq.expect("a seq")
}

fn handle(w: &World, thread: &ThreadId) -> String {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().handle
}

fn board_wakes(w: &World, thread: &ThreadId) -> usize {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued.iter().filter(|m| m.id.starts_with("board:")).count()
}

fn posts(w: &World) -> usize {
    w.store.all::<BoardPost>().unwrap().len()
}

fn post_args(channel: &str, body: &str) -> BoardPostArgs {
    BoardPostArgs { channel: Some(channel.into()), body: body.into(), ..BoardPostArgs::default() }
}

/// What a board retry that is the first call again leaves: the same seq,
/// and not one row, event or wake more.
fn same_post(w: &mut World, t: &ThreadId, command: Command, first: u64) {
    let before = posts(w);
    let again = w.ok(World::agent(t), command);
    assert_eq!(posted_seq(&again), first, "the retry is the message posted");
    assert!(again.events.is_empty(), "nothing written, told or woken again: {:?}", again.events);
    assert_eq!(posts(w), before, "no message more");
}

fn new_post(w: &mut World, t: &ThreadId, command: Command, first: u64) -> u64 {
    let applied = w.ok(World::agent(t), command);
    let seq = posted_seq(&applied);
    assert_ne!(seq, first, "a new message");
    assert_eq!(events_of(&applied.events, EventKind::BoardPosted).len(), 1);
    seq
}

/// Case 13: A thread's exact `board_post` and `board_reply` retries within the
/// window, a `wake=` label's too, are the message it posted: nobody is
/// woken twice.
#[test]
fn a_threads_exact_board_retry_is_the_message_it_posted() {
    let mut w = World::new();
    let p = w.project("Spring launch");
    let a = w.thread(Some(&p), "A");
    let b = w.thread(Some(&p), "B");
    let root = posted_seq(&w.ok(World::agent(&a), Command::BoardPost(post_args("dev/hub", "Bench: p99 1.9 ms"))));
    same_post(&mut w, &a, Command::BoardPost(post_args("dev/hub", "Bench: p99 1.9 ms")), root);

    let reply = || Command::BoardReply(BoardPostArgs { thread: Some(root), reply_to: Some(root), body: "Second run agrees.".into(), ..BoardPostArgs::default() });
    let answered = posted_seq(&w.ok(World::agent(&a), reply()));
    w.pass(MINUTE);
    same_post(&mut w, &a, reply(), answered);

    let mut labels = BTreeMap::new();
    labels.insert("wake".to_owned(), handle(&w, &b));
    labels.insert("kind".to_owned(), "handoff".to_owned());
    let waking = || Command::BoardPost(BoardPostArgs { labels: labels.clone(), data: Some(serde_json::json!({ "sha": "abc123" })), ..post_args("waves/active", "Step 1 handed off") });
    let handed = posted_seq(&w.ok(World::agent(&a), waking()));
    assert_eq!(board_wakes(&w, &b), 1);
    w.pass(MINUTE - 1_000);
    same_post(&mut w, &a, waking(), handed);
    assert_eq!(board_wakes(&w, &b), 1, "woken once");
}

/// Case 14: A new message: past the window, after the first was edited or
/// deleted, with other words, labels, data or `reply_to`, from another
/// thread, or with `after`; a chosen id is refused, never deduped.
#[test]
fn a_board_message_that_differs_is_posted_anew() {
    let mut w = World::new();
    let p = w.project("Spring launch");
    let a = w.thread(Some(&p), "A");
    let b = w.thread(Some(&p), "B");
    let bench = || Command::BoardPost(post_args("dev/hub", "Bench: p99 1.9 ms"));
    let first = posted_seq(&w.ok(World::agent(&a), bench()));

    w.pass(WINDOW + 1);
    let late = new_post(&mut w, &a, bench(), first);

    w.ok(World::agent(&a), Command::BoardEdit(BoardEdit { project: None, seq: late, body: "Bench: p99 1.8 ms".into(), if_revision: None, retention_sources: Vec::new() }));
    let mut last = new_post(&mut w, &a, Command::BoardPost(post_args("dev/hub", "Bench: p99 1.8 ms")), late);
    w.ok(World::agent(&a), Command::BoardDelete(BoardDelete { project: None, seq: last, if_revision: None }));
    last = new_post(&mut w, &a, Command::BoardPost(post_args("dev/hub", "Bench: p99 1.8 ms")), last);

    last = new_post(&mut w, &a, Command::BoardPost(post_args("dev/hub", "Bench: p99 2.0 ms")), last);
    let labelled = BoardPostArgs { labels: BTreeMap::from([("kind".to_owned(), "bench".to_owned())]), ..post_args("dev/hub", "Bench: p99 2.0 ms") };
    last = new_post(&mut w, &a, Command::BoardPost(labelled), last);
    let with_data = BoardPostArgs { data: Some(serde_json::json!({ "p99": 2.0 })), ..post_args("dev/hub", "Bench: p99 2.0 ms") };
    last = new_post(&mut w, &a, Command::BoardPost(with_data), last);

    let reply = |to: Option<u64>| Command::BoardReply(BoardPostArgs { thread: Some(first), reply_to: to, body: "Agreed.".into(), ..BoardPostArgs::default() });
    let plain = new_post(&mut w, &a, reply(None), last);
    let answered = new_post(&mut w, &a, reply(Some(plain)), plain);

    new_post(&mut w, &b, bench(), answered);

    let chosen = Command::BoardPost(BoardPostArgs { id: Some("bpo_01JD0000000000000000000001".parse().unwrap()), ..post_args("dev/hub", "Bench: p99 2.0 ms") });
    // A thread names no id of its own: refused as ever, never taken for
    // the message it posted.
    let refused = w.refused(World::agent(&a), chosen);
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    let newest = w.store.all::<BoardPost>().unwrap().into_iter().map(|post| post.seq).max().unwrap();
    let after = Command::BoardPost(BoardPostArgs { after: Some(newest), ..post_args("dev/hub", "Bench: p99 2.0 ms") });
    new_post(&mut w, &a, after, newest);
}

/// Case 6b: The same ask raised again after its project's gate moved from
/// the member to its Hive goes the other way: never the one routed to the
/// member, but a new ask for Hive.
#[test]
fn an_ask_routed_the_other_way_is_never_a_retry() {
    let mut w = World::new();
    let launch = w.project("Launch");
    w.hive(&launch);
    let outcome = w.outcome(&launch, "The launch");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Launch post approved"));
    let t = w.thread(Some(&launch), "Write the post");
    let gated = || {
        let mut a = venue(&t);
        a.item = Some(item.clone());
        a.gate = Some("outside".into());
        a
    };
    let decides = |w: &mut World, by: Decides| {
        let mut gates = default_gates();
        for gate in &mut gates {
            if gate.name == "outside" {
                gate.decides = by.clone();
            }
        }
        w.ok(w.member(), Command::ProjectSetGates(ProjectSetGates { project: launch.clone(), gates }));
    };
    let to_member = raised(&raise(&mut w, World::agent(&t), gated()));
    // The member's: Hive is not told (and passed through only when the
    // asker was started under a live Hive thread, which this one was not).
    assert!(to_member.for_hive.is_none(), "the premise: the member's: {to_member:?}");
    // The same again at once is the same ask.
    same_again(&mut w, &t, gated(), &to_member);

    decides(&mut w, Decides::Hive);
    let to_hive = new_one(&mut w, World::agent(&t), gated(), &to_member);
    assert!(to_hive.for_hive.is_some() && to_hive.via.is_none(), "Hive's: {to_hive:?}");
    same_again(&mut w, &t, gated(), &to_hive);
}

/// Case 13b: A message posted again with its `wake=` corrected (a typo
/// the first time, which woke nobody) is the message it posted, and wakes
/// the thread it names now; the mentions it gives warnings for are told
/// again.
#[test]
fn a_board_retry_with_a_corrected_wake_wakes_its_thread() {
    let mut w = World::new();
    let p = w.project("Spring launch");
    let a = w.thread(Some(&p), "A");
    let b = w.thread(Some(&p), "B");
    let with_wake = |wake: &str| Command::BoardPost(BoardPostArgs { labels: BTreeMap::from([("wake".to_owned(), wake.to_owned())]), ..post_args("waves/active", "Step 1 handed off") });
    let first = w.ok(World::agent(&a), with_wake("nobody-by-that-name"));
    let seq = posted_seq(&first);
    assert!(board_out(&first).warnings.iter().any(|w| w.contains("names no one thread")), "{:?}", board_out(&first).warnings);
    assert_eq!(board_wakes(&w, &b), 0);

    let again = w.ok(World::agent(&a), with_wake(&handle(&w, &b)));
    assert_eq!(posted_seq(&again), seq, "the message it posted");
    assert!(board_out(&again).warnings.is_empty(), "{:?}", board_out(&again).warnings);
    assert_eq!(board_wakes(&w, &b), 1, "woken now");
    assert!(events_of(&again.events, EventKind::BoardPosted).is_empty(), "nothing posted again");

    // A mention that names no one is told again on the retry.
    let mention = || Command::BoardPost(post_args("dev/hub", "Ping @nobody-by-that-name about the bench"));
    let told = w.ok(World::agent(&a), mention());
    let retold = w.ok(World::agent(&a), mention());
    assert_eq!(posted_seq(&retold), posted_seq(&told));
    assert_eq!(board_out(&retold).warnings, board_out(&told).warnings);
}

fn tainted(integration: &str, at: Millis) -> Vec<RetentionSource> {
    vec![RetentionSource { integration_id: integration.into(), profile_id: None, at }]
}

/// Case 15: A retry tainted by an integration's data (`retention_sources`)
/// is the ask or message it repeats only while that is tainted alike: a
/// tainted retry never comes back as an untainted ask or message, so a
/// retention purge still takes what the thread wrote. A merged draft's
/// tainted retry is the ask it joined only while that ask holds its taint.
#[test]
fn a_tainted_retry_never_comes_back_untainted() {
    const GWS: &str = "dev.pill.google-workspace";
    const SLACK: &str = "dev.pill.slack";
    let mut w = World::new();
    let launch = w.project("Launch");
    let t = w.thread(Some(&launch), "Plan the launch");
    let plain = raised(&raise(&mut w, World::agent(&t), venue(&t)));
    let with = |sources: Vec<RetentionSource>| AskRaise { retention_sources: sources, ..venue(&t) };
    let of_gws = new_one(&mut w, World::agent(&t), with(tainted(GWS, 1_000)), &plain);
    assert_eq!(of_gws.retention_sources, tainted(GWS, 1_000));
    same_again(&mut w, &t, with(tainted(GWS, 1_000)), &of_gws);
    let of_slack = new_one(&mut w, World::agent(&t), with(tainted(SLACK, 1_000)), &of_gws);
    assert_ne!(of_slack.id, plain.id);
    assert_eq!(open_asks(&w), 3);

    // A merged draft: its tainted retry is the ask it joined, which holds
    // its taint; tainted by another integration, it merges again.
    let Desk { mut w, writer, billing } = desk();
    let first = raised(&raise(&mut w, World::agent(&writer), to_send(&writer, "The launch is on the 4th.")));
    w.pass(MINUTE);
    let draft_of = |sources: Vec<RetentionSource>| AskRaise { retention_sources: sources, ..to_send(&billing, "Your invoice is attached.") };
    let joined = raise(&mut w, World::agent(&billing), draft_of(tainted(GWS, 1_000)));
    assert_eq!(events_of(&joined.events, EventKind::AskDraftsMerged).len(), 1);
    let merged = raised(&joined);
    assert_eq!(merged.id, first.id);
    assert_eq!(merged.retention_sources, tainted(GWS, 1_000));
    same_again(&mut w, &billing, draft_of(tainted(GWS, 1_000)), &merged);
    let again = raise(&mut w, World::agent(&billing), draft_of(tainted(SLACK, 1_000)));
    assert_eq!(events_of(&again.events, EventKind::AskDraftsMerged).len(), 1, "merged again, never the retry");
    assert!(w.ask(&first.id).retention_sources.iter().any(|s| s.integration_id == SLACK), "its taint is kept");

    // A board message: the same.
    let mut w = World::new();
    let p = w.project("Spring launch");
    let a = w.thread(Some(&p), "A");
    let post = |sources: Vec<RetentionSource>| Command::BoardPost(BoardPostArgs { retention_sources: sources, ..post_args("dev/hub", "Bench: p99 1.9 ms") });
    let untainted = posted_seq(&w.ok(World::agent(&a), post(Vec::new())));
    let of_gws = new_post(&mut w, &a, post(tainted(GWS, 1_000)), untainted);
    same_post(&mut w, &a, post(tainted(GWS, 1_000)), of_gws);
    let of_slack = new_post(&mut w, &a, post(tainted(SLACK, 1_000)), of_gws);
    assert_ne!(of_slack, untainted);
    // An untainted retry is the untainted message, never a tainted one.
    same_post(&mut w, &a, post(Vec::new()), untainted);
}
