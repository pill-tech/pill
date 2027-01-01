//! Hive is not one thread: every discussion the member opens in a project
//! is a Hive thread, any number at once. A discussion is named from its
//! first message; the member or Hive renames it, and Hive does not rename
//! over the member. What the project's Hive is told goes to a hidden
//! check-in, never a discussion (HM-1). Only a Hive thread asks the member:
//! a thread under one asks Hive instead, in a hidden check-in (any Hive
//! thread of the project answers), and a gate's ask, or one that names a
//! member, reaches the member raised by Hive. A Hive thread sees the
//! others.
//!
//! Run with `cargo test -p pill-record --test hive hive_threads::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn rename(thread: &ThreadId, title: &str) -> Command {
    Command::ThreadRename(ThreadRename {
        thread: thread.clone(),
        title: title.into(),
    })
}

fn send(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText {
        thread: thread.clone(),
        text: text.into(),
        mentions: Vec::new(),
        execution_target: None,
        draft: None,
    })
}

fn told(events: &[Event]) -> Vec<(ThreadId, bool, String)> {
    events_of(events, EventKind::HiveTold)
        .into_iter()
        .map(|e| {
            (
                e.detail["thread"].as_str().unwrap().parse().unwrap(),
                e.detail["opened"].as_bool().unwrap(),
                e.detail["why"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// Whether a thread is a hidden check-in.
fn hidden(w: &World, thread: &ThreadId) -> bool {
    row(w, thread).origin.is_hidden_hub()
}

/// The project's current hidden check-in.
fn check_in(w: &World, project: &ProjectId) -> ThreadId {
    let id = w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in.expect("a check-in");
    assert!(hidden(w, &id));
    id
}

/// The lines the hub told a thread that no turn has taken yet.
fn told_lines(w: &World, thread: &ThreadId) -> Vec<String> {
    row(w, thread)
        .queued
        .iter()
        .filter(|m| m.id.starts_with(pill_record::TOLD))
        .flat_map(|m| m.text.lines().filter_map(|l| l.strip_prefix("- ")).map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

fn question(thread: &ThreadId, title: &str) -> AskRaise {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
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
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    }
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("raising gave {other:?}"),
    }
}

fn text(words: &str) -> AnswerValue {
    AnswerValue::Text { text: words.into() }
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
        through: "the thread".into(),
        note: String::new(),
        expect_rev: None,
    })
}

/// The member opens two discussions in the spring launch at once: both are
/// Hive. One he starts with no title is named from his first message; Hive
/// renames it; once the member names it himself Hive does not rename it.
#[test]
fn every_discussion_is_hive_and_is_named_from_its_first_message() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    let first = w.discussion(&launch, "");
    let second = w.discussion(&launch, "The press list");
    for thread in [&first, &second] {
        assert_eq!(row(&w, thread).role, Some(hive_role.clone()));
    }
    assert_eq!(
        (row(&w, &first).title.as_str(), row(&w, &first).named_by),
        ("", NamedBy::Auto)
    );
    assert_eq!(row(&w, &second).named_by, NamedBy::Member);

    w.ok(
        w.member(),
        send(
            &first,
            "Plan the spring launch with the agency, the printers and everyone who has to sign off on the budget\nand more",
        ),
    );
    let named = row(&w, &first);
    assert_eq!(named.named_by, NamedBy::Auto);
    assert!(
        named.title.starts_with("Plan the spring launch"),
        "{}",
        named.title
    );
    assert!(named.title.chars().count() <= 60 && named.title.ends_with('…'));
    // A second message does not rename it.
    w.ok(w.member(), send(&first, "Also the website"));
    assert_eq!(row(&w, &first).title, named.title);

    // Hive renames; the member renames; then Hive does not.
    w.ok(World::agent(&first), rename(&first, "Launch plan"));
    assert_eq!(row(&w, &first).named_by, NamedBy::Hive);
    w.ok(w.member(), rename(&first, "Spring launch plan"));
    assert_eq!(row(&w, &first).named_by, NamedBy::Member);
    let refused = w.refused(World::agent(&first), rename(&first, "Plan"));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused}");
    assert!(matches!(
        w.refused(w.member(), rename(&first, " ")),
        Rejected::Invalid { .. }
    ));
    // A thread an agent names is named by Hive.
    let mut started = new_thread(Some(&launch), "Draft the release");
    started.role = Some(w.project_role(&launch, ProjectRole::Workhorse));
    let started: ThreadId = made(&w.ok(World::agent(&second), Command::ThreadCreate(started)));
    assert_eq!(row(&w, &started).named_by, NamedBy::Hive);
}

/// What Hive is told goes to a hidden check-in, never the discussion the
/// work came from (HM-1): a lapsed lease of a thread Hive started there, an
/// item its holder says is stuck, a wake on an item nobody holds. A
/// contact's message goes there too: no discussion is opened for it.
#[test]
fn hive_is_told_in_a_hidden_check_in_never_the_discussion_the_work_came_from() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let press = w.outcome(&launch, "Press kit ready");
    let talk = w.discussion(&launch, "The press kit");
    let other = w.discussion(&launch, "The budget");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let mut kit = new_thread(Some(&launch), "Write the kit");
    kit.role = Some(workhorse.clone());
    let kit: ThreadId = made(&w.ok(World::agent(&talk), Command::ThreadCreate(kit)));
    let to_check_in = |w: &World, said: &[(ThreadId, bool, String)], why: &str| {
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(hidden(w, &said[0].0), "{said:?}");
        assert!(said[0].0 != talk && said[0].0 != other);
        assert_eq!(said[0].2, why);
        assert!(told_lines(w, &said[0].0).iter().any(|l| l == why), "{:?}", told_lines(w, &said[0].0));
    };

    // A lease lapses.
    let (item, _) = w.file(World::agent(&kit), item_under(&press, "The photos"));
    w.claim(&kit, &item, 60_000).unwrap();
    w.pass(61_000);
    let events = w.tick();
    to_check_in(&w, &told(&events), "A lease lapsed: The photos");
    // Its holder says it is stuck.
    w.claim(&kit, &item, 60_000).unwrap();
    let stuck = w.ok(
        World::agent(&kit),
        Command::ItemStuck(ItemStuck {
            retention_sources: Default::default(),
            item: item.clone(),
            reason: "The photographer has not sent them".into(),
            epoch: None,
        }),
    );
    to_check_in(&w, &told(&stuck.events), "Stuck: The photos");
    // Hive saying it is stuck tells nobody.
    let (said, _) = w.file(World::agent(&other), item_under(&press, "The quotes"));
    let quiet = w.ok(
        World::agent(&other),
        Command::ItemStuck(ItemStuck {
            retention_sources: Default::default(),
            item: said.clone(),
            reason: "Nobody answers".into(),
            epoch: None,
        }),
    );
    assert!(told(&quiet.events).is_empty());
    // A wake on an item nobody holds.
    let (open, _) = w.file(World::agent(&other), item_under(&press, "The captions"));
    w.ok(
        World::agent(&other),
        Command::WakeSet(WakeSet {
            id: None,
            target: WakeTarget::Item { item: open.clone() },
            due_at: Some(w.now + 1_000),
            event: None,
        }),
    );
    w.pass(2_000);
    let woken = told(&w.tick());
    to_check_in(&w, &woken, "Woken: The captions");

    // A contact's message: told to the check-in, the next one too; no
    // discussion is opened for the channel.
    let message = |n: u32| {
        let mut file = item_under(&press, &format!("A reply from the printer {n}"));
        file.source = Some(SourceOf::Message {
            channel: "email".into(),
            message: format!("m{n}"),
        });
        Command::ItemFile(file)
    };
    // Each is a task of its own, filed with nobody on it: its worker hears
    // of the message, and of the task to place, in one (HM-2).
    let of_message = |events: &[Event]| {
        let all = told(events);
        assert!(all.iter().all(|(to, _, _)| *to == all[0].0), "{all:?}");
        all.into_iter().filter(|(_, _, why)| why == "A message on email").collect::<Vec<_>>()
    };
    let first = w.hub(message(1)).unwrap();
    let said = of_message(&first.events);
    to_check_in(&w, &said, "A message on email");
    let second = w.hub(message(2)).unwrap();
    let again = of_message(&second.events);
    to_check_in(&w, &again, "A message on email");
    assert!(again[0].1 && again[0].0 != said[0].0, "{again:?}");
    assert!(
        !w.store.all::<Thread>().unwrap().iter().any(|t| matches!(&t.origin, ThreadOrigin::Hub { hidden: false, .. })),
        "no discussion opened"
    );
    // Neither discussion was told any of it.
    for discussion in [&talk, &other] {
        assert!(told_lines(&w, discussion).is_empty(), "{:?}", told_lines(&w, discussion));
    }
}

/// Only a Hive thread asks the member. The thread that writes the kit,
/// and the one it started to check the quotes, ask Hive in a hidden
/// check-in, never the discussion that started them (HM-1); that
/// discussion may answer, or another of the project, but another project's
/// Hive and a thread that is not Hive may not, and Hive does not give a
/// standing approval. A spend and a gate's ask reach the member, raised by
/// Hive. Outside a project, the thread at the top asks the member.
#[test]
fn a_thread_under_hive_asks_hive_and_hive_asks_the_member() {
    let mut w = World::new();
    let member = w.member().member().cloned().unwrap();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let other = w.discussion(&launch, "The budget");
    let fair = w.project("Autumn fair");
    let elsewhere = w.discussion(&fair, "The stalls");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let start = |by: &ThreadId, title: &str| {
        let mut thread = new_thread(Some(&launch), title);
        thread.role = Some(workhorse.clone());
        (World::agent(by), Command::ThreadCreate(thread))
    };
    let (by, create) = start(&talk, "Write the kit");
    let kit: ThreadId = made(&w.ok(by, create));
    let (by, create) = start(&kit, "Check the quotes");
    let quotes: ThreadId = made(&w.ok(by, create));

    // Hive's own question goes to the member.
    let own = raised(&w.ok(
        World::agent(&talk),
        Command::AskRaise(question(&talk, "Which printer?")),
    ));
    assert_eq!((own.for_hive.as_ref(), own.via.as_ref()), (None, None));
    // A question from under it goes to a hidden check-in, two levels down
    // as well, never to the discussion.
    let asked = raised(&w.ok(
        World::agent(&kit),
        Command::AskRaise(question(&kit, "Matte or gloss?")),
    ));
    let hive = check_in(&w, &launch);
    assert_eq!(asked.for_hive, Some(hive.clone()));
    let deep = raised(&w.ok(
        World::agent(&quotes),
        Command::AskRaise(question(&quotes, "Which quote?")),
    ));
    assert_eq!(deep.for_hive, Some(hive.clone()));
    assert!(told_lines(&w, &talk).is_empty(), "{:?}", told_lines(&w, &talk));
    assert!(told_lines(&w, &hive).iter().any(|l| l == "A question from Write the kit"));
    // The member does not see it, and does not answer it.
    let needs: Vec<AskId> = w
        .store
        .needs(&member)
        .unwrap()
        .into_iter()
        .map(|need| need.ask.id)
        .collect();
    assert!(needs.contains(&own.id) && !needs.contains(&asked.id) && !needs.contains(&deep.id));
    assert!(matches!(
        w.refused(w.member(), answer(&asked.id, text("Matte"))),
        Rejected::NotAllowed { .. }
    ));
    // Another project's Hive does not answer it, nor a thread that is not
    // Hive, the asker among them.
    for not_hive in [&elsewhere, &quotes, &kit] {
        assert!(matches!(
            w.refused(World::agent(not_hive), answer(&asked.id, text("Matte"))),
            Rejected::NotAllowed { .. }
        ));
    }
    w.ok(World::agent(&talk), answer(&asked.id, text("Matte")));
    let answered = w.ask(&asked.id);
    assert_eq!(answered.state, AskState::Answered);
    let given = answered.parts[0].answer.as_ref().unwrap();
    assert_eq!(
        (given.by.as_ref(), given.hive.as_ref()),
        (None, Some(&talk))
    );
    // Another discussion of the project may answer it too.
    assert!(matches!(
        w.refused(World::agent(&elsewhere), answer(&deep.id, text("The second"))),
        Rejected::NotAllowed { .. }
    ));
    w.ok(World::agent(&other), answer(&deep.id, text("The second")));
    let answered = w.ask(&deep.id);
    assert_eq!(answered.state, AskState::Answered);
    let given = answered.parts[0].answer.as_ref().unwrap();
    assert_eq!(
        (given.by.as_ref(), given.hive.as_ref()),
        (None, Some(&other))
    );
    // Hive does not answer the member's own question.
    assert!(matches!(
        w.refused(World::agent(&other), answer(&own.id, text("The local one"))),
        Rejected::NotAllowed { .. }
    ));

    // A standing approval is the member's to give, not Hive's.
    let mut approve = question(&kit, "Reorder the paper when it runs low?");
    let mut spec = PartKind::Approve.example();
    spec["id"] = "p1".into();
    approve.parts = vec![serde_json::from_value(spec).unwrap()];
    let approve = raised(&w.ok(World::agent(&kit), Command::AskRaise(approve)));
    assert_eq!(approve.for_hive, Some(hive.clone()));
    let always = AnswerValue::Always {
        limits: Limits::default(),
    };
    let refused = w.refused(World::agent(&talk), answer(&approve.id, always));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused}");
    w.ok(World::agent(&talk), answer(&approve.id, AnswerValue::Yes));

    // A spend and a gate's ask reach the member, by way of the Hive thread
    // that started the asker (`via`). No Hive is told of them, and no
    // check-in is opened or woken: only the member answers them.
    let mut spend = question(&kit, "Pay for the print run?");
    let mut spec = PartKind::Spend.example();
    spec["id"] = "p1".into();
    spend.parts = vec![serde_json::from_value(spec).unwrap()];
    let (talk_waits, hive_waits) = (row(&w, &talk).queued.len(), row(&w, &hive).queued.len());
    let applied = w.ok(World::agent(&kit), Command::AskRaise(spend));
    assert!(told(&applied.events).is_empty(), "{:?}", told(&applied.events));
    let spend = raised(&applied);
    assert_eq!(
        (spend.for_hive.as_ref(), spend.via.as_ref()),
        (None, Some(&talk))
    );
    assert!(matches!(
        w.refused(World::agent(&talk), answer(&spend.id, AnswerValue::Yes)),
        Rejected::NotAllowed { .. }
    ));
    let mut gated = question(&kit, "May it spend on the print run?");
    gated.gate = Some("spends".into());
    let applied = w.ok(World::agent(&kit), Command::AskRaise(gated));
    assert!(told(&applied.events).is_empty(), "{:?}", told(&applied.events));
    let gated = raised(&applied);
    assert_eq!(
        (gated.for_hive.as_ref(), gated.via.as_ref()),
        (None, Some(&talk))
    );
    assert_eq!((row(&w, &talk).queued.len(), row(&w, &hive).queued.len()), (talk_waits, hive_waits), "no Hive thread woken");
    let needs: Vec<AskId> = w
        .store
        .needs(&member)
        .unwrap()
        .into_iter()
        .map(|need| need.ask.id)
        .collect();
    assert!(needs.contains(&gated.id) && needs.contains(&spend.id));

    // An open question, and the discussion that started its asker is
    // archived: any discussion of the project may still answer it.
    let pending = raised(&w.ok(
        World::agent(&kit),
        Command::AskRaise(question(&kit, "Which font?")),
    ));
    assert_eq!(pending.for_hive, Some(hive.clone()));
    w.ok(
        w.member(),
        Command::ThreadArchive(OnThread {
            thread: talk.clone(),
        }),
    );
    assert!(matches!(
        w.refused(World::agent(&elsewhere), answer(&pending.id, text("Serif"))),
        Rejected::NotAllowed { .. }
    ));
    w.ok(World::agent(&other), answer(&pending.id, text("Serif")));
    let answered = w.ask(&pending.id);
    assert_eq!(answered.state, AskState::Answered);
    assert_eq!(answered.parts[0].answer.as_ref().unwrap().hive.as_ref(), Some(&other));
    let orphan = raised(&w.ok(
        World::agent(&kit),
        Command::AskRaise(question(&kit, "Who signs off?")),
    ));
    let opened = orphan.for_hive.clone().expect("a Hive thread to ask");
    assert!(opened != talk && opened != other);
    assert!(hidden(&w, &opened), "a hidden check-in, never a discussion opened for it");
    // That check-in is removed with the question open: the question stays
    // the project's, and a discussion of it may answer.
    w.ok(
        w.member(),
        Command::ThreadRemove(OnThread { thread: opened.clone() }.into()),
    );
    assert!(w.store.find::<Thread>(opened.as_str()).unwrap().is_none());
    assert_eq!(w.ask(&orphan.id).state, AskState::Open);
    assert!(matches!(
        w.refused(World::agent(&elsewhere), answer(&orphan.id, text("The editor"))),
        Rejected::NotAllowed { .. }
    ));
    w.ok(World::agent(&other), answer(&orphan.id, text("The editor")));
    assert_eq!(w.ask(&orphan.id).state, AskState::Answered);

    // Outside a project the top thread asks the member; one it started
    // asks it.
    let loose = w.thread(None, "Plan a trip");
    let sub = new_thread(None, "Find a hotel");
    let sub: ThreadId = made(&w.ok(World::agent(&loose), Command::ThreadCreate(sub)));
    let top = raised(&w.ok(
        World::agent(&loose),
        Command::AskRaise(question(&loose, "Which dates?")),
    ));
    assert_eq!(top.for_hive, None);
    let below = raised(&w.ok(
        World::agent(&sub),
        Command::AskRaise(question(&sub, "Sea view?")),
    ));
    assert_eq!(below.for_hive, Some(loose));
}

/// A store on disk, so a test can add a second member to it.
fn on_disk(name: &str) -> (World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "pill-hive-{name}-{}-{}",
        std::process::id(),
        ulid::Ulid::new()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (
        World::with(pill_record::SqliteStore::open(&path).expect("the store opens")),
        path,
    )
}

/// A second member of the workspace, who is not its owner.
fn guest(w: &World, path: &std::path::Path) -> MemberId {
    let id = MemberId::from_ulid(ulid::Ulid::new());
    let raw = rusqlite::Connection::open(path).unwrap();
    raw.execute(
        "INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) \
         SELECT ?1, rev, created_rev, 0, json_set(body, '$.id', ?1, '$.role', 'member', '$.name', 'Guest'), revoked FROM r_member WHERE id = ?2",
        rusqlite::params![id.as_str(), w.owner.as_str()],
    )
    .unwrap();
    id
}

/// A thread under Hive that names a member in `to` asks that member
/// directly, however deep it is: the ask reaches their Needs you with the
/// Hive thread above as `via`, Hive is not told of it (nor is a discussion
/// opened for it when none is live), only that member answers it (not
/// another member, not Hive), and a blocking one holds the thread until
/// they answer, then wakes it. Left out, its question is Hive's, as before,
/// and a gated item does not make it the member's.
#[test]
fn a_thread_that_names_a_member_asks_that_member() {
    let (mut w, path) = on_disk("named");
    let member = w.member().member().cloned().unwrap();
    let guest = guest(&w, &path);
    let launch = w.project("Spring launch");
    let press = w.outcome(&launch, "Press kit ready");
    let talk = w.discussion(&launch, "The press kit");
    let other = w.discussion(&launch, "The budget");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let start = |by: &ThreadId, title: &str| {
        let mut thread = new_thread(Some(&launch), title);
        thread.role = Some(workhorse.clone());
        (World::agent(by), Command::ThreadCreate(thread))
    };
    let (by, create) = start(&talk, "Write the kit");
    let kit: ThreadId = made(&w.ok(by, create));
    let (by, create) = start(&kit, "Check the quotes");
    let quotes: ThreadId = made(&w.ok(by, create));
    let needs = |w: &World, of: &MemberId| -> Vec<AskId> {
        w.store
            .needs(of)
            .unwrap()
            .into_iter()
            .map(|need| need.ask.id)
            .collect()
    };
    let to = |thread: &ThreadId, title: &str, whom: &MemberId| {
        let mut ask = question(thread, title);
        ask.to = Some(whom.clone());
        ask.blocking = true;
        Command::AskRaise(ask)
    };

    let launch_threads = |w: &World| {
        w.store
            .all::<Thread>()
            .unwrap()
            .into_iter()
            .filter(|t| t.project.as_ref() == Some(&launch))
            .count()
    };
    let wanted = |w: &mut World, thread: &ThreadId| {
        w.hub(Command::HubTurnWanted(TurnWanted {
            thread: thread.clone(),
            person_waiting: false,
            move_up_only_if_queued: false,
        }))
        .map(|applied| applied.output)
    };
    let told_line = |w: &World, thread: &ThreadId| {
        row(w, thread)
            .queued
            .iter()
            .rev()
            .find(|m| m.id.starts_with(pill_record::TOLD) && matches!(m.by, Actor::Hub))
            .map(|m| m.text.clone())
    };

    for asker in [&kit, &quotes] {
        let queued = row(&w, &talk).queued.clone();
        let threads = launch_threads(&w);
        let applied = w.ok(World::agent(asker), to(asker, "Which brand colour?", &member));
        // Hive is not told, woken or given a discussion for it.
        assert!(told(&applied.events).is_empty(), "{:?}", told(&applied.events));
        assert_eq!(row(&w, &talk).queued, queued);
        assert_eq!(launch_threads(&w), threads);
        let asked = raised(&applied);
        assert_eq!(
            (asked.for_hive.as_ref(), asked.via.as_ref(), asked.to.as_ref()),
            (None, Some(&talk), Some(&member))
        );
        assert!(asked.blocking);
        assert!(needs(&w, &member).contains(&asked.id));
        // Not another member's, and not Hive's, any of its threads.
        assert!(matches!(
            w.refused(
                Actor::Member { member: guest.clone() },
                answer(&asked.id, text("Red"))
            ),
            Rejected::NotAllowed { .. }
        ));
        for hive in [&talk, &other] {
            let refused = w.refused(World::agent(hive), answer(&asked.id, text("Red")));
            assert!(
                matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("for the member")),
                "{refused}"
            );
        }
        assert_eq!(w.ask(&asked.id).state, AskState::Open);
        // Blocking: the asker takes no turn until the member answers.
        let held = wanted(&mut w, asker);
        assert!(matches!(&held, Ok(Output::Blocked { ask }) if *ask == asked.id), "{held:?}");
        w.ok(w.member(), answer(&asked.id, text("Blue")));
        // Answered, it is told and takes its turn.
        let line = told_line(&w, asker).expect("the asker is told");
        assert!(line.contains("Which brand colour?") && line.contains("Blue"), "{line}");
        let freed = wanted(&mut w, asker);
        assert!(matches!(freed, Ok(Output::Started | Output::Queued { .. })), "{freed:?}");
        let answered = w.ask(&asked.id);
        assert_eq!(answered.state, AskState::Answered);
        let given = answered.parts[0].answer.as_ref().unwrap();
        assert_eq!((given.by.as_ref(), given.hive.as_ref()), (Some(&member), None));
        assert!(!needs(&w, &member).contains(&asked.id));
    }

    // Named for the guest: theirs alone, in their Needs you and not the
    // owner's, and the owner's not in theirs.
    let mut mine = question(&quotes, "Your sign-off?");
    mine.to = Some(member.clone());
    let mine = raised(&w.ok(World::agent(&quotes), Command::AskRaise(mine)));
    let mut theirs = question(&quotes, "Your logo file?");
    theirs.to = Some(guest.clone());
    let theirs = raised(&w.ok(World::agent(&quotes), Command::AskRaise(theirs)));
    assert_eq!(
        (theirs.for_hive.as_ref(), theirs.via.as_ref()),
        (None, Some(&talk))
    );
    let (owners, guests) = (needs(&w, &member), needs(&w, &guest));
    assert!(owners.contains(&mine.id) && !owners.contains(&theirs.id));
    assert!(guests.contains(&theirs.id) && !guests.contains(&mine.id));
    w.ok(w.member(), answer(&mine.id, text("Signed")));
    assert!(matches!(
        w.refused(w.member(), answer(&theirs.id, text("Here"))),
        Rejected::NotAllowed { .. }
    ));
    w.ok(
        Actor::Member { member: guest.clone() },
        answer(&theirs.id, text("Attached")),
    );
    assert_eq!(w.ask(&theirs.id).state, AskState::Answered);

    // Left out, the question is Hive's, even about an item behind a gate,
    // and the member does not see it. About one of the project's own items,
    // it is told as that item's (CB-3D): the hidden worker in its scope.
    let mut gated = item_under(&press, "The print run");
    gated.gate = vec!["spends".into()];
    let (item, _) = w.file(World::agent(&kit), gated);
    assert_eq!(w.item(&item).gate, ["spends"]);
    let mut plain = question(&kit, "Matte or gloss?");
    plain.item = Some(item.clone());
    plain.blocking = true;
    let plain = raised(&w.ok(World::agent(&kit), Command::AskRaise(plain)));
    let for_hive = plain.for_hive.clone().expect("Hive's");
    assert!(hidden(&w, &for_hive));
    assert_eq!(row(&w, &for_hive).origin.hub_scope(), Some(&ReactionScope::Item { item: item.clone() }));
    assert_eq!((plain.via.as_ref(), plain.to.as_ref()), (None, None));
    assert!(!needs(&w, &member).contains(&plain.id));
    assert!(matches!(
        w.refused(w.member(), answer(&plain.id, text("Matte"))),
        Rejected::NotAllowed { .. }
    ));
    w.ok(World::agent(&talk), answer(&plain.id, text("Matte")));
    assert_eq!(w.ask(&plain.id).state, AskState::Answered);

    // A Hive thread naming the member asks them as before, through nobody.
    let own = raised(&w.ok(World::agent(&talk), to(&talk, "Which printer?", &member)));
    assert_eq!((own.for_hive.as_ref(), own.via.as_ref()), (None, None));
    assert!(needs(&w, &member).contains(&own.id));

    // With no live Hive thread above, it still reaches the member, through
    // nobody, and no discussion is opened for it.
    w.ok(
        w.member(),
        Command::ThreadArchive(OnThread {
            thread: talk.clone(),
        }),
    );
    let threads = launch_threads(&w);
    let applied = w.ok(World::agent(&quotes), to(&quotes, "Which paper?", &member));
    assert!(told(&applied.events).is_empty());
    assert_eq!(launch_threads(&w), threads);
    let orphan = raised(&applied);
    assert_eq!((orphan.for_hive.as_ref(), orphan.via.as_ref()), (None, None));
    assert!(needs(&w, &member).contains(&orphan.id));
}

/// An ask about another project's item is that project's: raised to its
/// Hive, any Hive thread of that project may answer it, and the asking
/// project's Hive may not. Named for a member, it reaches them, and neither
/// project's Hive is told; `via` is the outcome's keeper only while it is
/// live.
#[test]
fn an_ask_about_another_projects_item_is_answered_by_any_of_its_hive() {
    let mut w = World::new();
    let member = w.member().member().cloned().unwrap();
    let marketing = w.project("Marketing");
    let engineering = w.project("Engineering");
    let launch = w.outcome(&marketing, "The launch");
    let (post, _) = w.file(w.member(), item_under(&launch, "Launch post approved"));
    let page = w.thread(Some(&engineering), "Build the launch page");
    let eng_hive = w.hive(&engineering);
    let about = |to: Option<&MemberId>| {
        let mut ask = question(&page, "May the launch post name the partner?");
        ask.item = Some(post.clone());
        ask.to = to.cloned();
        Command::AskRaise(ask)
    };

    let asked = raised(&w.ok(World::agent(&page), about(None)));
    assert_eq!(asked.project.as_ref(), Some(&marketing));
    let hive = asked.for_hive.clone().expect("for Marketing's Hive");
    assert_eq!(row(&w, &hive).project.as_ref(), Some(&marketing));
    // A second Marketing discussion answers; Engineering's Hive may not.
    let second = w.discussion(&marketing, "The partner");
    assert_ne!(second, hive);
    assert!(matches!(
        w.refused(World::agent(&eng_hive), answer(&asked.id, text("Yes"))),
        Rejected::NotAllowed { .. }
    ));
    w.ok(World::agent(&second), answer(&asked.id, text("Yes, by name")));
    let answered = w.ask(&asked.id);
    assert_eq!(answered.state, AskState::Answered);
    assert_eq!(answered.parts[0].answer.as_ref().unwrap().hive.as_ref(), Some(&second));

    // Named for the member: nobody is told, and with no keeper there is no
    // `via`.
    let applied = w.ok(World::agent(&page), about(Some(&member)));
    assert!(told(&applied.events).is_empty());
    let named = raised(&applied);
    assert_eq!(named.project.as_ref(), Some(&marketing));
    assert_eq!((named.for_hive.as_ref(), named.via.as_ref()), (None, None));
    assert!(w.store.needs(&member).unwrap().iter().any(|need| need.ask.id == named.id));
}

/// A thread whose role only reads runs in the member's own folder, so its
/// harness's ask for leave to act (a command, a file change) goes to the
/// member, raised by Hive, even with no gate; Hive cannot give it. Its
/// other questions still go to Hive, and a thread that edits (in a
/// worktree of its own) still asks Hive for leave.
#[test]
fn a_readers_ask_for_leave_goes_to_the_member() {
    let mut w = World::new();
    let member = w.member().member().cloned().unwrap();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let reader = w.role("reader", |role| role.reads_only = true);
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let start = |role: &RoleId, title: &str| {
        let mut thread = new_thread(Some(&launch), title);
        thread.role = Some(role.clone());
        (World::agent(&talk), Command::ThreadCreate(thread))
    };
    let (by, create) = start(&reader, "Read the kit");
    let reads: ThreadId = made(&w.ok(by, create));
    let (by, create) = start(&workhorse, "Write the kit");
    let edits: ThreadId = made(&w.ok(by, create));
    // As the hub raises a harness's approval: no gate, one Approve part.
    let leave = |thread: &ThreadId| {
        let mut ask = question(thread, "Run `rm -rf build`?");
        let mut spec = PartKind::Approve.example();
        spec["id"] = "p1".into();
        ask.parts = vec![serde_json::from_value(spec).unwrap()];
        Command::AskRaise(ask)
    };

    let applied = w.hub(leave(&reads)).unwrap();
    assert!(told(&applied.events).is_empty(), "a reader's leave is the member's: no Hive told {:?}", told(&applied.events));
    let asked = raised(&applied);
    assert_eq!(asked.gate, None);
    assert_eq!(
        (asked.for_hive.as_ref(), asked.via.as_ref()),
        (None, Some(&talk))
    );
    let needs: Vec<AskId> = w
        .store
        .needs(&member)
        .unwrap()
        .into_iter()
        .map(|need| need.ask.id)
        .collect();
    assert!(needs.contains(&asked.id));
    assert!(matches!(
        w.refused(World::agent(&talk), answer(&asked.id, AnswerValue::Yes)),
        Rejected::NotAllowed { .. }
    ));
    w.ok(w.member(), answer(&asked.id, AnswerValue::Yes));
    let answered = w.ask(&asked.id);
    assert_eq!(answered.state, AskState::Answered);
    assert_eq!(answered.parts[0].answer.as_ref().unwrap().hive, None);

    // Its plain question is Hive's, as any thread's under Hive.
    let plain = raised(&w.ok(
        World::agent(&reads),
        Command::AskRaise(question(&reads, "Which section first?")),
    ));
    assert_eq!(
        (plain.for_hive.as_ref(), plain.via.as_ref()),
        (Some(&check_in(&w, &launch)), None)
    );

    // A thread that edits asks Hive for leave, as before.
    let edit = raised(&w.hub(leave(&edits)).unwrap());
    assert_eq!(
        (edit.for_hive.as_ref(), edit.via.as_ref()),
        (Some(&check_in(&w, &launch)), None)
    );
    w.ok(World::agent(&talk), answer(&edit.id, AnswerValue::Yes));
}

/// One started to edit the folder named for it itself (`worktree: false`) has
/// no worktree of its own either: its leave to act there is the member's,
/// and so is that of a helper its harness starts, whose row says nothing of
/// it. Its plain question is still Hive's.
#[test]
fn leave_to_act_in_a_folder_edited_in_place_is_the_members() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let mut create = new_thread(Some(&launch), "Fix the kit in place");
    create.folder = Some("/Users/owner/code/kit".into());
    create.worktree = Some(false);
    let edits: ThreadId = made(&w.ok(World::agent(&talk), Command::ThreadCreate(create)));
    assert!(row(&w, &edits).shares_folder, "the premise");
    w.hub(Command::HubTurnWanted(TurnWanted { thread: edits.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let wanted = HelperWanted { id: None, parent: edits.clone(), title: "Look it up".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    let helper: ThreadId = made(&w.hub(Command::HubHelperWanted(wanted)).unwrap());
    assert!(!row(&w, &helper).shares_folder, "the premise: a helper's row does not say");
    for thread in [&edits, &helper] {
        let mut ask = question(thread, "Run `rm -rf build`?");
        let mut spec = PartKind::Approve.example();
        spec["id"] = "p1".into();
        ask.parts = vec![serde_json::from_value(spec).unwrap()];
        let applied = w.hub(Command::AskRaise(ask)).unwrap();
        assert!(told(&applied.events).is_empty(), "no Hive told: {:?}", told(&applied.events));
        let asked = raised(&applied);
        assert_eq!(asked.for_hive, None, "{thread}");
        assert!(matches!(w.refused(World::agent(&talk), answer(&asked.id, AnswerValue::Yes)), Rejected::NotAllowed { .. }));
        w.ok(w.member(), answer(&asked.id, AnswerValue::Yes));
        assert_eq!(w.ask(&asked.id).state, AskState::Answered);
    }
    let plain = raised(&w.ok(World::agent(&edits), Command::AskRaise(question(&edits, "Which section first?"))));
    assert_eq!(plain.for_hive.as_ref(), Some(&check_in(&w, &launch)));
}

/// A Hive thread sees the project's other Hive threads: their subjects,
/// the threads they started and what those hold.
#[test]
fn a_hive_thread_sees_the_others() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let press = w.outcome(&launch, "Press kit ready");
    let talk = w.discussion(&launch, "The press kit");
    let other = w.discussion(&launch, "The budget");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let mut kit = new_thread(Some(&launch), "Write the kit");
    kit.role = Some(workhorse.clone());
    let kit: ThreadId = made(&w.ok(World::agent(&talk), Command::ThreadCreate(kit)));
    let mut check = new_thread(Some(&launch), "Check it");
    check.role = Some(workhorse);
    let check: ThreadId = made(&w.ok(World::agent(&kit), Command::ThreadCreate(check)));
    let (item, _) = w.file(World::agent(&kit), item_under(&press, "The photos"));
    w.claim(&check, &item, 60_000).unwrap();

    let seen = w.store.hive_threads(&launch).unwrap();
    let ids: Vec<&ThreadId> = seen.iter().map(|h| &h.thread).collect();
    assert_eq!(ids, [&talk, &other]);
    assert_eq!(seen[0].title, "The press kit");
    assert_eq!(seen[0].helpers, [kit.clone(), check.clone()]);
    assert_eq!(seen[0].holds, std::slice::from_ref(&item));
    assert!(seen[1].helpers.is_empty() && seen[1].holds.is_empty());
}

/// A hidden check-in is listed among them only while it holds work or has
/// threads under it, and says it is one; a discussion's own entry says
/// nothing of it.
#[test]
fn a_hidden_check_in_that_holds_work_says_it_is_one() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let press = w.outcome(&launch, "Press kit ready");
    let talk = w.discussion(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let mut kit = new_thread(Some(&launch), "Write the kit");
    kit.role = Some(workhorse.clone());
    let kit: ThreadId = made(&w.ok(World::agent(&talk), Command::ThreadCreate(kit)));
    w.ok(World::agent(&kit), Command::AskRaise(question(&kit, "Matte or gloss?")));
    let hive = check_in(&w, &launch);
    let listed = |w: &World| w.store.hive_threads(&launch).unwrap();

    // Neither holding work nor over a thread: left out. The discussion's
    // entry is, byte for byte, what it was before the marker.
    let seen = listed(&w);
    assert_eq!(seen.iter().map(|h| &h.thread).collect::<Vec<_>>(), [&talk]);
    let state = serde_json::to_string(&seen[0].state).unwrap();
    assert_eq!(serde_json::to_string(&seen[0]).unwrap(), format!(r#"{{"thread":"{talk}","title":"The press kit","state":{state},"helpers":["{kit}"],"holds":[]}}"#));

    // Holding work.
    let (item, _) = w.file(World::agent(&talk), item_under(&press, "The photos"));
    w.claim(&hive, &item, 60_000).unwrap();
    let marked = |w: &World| {
        let seen = listed(w);
        assert_eq!(seen.iter().map(|h| (&h.thread, h.hidden_check_in)).collect::<Vec<_>>(), [(&talk, false), (&hive, true)]);
        assert_eq!(serde_json::to_value(&seen[1]).unwrap()["hidden_check_in"], true);
        assert!(serde_json::to_value(&seen[0]).unwrap().get("hidden_check_in").is_none());
        seen[1].clone()
    };
    let holding = marked(&w);
    assert_eq!((holding.holds.as_slice(), holding.helpers.is_empty()), (std::slice::from_ref(&item), true));

    // Its lease lapsed, holding nothing: left out again; then with a thread
    // under it.
    w.pass(61_000);
    w.tick();
    assert_eq!(listed(&w).iter().map(|h| &h.thread).collect::<Vec<_>>(), [&talk]);
    let mut check = new_thread(Some(&launch), "Check it");
    check.role = Some(workhorse);
    let check: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(check)));
    let over = marked(&w);
    assert_eq!((over.helpers.as_slice(), over.holds.is_empty()), (std::slice::from_ref(&check), true));
}

/// A thread Hive starts with no role named does the work in the project's
/// Workhorse role, so it never lists as another discussion.
#[test]
fn a_thread_hive_starts_with_no_role_is_a_workhorse() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive_role = row(&w, &talk).role.clone();
    let kit: ThreadId = made(&w.ok(
        World::agent(&talk),
        Command::ThreadCreate(new_thread(Some(&launch), "Write the kit")),
    ));
    assert_eq!(row(&w, &kit).role, Some(workhorse.clone()));
    assert_ne!(row(&w, &kit).role, hive_role);
    // A thread that thread starts keeps its starter's role.
    let check: ThreadId = made(&w.ok(
        World::agent(&kit),
        Command::ThreadCreate(new_thread(Some(&launch), "Check it")),
    ));
    assert_eq!(row(&w, &check).role, Some(workhorse));
}
