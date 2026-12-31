//! `threads.settle_idle`: the member's Settle idle threads, now. Every idle,
//! listed thread of one place (Home, or one live project's discussions)
//! that no auto-settle guard holds is settled at once, whatever the
//! workspace's auto-settle says, never one the member leaves out.
//!
//! - where: Home alone, or one project's discussions alone (never its task
//!   threads); an archived project is refused;
//! - auto-settle off or on, and however recently a thread spoke;
//! - `exclude` (the thread open, those with a draft) is never settled;
//! - every guard auto-settle keeps holds here too, and so do pinned,
//!   snoozed, running, parked and unlisted threads, and one the member
//!   keeps out of auto-settle (`Don't auto settle`);
//! - idle helpers go with their parent, and Restore brings them back;
//! - the output names exactly the listed threads settled.
//!
//! Run with `cargo test -p pill-record --test threads settle_idle::`.

use crate::common;

use std::collections::BTreeSet;
use std::path::PathBuf;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use rusqlite::Connection;
use serde_json::json;

struct Rec {
    w: World,
    path: PathBuf,
}

impl Rec {
    fn new(name: &str) -> Rec {
        let dir = std::env::temp_dir().join(format!("pill-settle-idle-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("record.db");
        let w = World::with(pill_record::SqliteStore::open(&path).unwrap());
        Rec { w, path }
    }

    fn sql(&self, sql: &str, params: impl rusqlite::Params) {
        Connection::open(&self.path).unwrap().execute(sql, params).unwrap();
    }

    fn set_json(&self, thread: &ThreadId, path: &str, value: serde_json::Value) {
        self.sql("UPDATE r_thread SET body = json_set(body, ?1, json(?2)) WHERE id = ?3", rusqlite::params![path, value.to_string(), thread.as_str()]);
    }

    fn set_state(&self, thread: &ThreadId, state: &str) {
        self.sql("UPDATE r_thread SET state = ?1, body = json_set(body, '$.state', ?1) WHERE id = ?2", rusqlite::params![state, thread.as_str()]);
    }

    fn row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
    }

    fn settled(&self, thread: &ThreadId) -> bool {
        self.row(thread).state == ThreadState::Archived
    }

    fn home(&mut self, title: &str) -> ThreadId {
        self.w.thread(None, title)
    }

    /// The member's Settle idle threads in `project` (None: Home), leaving
    /// out `exclude`: what it applied, and the threads it says it settled.
    fn settle(&mut self, project: Option<&ProjectId>, exclude: &[&ThreadId]) -> (Applied, BTreeSet<ThreadId>) {
        let member = self.w.member();
        let applied = self.w.ok(member, settle(project, exclude));
        let Output::ThreadsSettled { threads, titles } = &applied.output else { panic!("{:?}", applied.output) };
        let said: BTreeSet<ThreadId> = threads.iter().cloned().collect();
        assert_eq!(said.len(), threads.len(), "each named once: {threads:?}");
        // Each settled thread's title, as its row has it, and nothing else.
        for (t, title) in titles {
            assert!(said.contains(t), "a title for a thread not settled: {t}");
            assert_eq!(*title, self.row(t).title);
        }
        for t in &said {
            assert_eq!(titles.get(t).is_some(), !self.row(t).title.trim().is_empty(), "{t}: titled as its row");
        }
        (applied, said)
    }
}

fn settle(project: Option<&ProjectId>, exclude: &[&ThreadId]) -> Command {
    Command::ThreadsSettleIdle(ThreadsSettleIdle { project: project.cloned(), exclude: exclude.iter().map(|t| (*t).clone()).collect() })
}

fn set_of(threads: &[&ThreadId]) -> BTreeSet<ThreadId> {
    threads.iter().map(|t| (*t).clone()).collect()
}

fn created_id(applied: &Applied) -> String {
    match &applied.output {
        Output::Created { row } => row.id.clone(),
        Output::Raised { ask } => ask.id.to_string(),
        other => panic!("nothing made: {other:?}"),
    }
}

fn raise(thread: &ThreadId) -> AskRaise {
    AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: "Accept the terms?".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(PartKind::Approve.example()).unwrap()],
        together: false,
        brief: Brief { context: "The supplier asks whether we accept the revised delivery terms; a yes ships the spring order this week.".into(), ..Brief::default() },
        blocks: Vec::new(),
    }
}

// ------------------------------------------------------------------ where

#[test]
fn home_settles_its_idle_threads_now_with_auto_settle_off_and_names_them() {
    let mut r = Rec::new("home");
    let ws = r.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    assert_eq!(ws.auto_settle_after_ms, None, "auto-settle is off");
    let old = r.home("Old notes");
    let fresh = r.home("Just talked");
    r.set_json(&fresh, "$.last_at", json!(START));
    let warm = r.home("Warm");
    r.set_state(&warm, "warm");
    let p = r.w.project("Spring launch");
    let discussion = r.w.discussion(&p, "Plan the launch");

    let (applied, said) = r.settle(None, &[]);
    assert_eq!(said, set_of(&[&old, &fresh, &warm]), "exactly Home's idle threads");
    for t in [&old, &fresh, &warm] {
        assert!(r.settled(t), "{:?}", r.row(t).title);
    }
    assert!(!r.settled(&discussion), "a project's discussion is not Home's");
    let archived = events_of(&applied.events, EventKind::ThreadArchived);
    assert_eq!(archived.len(), 3, "{archived:?}");
    for e in archived {
        assert!(e.detail.get("reason").is_none(), "settled by the member, never auto-settled: {:?}", e.detail);
    }
    // Nothing left: settled again, it names none.
    let (_, again) = r.settle(None, &[]);
    assert!(again.is_empty(), "{again:?}");
}

#[test]
fn a_project_settles_its_discussions_alone_and_never_its_task_threads() {
    let mut r = Rec::new("project");
    r.w.ok(r.w.member(), Command::WorkspaceSetAutoSettle(SetAutoSettle { after_ms: Some(30 * DAY) }));
    let p = r.w.project("Spring launch");
    let other = r.w.project("Autumn launch");
    let discussion = r.w.discussion(&p, "Plan the launch");
    let unnamed = r.w.discussion(&p, "Unnamed");
    r.sql("UPDATE r_thread SET role = NULL, body = json_remove(body, '$.role') WHERE id = ?1", [unnamed.as_str()]);
    let task = r.w.thread(Some(&p), "Build the page");
    let elsewhere = r.w.discussion(&other, "Pricing");
    let home = r.home("Home thread");

    let (_, said) = r.settle(Some(&p), &[]);
    assert_eq!(said, set_of(&[&discussion, &unnamed]));
    assert!(r.settled(&discussion) && r.settled(&unnamed));
    assert!(!r.settled(&task), "a task thread is not listed");
    assert!(!r.settled(&elsewhere), "another project's discussion");
    assert!(!r.settled(&home), "Home is not the project");
}

#[test]
fn an_archived_project_is_refused_and_a_missing_one_is_not_found() {
    let mut r = Rec::new("archived-project");
    let p = r.w.project("Old launch");
    let discussion = r.w.discussion(&p, "Plan");
    r.sql("UPDATE r_project SET state = 'archived', body = json_set(body, '$.state', 'archived') WHERE id = ?1", [p.as_str()]);
    let member = r.w.member();
    let refused = r.w.refused(member.clone(), settle(Some(&p), &[]));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert!(!r.settled(&discussion));
    let missing: ProjectId = "prj_01JD0000000000000000000000".parse().unwrap();
    let refused = r.w.refused(member, settle(Some(&missing), &[]));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
}

#[test]
fn the_threads_left_out_are_never_settled() {
    let mut r = Rec::new("exclude");
    let open = r.home("Open now");
    let drafted = r.home("Has a draft");
    let plain = r.home("Plain");
    let (_, said) = r.settle(None, &[&open, &drafted]);
    assert_eq!(said, set_of(&[&plain]));
    assert!(!r.settled(&open) && !r.settled(&drafted));
}

#[test]
fn a_thread_asking_is_asked_of_the_member() {
    let mut r = Rec::new("asked");
    let t = r.home("Helper");
    let quiet = r.home("Quiet");
    let asked = r.w.ok(World::agent(&t), settle(None, &[]));
    let Output::Raised { ask } = asked.output else { panic!("asked of the member: {:?}", asked.output) };
    assert_eq!(ask.title, "Settle the idle threads of Home");
    assert!(!r.settled(&quiet), "not before his yes");
}

// --------------------------------------------------------- what it keeps

#[test]
fn unlisted_busy_pinned_and_snoozed_threads_stay() {
    let mut r = Rec::new("kept");
    let p = r.w.project("Spring launch");
    let pinned = r.home("Pinned");
    r.w.ok(r.w.member(), Command::ThreadPin(ThreadPin { thread: pinned.clone(), on: true }));
    let running = r.home("Running");
    r.set_state(&running, "running");
    let queued = r.home("Queued");
    r.set_state(&queued, "queued");
    let parked = r.home("Parked");
    r.set_state(&parked, "parked");
    let snoozed = r.home("Snoozed");
    r.set_json(&snoozed, "$.snoozed_until", json!(START + DAY));
    let waiting = r.home("Has a message waiting");
    r.set_json(&waiting, "$.queued", json!([{ "id": "m1", "text": "hello", "by": { "kind": "member", "member": r.w.owner }, "at": START }]));
    let routine = r.home("A routine's run");
    r.set_json(&routine, "$.origin", json!({ "kind": "routine", "routine": "rtn_01JD0000000000000000000000", "listed": true }));
    let channel = r.home("A contact's conversation");
    r.set_json(&channel, "$.origin", json!({ "kind": "channel", "channel": "iMessage", "contact": "ctc_01JD0000000000000000000000" }));
    let assistant = r.home("The assistant thread");
    r.sql("UPDATE r_workspace SET body = json_set(body, '$.assistant_thread', ?1)", [assistant.as_str()]);
    let check_in = r.w.discussion(&p, "Hive check-in");
    r.set_json(&check_in, "$.origin", json!({ "kind": "hub", "why": "Hive check-in", "hidden": true }));
    let task = r.w.thread(Some(&p), "Task");
    let plain = r.home("Plain");
    let snooze_over = r.home("Snooze over");
    r.set_json(&snooze_over, "$.snoozed_until", json!(START - MINUTE));

    let (_, said) = r.settle(None, &[]);
    assert_eq!(said, set_of(&[&plain, &snooze_over]));
    for t in [&pinned, &running, &queued, &parked, &snoozed, &waiting, &routine, &channel, &assistant] {
        assert!(!r.settled(t), "{:?} settled", r.row(t).title);
    }
    let (_, said) = r.settle(Some(&p), &[]);
    assert!(!said.contains(&check_in) && !said.contains(&task), "{said:?}");
    assert!(!r.settled(&check_in) && !r.settled(&task));
}

/// A thread the member keeps out of auto-settle (`thread.set_auto_settle`,
/// `auto_settle: false`: its `Don't auto settle`) is never swept by Settle
/// idle either, as auto-settle never would; let settle again, it goes.
#[test]
fn a_thread_kept_out_of_auto_settle_stays_until_it_may_settle_again() {
    let mut r = Rec::new("no-auto-settle");
    let kept = r.home("Kept");
    let plain = r.home("Plain");
    r.w.ok(r.w.member(), Command::ThreadSetAutoSettle(ThreadSetAutoSettle { thread: kept.clone(), auto_settle: false }));
    assert!(r.row(&kept).no_auto_settle);

    let (_, said) = r.settle(None, &[]);
    assert_eq!(said, set_of(&[&plain]), "the kept thread is not swept");
    assert!(!r.settled(&kept) && r.settled(&plain));

    r.w.ok(r.w.member(), Command::ThreadSetAutoSettle(ThreadSetAutoSettle { thread: kept.clone(), auto_settle: true }));
    let (_, said) = r.settle(None, &[]);
    assert_eq!(said, set_of(&[&kept]), "let settle again, Settle idle takes it at once");
    assert!(r.settled(&kept));
}

/// `held` is kept by its guard while a plain thread beside it settles.
fn kept_by(r: &mut Rec, project: Option<&ProjectId>, held: &ThreadId, what: &str) {
    let plain = match project {
        Some(p) => r.w.discussion(p, "Plain beside it"),
        None => r.home("Plain beside it"),
    };
    let (_, said) = r.settle(project, &[]);
    assert!(said.contains(&plain), "{what}: the plain one settles: {said:?}");
    assert!(!said.contains(held) && !r.settled(held), "{what}: settled while it stands");
}

#[test]
fn every_auto_settle_guard_keeps_its_thread() {
    // An open ask on it.
    let mut r = Rec::new("ask-on");
    let t = r.home("Asking");
    r.w.ok(World::agent(&t), Command::AskRaise(raise(&t)));
    kept_by(&mut r, None, &t, "an open ask on it");

    // An open ask put to it to answer (`for_hive`).
    let mut r = Rec::new("ask-for-hive");
    let t = r.home("Answering");
    let asker = r.home("Asker");
    let ask = created_id(&r.w.ok(World::agent(&asker), Command::AskRaise(raise(&asker))));
    r.sql("UPDATE r_ask SET body = json_set(body, '$.for_hive', ?1) WHERE id = ?2", [t.as_str(), ask.as_str()]);
    kept_by(&mut r, None, &t, "an ask put to it");

    // A job running.
    let mut r = Rec::new("job");
    let t = r.home("Building");
    let job = created_id(&r.w.ok(r.w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: t.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })));
    r.w.hub(Command::HubJobState(JobStateSet { job: JobId::parse(&job).unwrap(), state: JobState::Running, exit_code: None, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
    kept_by(&mut r, None, &t, "an active job");

    // A pending wake.
    let mut r = Rec::new("wake");
    let t = r.home("Woken later");
    r.w.ok(World::agent(&t), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: t.clone() }, due_at: Some(START + 30 * DAY), event: None }));
    kept_by(&mut r, None, &t, "a pending wake");

    // An open item it claims.
    let mut r = Rec::new("item-claim");
    let p = r.w.project("Spring launch");
    let t = r.w.discussion(&p, "Claimer");
    let outcome = r.w.outcome(&p, "Launch");
    let (item, _) = r.w.file(r.w.member(), item_under(&outcome, "Write the copy"));
    r.w.claim(&t, &item, 30 * DAY).unwrap();
    kept_by(&mut r, Some(&p), &t, "an item it claims");

    // A board watch.
    let mut r = Rec::new("watch");
    let p = r.w.project("Spring launch");
    let t = r.w.discussion(&p, "Watcher");
    r.w.ok(World::agent(&t), Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() }));
    kept_by(&mut r, Some(&p), &t, "a board watch");

    // A board schedule.
    let mut r = Rec::new("schedule");
    let p = r.w.project("Spring launch");
    let t = r.w.discussion(&p, "Scheduler");
    r.w.ok(World::agent(&t), Command::BoardSchedule(BoardScheduleArgs { channel: Some("dev/hub".into()), body: "Check in".into(), in_secs: Some(30 * 24 * 3600), ..BoardScheduleArgs::default() }));
    kept_by(&mut r, Some(&p), &t, "a board schedule");

    // A question put to it, and one it put to a peer.
    let mut r = Rec::new("peer");
    let t = r.home("Asked");
    let asker = r.home("Asker");
    r.set_json(&t, "$.peer_questions", json!([{ "id": "pq1", "from": asker, "text": "Which port?", "at": START }]));
    kept_by(&mut r, None, &t, "a question put to it");
    assert!(!r.settled(&asker), "a question it put");

    // An active helper of its own.
    let mut r = Rec::new("helper-running");
    let t = r.home("Parent");
    let helper = r.home("Helper");
    r.set_json(&helper, "$.parent", json!({ "thread": t, "as": "helper" }));
    r.set_state(&helper, "running");
    kept_by(&mut r, None, &t, "an active helper");
    assert!(!r.settled(&helper), "a running helper is never settled");
}

// --------------------------------------------------------------- helpers

#[test]
fn idle_helpers_go_with_their_parent_and_come_back_with_its_restore() {
    let mut r = Rec::new("helpers");
    let parent = r.home("Parent");
    let helper = r.home("Helper");
    let under = r.home("Its own helper");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    r.set_json(&under, "$.parent", json!({ "thread": helper, "as": "helper" }));
    r.set_state(&under, "warm");

    let (applied, said) = r.settle(None, &[]);
    assert_eq!(said, set_of(&[&parent]), "only the listed thread is named");
    assert!(r.settled(&parent) && r.settled(&helper) && r.settled(&under));
    let archived = events_of(&applied.events, EventKind::ThreadArchived);
    for h in [&helper, &under] {
        assert!(archived.iter().any(|e| e.row.id == h.as_str() && e.detail["reason"] == "auto-settled with its parent"), "{archived:?}");
    }
    // Settled by the member, it never comes back by itself; Undo (Restore)
    // brings its helpers back with it.
    r.w.tick();
    assert!(r.settled(&parent));
    r.w.now += MINUTE;
    let back = r.w.ok(r.w.member(), Command::ThreadUnarchive(OnThread { thread: parent.clone() }));
    for t in [&parent, &helper, &under] {
        assert_eq!(r.row(t).state, ThreadState::Asleep, "{:?} back", r.row(t).title);
    }
    let unarchived = events_of(&back.events, EventKind::ThreadUnarchived);
    assert_eq!(unarchived.len(), 3, "{unarchived:?}");
}

// ------------------------------------------------- whose discussion it is

#[test]
fn an_agents_discussion_the_member_never_joined_stays_until_it_is_theirs() {
    let mut r = Rec::new("agents-discussions");
    let p = r.w.project("Spring launch");
    let from_thread = r.w.discussion(&p, "Opened by a worker");
    let opener = r.home("The worker");
    r.set_json(&from_thread, "$.origin", json!({ "kind": "thread", "thread": opener }));
    let from_hub = r.w.discussion(&p, "Opened by the hub");
    r.set_json(&from_hub, "$.origin", json!({ "kind": "hub", "why": "A task finished with no discussion" }));
    let no_role = r.w.discussion(&p, "Opened by a worker, no role yet");
    r.set_json(&no_role, "$.origin", json!({ "kind": "thread", "thread": opener }));
    r.sql("UPDATE r_thread SET role = NULL, body = json_remove(body, '$.role') WHERE id = ?1", [no_role.as_str()]);
    let mine = r.w.discussion(&p, "Mine");

    let (_, said) = r.settle(Some(&p), &[]);
    assert_eq!(said, set_of(&[&mine]), "only the member's own discussion");
    for t in [&from_thread, &from_hub, &no_role] {
        assert!(!r.settled(t), "{:?}: an agent's discussion the member never joined", r.row(t).title);
    }

    // Joined (a message of the member's), or its last turn the member's: theirs now.
    r.set_json(&from_thread, "$.joined_at", json!(START));
    r.set_json(&from_hub, "$.turn_by", json!({ "kind": "member", "member": r.w.owner }));
    let (_, said) = r.settle(Some(&p), &[]);
    assert_eq!(said, set_of(&[&from_thread, &from_hub]));
    assert!(!r.settled(&no_role), "still the agents'");
}

#[test]
fn a_parent_whose_idle_helper_is_left_out_stays_with_it() {
    let mut r = Rec::new("helper-left-out");
    let parent = r.home("Parent");
    let helper = r.home("Helper open now");
    r.set_json(&helper, "$.parent", json!({ "thread": parent, "as": "helper" }));
    let plain = r.home("Plain");
    let (_, said) = r.settle(None, &[&helper]);
    assert_eq!(said, set_of(&[&plain]));
    assert!(!r.settled(&parent) && !r.settled(&helper), "neither the parent nor the helper left out");
}

#[test]
fn the_answer_names_each_settled_threads_title_and_an_untitled_one_none() {
    let mut r = Rec::new("titles");
    let titled = r.home("Quarterly notes");
    let untitled = r.home("To be cleared");
    r.set_json(&untitled, "$.title", json!(""));
    let (applied, said) = r.settle(None, &[]);
    assert_eq!(said, set_of(&[&titled, &untitled]));
    let Output::ThreadsSettled { titles, .. } = &applied.output else { panic!() };
    assert_eq!(titles.get(&titled).map(String::as_str), Some("Quarterly notes"));
    assert!(!titles.contains_key(&untitled));
    let wire = serde_json::to_value(&applied.output).unwrap();
    assert_eq!(wire["kind"], "threads_settled");
    assert_eq!(wire["titles"][titled.as_str()], "Quarterly notes");
    // None settled: no titles said at all.
    let (applied, said) = r.settle(None, &[]);
    assert!(said.is_empty());
    assert!(serde_json::to_value(&applied.output).unwrap().get("titles").is_none());
}
