//! A thread's `job.start` asked of the member (B59): the job's id is kept
//! in the ask as it is raised, never shown in the member's words; his yes
//! tells the thread that id, the hub starts the job under it, and the
//! thread reads its output by it. A no tells no id. A yes the hub could not
//! start tells the thread the job did not start. An ask kept before the id
//! was (its job without one) gets one on the yes, and the thread is told
//! it; one the hub started before that is named by what its start gave.
//!
//! Run with `cargo test -p pill-record --test sandboxes gated_jobs::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

fn job_start(thread: &ThreadId, id: Option<JobId>) -> Command {
    running(thread, id, "cargo test --locked")
}

fn running(thread: &ThreadId, id: Option<JobId>, command: &str) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id, thread: thread.clone(), command: command.into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
}

fn answer(ask: &Ask, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value, through: "the app".into(), note: String::new(), expect_rev: None })
}

/// The job kept in an ask's change, as the record holds the ask now.
fn kept_job(w: &World, ask: &AskId) -> JobStart {
    match &w.ask(ask).parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::JobStart(job) => job.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

/// What the thread has been told, every queued message's words.
fn told(w: &World, thread: &ThreadId) -> String {
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    row.queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n")
}

fn jobs(w: &World) -> Vec<Job> {
    w.store.all::<Job>().unwrap()
}

/// The hub's start of a yes: the setting sent again as the member, under
/// the id the hub gives it, then the answer marked used.
fn hub_starts(w: &mut World, ask: &Ask, job: JobStart) -> Result<Applied, Rejected> {
    let part = &ask.parts[0].id;
    let envelope = Envelope::new(format!("setting-approved:{}:{part}", ask.id), w.member(), Command::JobStart(job));
    w.store.apply(&envelope, w.now)
}

fn hub_used(w: &mut World, ask: &Ask, unapplied: Option<&str>) -> Applied {
    w.ok(
        Actor::Hub,
        Command::HubAnswerUsed(AnswerUse { ask: ask.id.clone(), part: ask.parts[0].id.clone(), draft: None, spend: None, last_message: None, unapplied: unapplied.map(str::to_owned) }),
    )
}

#[test]
fn a_gated_job_keeps_its_id_in_the_ask_and_the_thread_is_told_it_on_the_yes() {
    let mut w = World::new();
    let build = w.thread(None, "Build");
    let ask = raised(&w.ok(World::agent(&build), job_start(&build, None)));
    let kept = kept_job(&w, &ask.id);
    let id = kept.id.clone().expect("the job's id is kept in the ask as it is raised");
    // The member's words name no id.
    let spec = &ask.parts[0].spec;
    let PartSpec::Change { before, after, .. } = spec else { panic!("{spec:?}") };
    for words in [&ask.title, before, after] {
        assert!(!words.contains("job_"), "an id in the member's words: {words}");
    }
    assert!(jobs(&w).is_empty(), "a job was made before the yes");
    assert!(!told(&w, &build).contains(id.as_str()));

    // His yes tells the thread the id; the record leaves the job to the hub.
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let words = told(&w, &build);
    assert!(words.contains(id.as_str()) && words.contains("job_output"), "{words}");
    assert!(jobs(&w).is_empty(), "the record started the job, not the hub");

    // The hub starts it under that id, and nothing more is told.
    let before_use = told(&w, &build);
    let started = hub_starts(&mut w, &ask, kept).unwrap();
    assert!(matches!(&started.output, Output::Created { row } if row.id == id.as_str()), "{:?}", started.output);
    hub_used(&mut w, &ask, None);
    assert_eq!(told(&w, &build), before_use, "the thread was told twice");
    let made = jobs(&w);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].id, id);
    assert_eq!(made[0].thread, build);
}

/// A job's id is the record's to mint: one its thread gives is refused
/// before anything is asked, in the same words whether it is free or taken
/// (`CHOSEN_ID_REFUSED`, #7197), and nothing is asked of the member.
#[test]
fn a_gated_job_refuses_an_id_its_thread_gave_free_or_taken() {
    let mut w = World::new();
    let build = w.thread(None, "Build");
    let ask = raised(&w.ok(World::agent(&build), job_start(&build, None)));
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let kept = kept_job(&w, &ask.id);
    let taken = kept.id.clone().expect("the job's id is kept in the ask");
    hub_starts(&mut w, &ask, kept).unwrap();
    assert_eq!(jobs(&w)[0].id, taken);
    let asks = w.store.all::<Ask>().unwrap().len();

    let free: JobId = "job_01JZ0000000000000000000001".parse().unwrap();
    let refused_free = w.refused(World::agent(&build), job_start(&build, Some(free)));
    let refused_taken = w.refused(World::agent(&build), job_start(&build, Some(taken)));
    assert_eq!(refused_free, Rejected::invalid(pill_record::CHOSEN_ID_REFUSED));
    assert_eq!(refused_taken, refused_free, "a taken id is told apart from a free one");
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "an id the thread gave was asked of the member");
    assert_eq!(jobs(&w).len(), 1);
}

#[test]
fn a_no_tells_no_job_and_makes_none() {
    let mut w = World::new();
    let build = w.thread(None, "Build");
    let ask = raised(&w.ok(World::agent(&build), job_start(&build, None)));
    let id = kept_job(&w, &ask.id).id.unwrap();
    w.ok(w.member(), answer(&ask, AnswerValue::No));
    let words = told(&w, &build);
    assert!(words.contains(": no"), "{words}");
    assert!(!words.contains(id.as_str()) && !words.contains("job_"), "a job was named on a no: {words}");
    assert!(jobs(&w).is_empty());
}

/// A yes the hub could not start: the thread is told it did not start,
/// and why, with its command in one short line. An id taken by another job
/// meanwhile is not named again, so the thread never reads that job.
#[test]
fn a_yes_the_hub_could_not_start_tells_the_thread_it_did_not_start() {
    let mut w = World::new();
    let build = w.thread(None, "Build");
    let long = format!("cargo test `--locked` {}\necho done", "x".repeat(300));
    let ask = raised(&w.ok(World::agent(&build), running(&build, None, &long)));
    let id = kept_job(&w, &ask.id).id.unwrap();
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    let used = hub_used(&mut w, &ask, Some("could not be done: the hub could not do it"));
    assert_eq!(used.output, Output::AnswerUsed);
    assert!(events_of(&used.events, EventKind::SettingChanged).is_empty());
    let words = told(&w, &build);
    let line = words.lines().find(|l| l.contains("did not start")).unwrap_or_else(|| panic!("{words}"));
    assert!(line.contains(&format!("The job `{id}` you asked the member for")), "{line}");
    assert!(line.contains("the member's yes could not be done: the hub could not do it"), "{line}");
    assert!(!line.contains(" his ") && !line.contains("echo done") && !line.contains("--locked`"), "{line}");
    assert!(line.contains("(`cargo test '--locked' xxx") && line.contains("\u{2026}`)"), "the command is not one short line: {line}");
    assert!(line.chars().count() < 400, "{line}");
    assert!(jobs(&w).is_empty());

    // Its id taken by another job since (the member's, under the id the
    // record minted for the ask): that id is not named again.
    let ask = raised(&w.ok(World::agent(&build), job_start(&build, None)));
    let taken = kept_job(&w, &ask.id).id.unwrap();
    w.ok(w.member(), running(&build, Some(taken.clone()), "echo mine"));
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    hub_used(&mut w, &ask, Some("was refused after a restart: that job id was already taken"));
    let words = told(&w, &build);
    let line = words.lines().rfind(|l| l.contains("did not start")).unwrap_or_else(|| panic!("{words}"));
    assert!(!line.contains(taken.as_str()), "the taken id was named as the thread's job: {line}");
    assert!(line.contains("that job id was already taken") && line.contains("another job's"), "{line}");
}

/// An answer that starts nothing names no job: one in words, one taken
/// back (never told to read a job just above "Do not act on any answer to it"); and
/// `always` is not taken on a job's ask at all.
#[test]
fn only_a_yes_names_the_job() {
    let mut w = World::new();
    let build = w.thread(None, "Build");
    let ask = raised(&w.ok(World::agent(&build), job_start(&build, None)));
    let id = kept_job(&w, &ask.id).id.unwrap();
    let always = w.refused(w.member(), answer(&ask, AnswerValue::Always { limits: Default::default() }));
    assert!(matches!(always, Rejected::Invalid { .. }), "{always:?}");
    w.ok(w.member(), answer(&ask, AnswerValue::Text { text: "Run it on Boat instead".into() }));
    let words = told(&w, &build);
    assert!(words.contains("Run it on Boat instead") && !words.contains(id.as_str()) && !words.contains("job_output"), "{words}");
    assert!(jobs(&w).is_empty());

    let ask = raised(&w.ok(World::agent(&build), job_start(&build, None)));
    let id = kept_job(&w, &ask.id).id.unwrap();
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask: ask.id.clone(), part: ask.parts[0].id.clone() }));
    // The yes waits in a message of its own (his word is never joined into
    // what carries none), and each message that tells an answer to an ask of
    // that title ends by saying it no longer holds.
    let row = w.store.find::<Thread>(build.as_str()).unwrap().unwrap();
    assert_eq!(row.queued.iter().map(|m| m.text.contains(id.as_str())).collect::<Vec<_>>(), vec![false, true], "{:?}", row.queued);
    for words in row.queued.iter().map(|m| &m.text) {
        let back = &words[words.find("took back").unwrap_or_else(|| panic!("{words}"))..];
        assert!(back.contains("Do not act on any answer to it") && !back.contains(id.as_str()) && !back.contains("job_output"), "{back}");
    }
}

/// A sandbox job asked of the member keeps its id the same way.
#[test]
fn a_sandbox_job_asked_of_the_member_keeps_its_id() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true }));
    let build = w.thread(None, "Build");
    let sandbox = JobSandbox { keep: true, ..Default::default() };
    let asked = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: build.clone(), command: "cargo test".into(), place: None, sandbox: Some(sandbox.clone()), notify_on_end: None, node: None, folder: None, if_allowed: false });
    let ask = raised(&w.ok(World::agent(&build), asked));
    let kept = kept_job(&w, &ask.id);
    let id = kept.id.clone().expect("the sandbox job's id is kept in the ask");
    assert_eq!(kept.sandbox, Some(sandbox));
    let spec = &ask.parts[0].spec;
    let PartSpec::Change { before, after, .. } = spec else { panic!("{spec:?}") };
    for words in [&ask.title, before, after] {
        assert!(!words.contains("job_"), "an id in the member's words: {words}");
    }
    w.ok(w.member(), answer(&ask, AnswerValue::Yes));
    assert!(told(&w, &build).contains(id.as_str()));
    hub_starts(&mut w, &ask, kept).unwrap();
    assert_eq!(jobs(&w)[0].id, id);
}

/// An ask kept before the job's id was: the yes gives it one, kept in the
/// ask for the hub, and tells the thread. One the hub started before the
/// id was kept (its yes said before this) is named by its start's id.
#[test]
fn an_ask_kept_before_the_id_was_still_tells_the_thread_its_job() {
    let dir = std::env::temp_dir().join(format!("pill-gated-jobs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let build = w.thread(None, "Build");
    let fresh = raised(&w.ok(World::agent(&build), job_start(&build, None)));
    let started = raised(&w.ok(World::agent(&build), job_start(&build, None)));
    // As an older record kept them: the job's id null.
    let raw = rusqlite::Connection::open(&path).unwrap();
    for ask in [&fresh, &started] {
        raw.execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].spec.of.command.args.id', NULL) WHERE id = ?", [ask.id.as_str()]).unwrap();
    }
    drop(raw);
    assert_eq!(kept_job(&w, &fresh.id).id, None);

    // Said yes now: given an id, kept for the hub, told to the thread.
    w.ok(w.member(), answer(&fresh, AnswerValue::Yes));
    let kept = kept_job(&w, &fresh.id);
    let id = kept.id.clone().expect("the yes gave the job an id");
    assert!(told(&w, &build).contains(id.as_str()), "{}", told(&w, &build));
    hub_starts(&mut w, &fresh, kept).unwrap();
    hub_used(&mut w, &fresh, None);
    assert!(jobs(&w).iter().any(|job| job.id == id));

    // Said yes before (as an older record would have), started by the hub
    // without an id: the thread is told the id its start gave.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute(
        "UPDATE r_ask SET state = 'answered', body = json_set(body, '$.parts[0].answer', json(?), '$.state', 'answered') WHERE id = ?",
        [serde_json::json!({ "value": { "kind": "yes" }, "by": w.owner, "at": w.now, "through": "the app", "on": {} }).to_string(), started.id.to_string()],
    )
    .unwrap();
    drop(raw);
    assert_eq!(kept_job(&w, &started.id).id, None);
    let kept = kept_job(&w, &started.id);
    let made = hub_starts(&mut w, &started, kept).unwrap();
    let Output::Created { row } = &made.output else { panic!("{:?}", made.output) };
    assert!(!told(&w, &build).contains(row.id.as_str()));
    hub_used(&mut w, &started, None);
    let words = told(&w, &build);
    assert!(words.contains(&format!("started as `{}`", row.id)), "{words}");
    let _ = std::fs::remove_dir_all(&dir);
}
