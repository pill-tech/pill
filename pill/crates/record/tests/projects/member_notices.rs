//! The hub's own notices for the member (`Notice::for_member`): a standing
//! approval used where the member asked to hear of it (`rule-use:`), a
//! routine turned off that could not be asked about (`routine-failing:`),
//! a yes to a setting the hub could not finish (`setting-lost:`), a routine
//! its machine kept from running for a day, still on (`routine-infra:`), the
//! key a device signs in with replaced (`device-key:`). They stay
//! the hub's, so no thread withdraws them and *Can notify you* off never
//! skips them, but they are listed in the Inbox and never age. Every other
//! notice of the hub's is an operational alert, aged after seven days.
//!
//! Run with `cargo test -p pill-record --test projects member_notices::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::SqliteStore;

fn post(text: &str, key: &str, project: Option<&ProjectId>) -> Command {
    Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: text.into(), key: Some(key.into()), project: project.cloned(), thread: None, supersedes: Vec::new() })
}

fn notice(w: &World, id: &NoticeId) -> Notice {
    w.store.find::<Notice>(id.as_str()).unwrap().expect("the notice")
}

/// The hub's notices under the member's keys are for the member: posted in
/// a project that cannot notify, kept past seven days, and never withdrawn
/// by a thread, not even the project's Hive. Its alerts are not, and age.
/// Anyone else's notice under such a key is never for the member.
#[test]
fn the_hubs_notices_for_the_member_stay_and_its_alerts_age() {
    let mut w = World::new();
    let quiet = w.project("Client A");
    let hive = w.hive(&quiet);
    let worker = w.thread(Some(&quiet), "Clause 9");
    w.ok(
        w.member(),
        Command::ProjectSetNotifications(pill_proto::notifications::ProjectSetNotifications { project: quiet.clone(), can_notify: Some(false), agent_pings_enabled: None }),
    );

    let mut members = Vec::new();
    for key in ["rule-use:rul_x:1", "routine-failing:rtn_x:1", "setting-lost:ask_x:p1", "routine-infra:rtn_x:1", "device-key:dev_x:k1:1:00"] {
        let posted = w.hub(post("For the member.", key, Some(&quiet))).unwrap();
        assert!(matches!(posted.output, Output::Created { .. }), "{key}: {:?}", posted.output);
        let id: NoticeId = made(&posted);
        let row = notice(&w, &id);
        assert_eq!((&row.from, row.for_member), (&Actor::Hub, true), "{key}");
        members.push(id);
    }
    let mut alerts = Vec::new();
    for key in ["resource-low:res_x", "cannot-place:thr_x:1", "stuck:thr_x:1"] {
        let id: NoticeId = made(&w.hub(post("An alert.", key, Some(&quiet))).unwrap());
        assert!(!notice(&w, &id).for_member, "{key}");
        alerts.push(id);
    }
    // Anyone else's under the same key is never the member's from the hub.
    let mine: NoticeId = made(&w.ok(w.member(), post("Mine.", "rule-use:rul_y:1", None)));
    assert!(!notice(&w, &mine).for_member);

    // Kept only when true: a row without it reads as not for the member.
    let alert = serde_json::to_value(notice(&w, &alerts[0])).unwrap();
    assert!(alert.get("for_member").is_none(), "{alert}");
    let mut old = serde_json::to_value(notice(&w, &members[0])).unwrap();
    assert_eq!(old["for_member"], serde_json::json!(true));
    old.as_object_mut().unwrap().remove("for_member");
    assert!(!serde_json::from_value::<Notice>(old).unwrap().for_member, "a row from before reads as not for the member");

    // No thread withdraws one, nor supersedes it away.
    for thread in [&hive, &worker] {
        let refused = w.refused(World::agent(thread), Command::NoticeWithdraw(NoticeWithdraw { notice: members[0].clone(), note: String::new() }));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    }

    // Eight days on, the alerts have aged; the member's stay.
    w.pass(8 * DAY);
    let aged: Vec<String> = events_of(&w.tick(), EventKind::NoticeAged).iter().map(|e| e.row.id.clone()).collect();
    let mut want: Vec<String> = alerts.iter().map(|id| id.to_string()).collect();
    let mut got = aged.clone();
    want.sort();
    got.sort();
    assert_eq!(got, want);
    for id in &members {
        assert!(!notice(&w, id).past, "{id} stays");
    }
    assert!(!notice(&w, &mine).past);
    // A month on, still there; the member dismisses one.
    w.pass(30 * DAY);
    assert!(events_of(&w.tick(), EventKind::NoticeAged).is_empty());
    w.ok(w.member(), Command::NoticeDismiss(NoticeDismiss { notice: members[0].clone() }));
    assert!(notice(&w, &members[0]).past);
}

/// A workspace routine whose failing ask can't be raised where it runs
/// (its proposal was accepted in what is now a contact's conversation) is
/// told to the member in a notice instead: the hub's, for the member, kept
/// with that conversation so its name stays where it was, and it does not
/// age.
#[test]
fn a_routine_that_cannot_be_asked_about_is_told_to_the_member_with_its_thread() {
    let dir = std::env::temp_dir().join(format!("pill-member-notices-{}-{}", std::process::id(), ulid::Ulid::new()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());

    let desk = w.thread(None, "The desk");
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
    let proposal = match w.ok(World::agent(&desk), Command::RoutinePropose(create)).output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("proposing gave {other:?}"),
    };
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: proposal,
            part: "p1".into(),
            value: AnswerValue::Yes,
            through: "the app".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    let routine = w.store.all::<Routine>().unwrap().into_iter().find(|r| r.name == "Check the inbox").expect("the routine");
    assert_eq!(routine.proposed_in.as_ref(), Some(&desk));

    // The desk is now a contact's conversation: nothing of it asks the owner.
    let raw = rusqlite::Connection::open(&path).unwrap();
    let tag = serde_json::json!({ "session_context": "message_assistant", "contact_id": "ctc_01JD0000000000000000000000", "contact_name": "Noor", "contact_tier": "trusted", "line": "iMessage" });
    raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?1)) WHERE id = ?2", rusqlite::params![tag.to_string(), desk.as_str()]).unwrap();
    assert!(w.store.find::<Thread>(desk.as_str()).unwrap().unwrap().contact_conversation());

    let asks_before = w.store.all::<Ask>().unwrap().len();
    for _ in 0..ROUTINE_FAILURES_ASK {
        w.pass(MINUTE + 1);
        let started = w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.id.clone(), asked: false, cause: None })).unwrap();
        let run: RunId = made(&started);
        w.hub(Command::HubRunEnded(RunEnd {
            run,
            result: RunResult::Failed,
            counts: RunCounts::default(),
            summary: String::new(),
            error: Some("could not reach the inbox".into()),
            items: Vec::new(),
            position: None,
        }))
        .unwrap();
    }
    assert_eq!(w.store.find::<Routine>(routine.id.as_str()).unwrap().unwrap().state, RoutineState::Off);
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks_before, "no ask from a contact's conversation");

    let prefix = format!("routine-failing:{}:", routine.id);
    let told: Vec<Notice> = w.store.all::<Notice>().unwrap().into_iter().filter(|n| n.key.as_deref().is_some_and(|k| k.starts_with(&prefix))).collect();
    assert_eq!(told.len(), 1, "{told:?}");
    let told = &told[0];
    assert_eq!((&told.from, told.for_member), (&Actor::Hub, true));
    assert_eq!((told.project.as_ref(), told.thread.as_ref()), (None, Some(&desk)), "kept with the thread it was proposed in");

    w.pass(8 * DAY);
    w.tick();
    assert!(!w.store.find::<Notice>(told.id.as_str()).unwrap().unwrap().past, "never aged");
}
