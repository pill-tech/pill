//! Who withdraws an ask: the thread that raised it, a thread that started
//! that one, a Hive thread of that thread's own project, or a member. A Hive
//! of another project, a peer in the same project, and any Hive for an ask
//! a projectless thread raised are refused, judged by the raising thread's
//! project and never the ask's. Only an open ask is withdrawn. A member's
//! dismissal (or the owner's assistant's, for the owner) with a note wakes
//! each thread that asked, with the note; with none, or any other
//! withdrawal, nothing wakes.
//!
//! Run with `cargo test -p pill-record --test asks ask_withdraw::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::reads::{LifecycleAction, LifecyclePreflight, LifecycleTarget};
use pill_proto::*;
use pill_record::TOLD;
use serde_json::{json, Value};

fn raise(asker: &ThreadId, fields: Value) -> Command {
    let mut v = json!({
        "thread": asker,
        "title": "Ship the release notes?",
        "context": "The release notes for version 4 are written; publishing them puts them on the site before Friday's launch.",
        "parts": [{ "kind": "approve", "action": "Publish the notes", "does": "Puts them live.", "where": "The site", "undo": "Take them down." }],
    });
    for (k, x) in fields.as_object().unwrap() {
        v[k] = x.clone();
    }
    Command::AskRaise(serde_json::from_value(v).expect("an ask"))
}

fn raised_by(w: &mut World, asker: &ThreadId) -> AskId {
    made(&w.ok(World::agent(asker), raise(asker, json!({}))))
}

fn withdraw(ask: &AskId) -> Command {
    Command::AskWithdraw(AskWithdraw {
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        retention_sources: Default::default(),
        ask: ask.clone(),
        note: "No longer needed.".into(),
    })
}

fn withdrawn(w: &World, ask: &AskId) {
    assert_eq!(w.ask(ask).state, AskState::Withdrawn, "{:?}", w.ask(ask));
}

fn refused_as_not_allowed(w: &mut World, by: &ThreadId, ask: &AskId) {
    let refused = w.refused(World::agent(by), withdraw(ask));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(refused.to_string().contains("the Hive of that thread's project"), "{refused}");
    assert_eq!(w.ask(ask).state, AskState::Open, "a refused withdrawal leaves the ask open");
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let compartment = made::<CompartmentId>(&w.ok(
        w.member(),
        Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true }),
    ));
    w.ok(
        w.member(),
        Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment) }),
    );
    project
}

/// The thread that raised an ask withdraws it, in a project or outside one.
#[test]
fn the_raising_thread_withdraws_its_own_ask() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    let ask = raised_by(&mut w, &worker);
    w.ok(World::agent(&worker), withdraw(&ask));
    withdrawn(&w, &ask);

    let home = w.thread(None, "Tidy the inbox");
    let ask = raised_by(&mut w, &home);
    w.ok(World::agent(&home), withdraw(&ask));
    withdrawn(&w, &ask);
}

/// Any Hive thread of the raising thread's project withdraws its ask, not
/// only the one that started it: a second Hive discussion that started
/// nothing does too.
#[test]
fn a_hive_of_the_same_project_withdraws_a_workers_ask() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    let other_hive = w.discussion(&release, "Plan the next wave");
    let row = w.store.find::<Thread>(other_hive.as_str()).unwrap().unwrap();
    assert_eq!(row.role, Some(w.project_role(&release, ProjectRole::Hive)), "a discussion is with Hive");
    assert_ne!(row.id, w.hive(&release), "not the Hive thread that started the worker");

    let ask = raised_by(&mut w, &worker);
    w.ok(World::agent(&other_hive), withdraw(&ask));
    withdrawn(&w, &ask);

    // The Hive that started it, too.
    let ask = raised_by(&mut w, &worker);
    let hive = w.hive(&release);
    w.ok(World::agent(&hive), withdraw(&ask));
    withdrawn(&w, &ask);
}

/// A thread that started the raising thread, at any depth, withdraws its
/// ask; the thread it started does not withdraw its starter's.
#[test]
fn a_starting_thread_withdraws_a_descendants_ask() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    let workhorse = w.project_role(&release, ProjectRole::Workhorse);
    let mut child = new_thread(Some(&release), "Check the links");
    child.role = Some(workhorse.clone());
    let child: ThreadId = made(&w.ok(World::agent(&worker), Command::ThreadCreate(child)));
    let mut grandchild = new_thread(Some(&release), "Check one link");
    grandchild.role = Some(workhorse);
    let grandchild: ThreadId = made(&w.ok(World::agent(&child), Command::ThreadCreate(grandchild)));

    let ask = raised_by(&mut w, &grandchild);
    w.ok(World::agent(&worker), withdraw(&ask));
    withdrawn(&w, &ask);

    let ask = raised_by(&mut w, &worker);
    refused_as_not_allowed(&mut w, &child, &ask);
}

/// A Hive of another project never withdraws a worker's ask, nor does one
/// outside a sealed project withdraw an ask raised in it.
#[test]
fn a_hive_of_another_project_is_refused() {
    let mut w = World::new();
    let release = w.project("Release");
    let marketing = w.project("Marketing");
    let worker = w.thread(Some(&release), "Write the notes");
    let other = w.hive(&marketing);
    let ask = raised_by(&mut w, &worker);
    refused_as_not_allowed(&mut w, &other, &ask);

    let client = sealed_project(&mut w, "Client A");
    let sealed_worker = w.thread(Some(&client), "Audit the contract");
    let ask = raised_by(&mut w, &sealed_worker);
    // Across a sealed compartment, an outside Hive gets NotFound (no existence oracle).
    let release_hive = w.hive(&release);
    for outside in [&other, &release_hive] {
        let refused = w.refused(World::agent(outside), withdraw(&ask));
        assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
        assert_eq!(w.ask(&ask).state, AskState::Open, "a refused withdrawal leaves the ask open");
    }
    // Its own Hive still does.
    let client_hive = w.discussion(&client, "Client A planning");
    w.ok(World::agent(&client_hive), withdraw(&ask));
    withdrawn(&w, &ask);
}

/// A peer in the same project that is not its Hive and did not start the
/// raising thread is refused.
#[test]
fn a_peer_in_the_same_project_is_refused() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    let peer = w.thread(Some(&release), "Build the page");
    let ask = raised_by(&mut w, &worker);
    refused_as_not_allowed(&mut w, &peer, &ask);
}

/// An ask a projectless thread raised is never a project Hive's to
/// withdraw, even when it is about an item of that project (so the ask's
/// own project is that item's).
#[test]
fn a_projectless_ask_is_not_a_project_hives() {
    let mut w = World::new();
    let release = w.project("Release");
    let hive = w.hive(&release);
    let home = w.thread(None, "Tidy the inbox");

    let ask = raised_by(&mut w, &home);
    assert_eq!(w.ask(&ask).project, None);
    refused_as_not_allowed(&mut w, &hive, &ask);

    let outcome = w.outcome(&release, "Ship 4.0");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Write the release notes"));
    let about_item: AskId = made(&w.ok(World::agent(&home), raise(&home, json!({ "item": item }))));
    assert_eq!(w.ask(&about_item).project.as_ref(), Some(&release), "its project is its item's");
    refused_as_not_allowed(&mut w, &hive, &about_item);
    w.ok(World::agent(&home), withdraw(&about_item));
    withdrawn(&w, &about_item);
}

/// A member withdraws any open ask: a worker's in a project, and one
/// outside any.
#[test]
fn a_member_withdraws_any_open_ask() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    let home = w.thread(None, "Tidy the inbox");
    for asker in [&worker, &home] {
        let ask = raised_by(&mut w, asker);
        w.ok(w.member(), withdraw(&ask));
        withdrawn(&w, &ask);
        let by = w.ask(&ask).withdrawn.unwrap();
        assert!(by.explicit, "withdrawn by its own command: a dismissal");
        assert_eq!(by.by, w.member());
    }
}

/// Only an open ask is withdrawn: a withdrawn or answered one is a
/// conflict, whoever asks, before who may is judged.
#[test]
fn a_closed_ask_is_a_conflict() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    let hive = w.hive(&release);
    let peer = w.thread(Some(&release), "Build the page");

    let ask = raised_by(&mut w, &worker);
    w.ok(World::agent(&worker), withdraw(&ask));
    for by in [World::agent(&worker), World::agent(&hive), World::agent(&peer), w.member()] {
        let refused = w.refused(by, withdraw(&ask));
        assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    }

    let home = w.thread(None, "Tidy the inbox");
    let ask = raised_by(&mut w, &home);
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.clone(),
            part: w.ask(&ask).parts[0].id.clone(),
            value: AnswerValue::Yes,
            note: String::new(),
            through: "the desktop client".into(),
            expect_rev: None,
        }),
    );
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    let refused = w.refused(World::agent(&home), withdraw(&ask));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
}

/// Archiving a thread withdraws the open asks it raised, blocking or not,
/// whoever archives it (a member, or the thread itself): nothing is left in
/// Needs you that nobody will act on. An answered or withdrawn ask of it is
/// left as it was, and restoring the thread does not reopen any.
#[test]
fn archiving_a_thread_withdraws_its_open_asks() {
    let mut w = World::new();
    let release = w.project("Release");
    for by_member in [true, false] {
        let worker = w.thread(Some(&release), "Write the notes");
        let archiver = if by_member { w.member() } else { World::agent(&worker) };

        let answered = raised_by(&mut w, &worker);
        let part = w.ask(&answered).parts[0].id.clone();
        // A worker's ask in a project is raised to its Hive, which answers it.
        let answerer = match w.ask(&answered).for_hive {
            Some(hive) => World::agent(&hive),
            None => w.member(),
        };
        w.ok(
            answerer,
            Command::AskAnswer(AskAnswer {
                retention_sources: Default::default(),
                note_files: Vec::new(),
                note_stored: Vec::new(),
                note_refs: Vec::new(),
                kept_files: Vec::new(),
                ask: answered.clone(),
                part,
                value: AnswerValue::Yes,
                note: String::new(),
                through: "the desktop client".into(),
                expect_rev: None,
            }),
        );
        let gone = raised_by(&mut w, &worker);
        w.ok(World::agent(&worker), withdraw(&gone));
        let blocking: AskId = made(&w.ok(World::agent(&worker), raise(&worker, json!({ "blocking": true, "title": "Ship it now?" }))));
        let open: AskId = made(&w.ok(World::agent(&worker), raise(&worker, json!({ "title": "Ship it later?" }))));
        assert!(w.ask(&blocking).blocking && !w.ask(&open).blocking);
        assert_ne!(blocking, open, "two asks, not one merged");

        let archived = w.ok(archiver.clone(), Command::ThreadArchive(OnThread { thread: worker.clone() }));
        let row = w.store.find::<Thread>(worker.as_str()).unwrap().unwrap();
        assert_eq!(row.state, ThreadState::Archived);
        for ask in [&blocking, &open] {
            withdrawn(&w, ask);
            let by = w.ask(ask).withdrawn.expect("a withdrawal");
            assert_eq!(by.note, "its thread was archived");
            assert_eq!(by.by, archiver, "withdrawn by whoever archived it");
            assert_eq!(by.rule, None);
            assert!(!by.explicit, "the record's own withdrawal, never a dismissal");
        }
        let mut told: Vec<String> = events_of(&archived.events, EventKind::AskWithdrawn).iter().map(|e| e.row.id.clone()).collect();
        told.sort();
        let mut want = vec![blocking.to_string(), open.to_string()];
        want.sort();
        assert_eq!(told, want, "one withdrawal each, for the open asks only");

        assert_eq!(w.ask(&answered).state, AskState::Answered, "an answered ask stays answered");
        assert!(w.ask(&answered).parts[0].answer.is_some(), "its answer is kept");
        withdrawn(&w, &gone);
        assert_eq!(w.ask(&gone).withdrawn.unwrap().note, "No longer needed.", "an earlier withdrawal keeps its note");

        w.ok(w.member(), Command::ThreadUnarchive(OnThread { thread: worker.clone() }));
        let row = w.store.find::<Thread>(worker.as_str()).unwrap().unwrap();
        assert_ne!(row.state, ThreadState::Archived);
        for ask in [&blocking, &open] {
            withdrawn(&w, ask);
        }
    }
}

/// An archived worker's asks are withdrawn with it; a hidden hub worker
/// (a check-in, a scoped Hive worker) keeps its open ask when archived, and
/// its project's Hive still withdraws it: an archived thread keeps its row,
/// so its Hive still answers for it.
#[test]
fn a_hive_withdraws_an_archived_workers_ask() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    let other_hive = w.discussion(&release, "Plan the next wave");
    let ask = raised_by(&mut w, &worker);
    w.ok(World::agent(&worker), Command::ThreadArchive(OnThread { thread: worker.clone() }));
    let row = w.store.find::<Thread>(worker.as_str()).unwrap().unwrap();
    assert_eq!(row.state, ThreadState::Archived);
    withdrawn(&w, &ask);
    assert_eq!(w.ask(&ask).withdrawn.unwrap().note, "its thread was archived");

    let mut create = new_thread(Some(&release), "Check-in");
    create.origin = Some(ThreadOrigin::Hub { why: "Check-in".into(), hidden: true, scope: None });
    let hidden: ThreadId = made(&w.hub(Command::ThreadCreate(create)).unwrap());
    let ask = raised_by(&mut w, &hidden);
    let archived = w.ok(w.member(), Command::ThreadArchive(OnThread { thread: hidden.clone() }));
    let row = w.store.find::<Thread>(hidden.as_str()).unwrap().unwrap();
    assert_eq!(row.state, ThreadState::Archived);
    assert_eq!(w.ask(&ask).state, AskState::Open, "archiving a hidden hub worker leaves its asks open");
    assert!(events_of(&archived.events, EventKind::AskWithdrawn).is_empty(), "{:?}", archived.events);

    let peer = w.thread(Some(&release), "Build the page");
    refused_as_not_allowed(&mut w, &peer, &ask);
    w.ok(World::agent(&other_hive), withdraw(&ask));
    withdrawn(&w, &ask);

    // A scoped Hive worker (hidden, its scope one item) keeps its asks too.
    let outcome = w.outcome(&release, "Ship version 4");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Write the notes"));
    let mut create = new_thread(Some(&release), "Hive: Write the notes");
    create.origin = Some(ThreadOrigin::Hub { why: "Check-in".into(), hidden: true, scope: Some(ReactionScope::Item { item }) });
    let scoped: ThreadId = made(&w.hub(Command::ThreadCreate(create)).unwrap());
    let ask = raised_by(&mut w, &scoped);
    let archived = w.ok(w.member(), Command::ThreadArchive(OnThread { thread: scoped.clone() }));
    assert_eq!(w.store.find::<Thread>(scoped.as_str()).unwrap().unwrap().state, ThreadState::Archived);
    assert_eq!(w.ask(&ask).state, AskState::Open, "a scoped worker's ask stays open");
    assert!(events_of(&archived.events, EventKind::AskWithdrawn).is_empty(), "{:?}", archived.events);
}

/// Settling a thread withdraws only the asks whoever settles it may
/// withdraw (`ask.withdraw`'s rule): another project's Hive and a peer in the
/// same project are refused `thread.archive` under D1 (`may_manage_thread`),
/// while a thread outside projects that did not start it can settle it yet
/// its asks stay open; its own project's Hive, the thread itself and a member
/// withdraw them.
#[test]
fn settling_withdraws_only_what_the_settler_may_withdraw() {
    let mut w = World::new();
    let release = w.project("Release");
    let marketing = w.project("Marketing");
    let marketing_hive = w.hive(&marketing);
    let release_hive = w.discussion(&release, "Plan the next wave");
    let peer = w.thread(Some(&release), "Build the page");
    let stranger = w.thread(None, "Tidy the inbox");

    // Under D1 (`may_manage_thread`), another project's Hive and a peer in
    // the same project cannot archive a thread they do not answer for.
    for settler in [&marketing_hive, &peer] {
        let worker = w.thread(Some(&release), "Write the notes");
        let ask = raised_by(&mut w, &worker);
        let refused = w.refused(World::agent(settler), Command::ThreadArchive(OnThread { thread: worker.clone() }));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "settled by {settler}: {refused:?}");
        assert_ne!(w.store.find::<Thread>(worker.as_str()).unwrap().unwrap().state, ThreadState::Archived);
        assert_eq!(w.ask(&ask).state, AskState::Open, "refused archive by {settler} leaves the ask open");
        w.ok(World::agent(&release_hive), withdraw(&ask));
        withdrawn(&w, &ask);
    }

    // A thread outside projects (Home) may settle a project thread it did not
    // start, yet may not withdraw that thread's ask.
    {
        let worker = w.thread(Some(&release), "Write the notes");
        let ask = raised_by(&mut w, &worker);
        let settled = w.ok(World::agent(&stranger), Command::ThreadArchive(OnThread { thread: worker.clone() }));
        assert_eq!(w.store.find::<Thread>(worker.as_str()).unwrap().unwrap().state, ThreadState::Archived);
        assert_eq!(w.ask(&ask).state, AskState::Open, "settled by {stranger}: an ask it may not withdraw stays open");
        assert!(events_of(&settled.events, EventKind::AskWithdrawn).is_empty(), "{:?}", settled.events);
        // Still the member's to dismiss, and its own Hive's.
        w.ok(World::agent(&release_hive), withdraw(&ask));
        withdrawn(&w, &ask);
    }

    let home = w.thread(None, "Plan the trip");
    let ask = raised_by(&mut w, &home);
    w.ok(World::agent(&stranger), Command::ThreadArchive(OnThread { thread: home.clone() }));
    assert_eq!(w.ask(&ask).state, AskState::Open, "a thread outside projects that did not start it");

    let worker = w.thread(Some(&release), "Write the notes");
    let ask = raised_by(&mut w, &worker);
    w.ok(World::agent(&release_hive), Command::ThreadArchive(OnThread { thread: worker.clone() }));
    withdrawn(&w, &ask);
    assert_eq!(w.ask(&ask).withdrawn.unwrap().by, World::agent(&release_hive));
}

/// Settling keeps a change the record applies by itself on the member's
/// yes (a proposed outcome, a setting other than a job's start): it stays
/// under Settled, answerable, and his yes still applies it. An ordinary
/// ask and a job's gate go with the thread.
#[test]
fn settling_keeps_a_change_the_record_applies_itself() {
    let mut w = World::new();
    let release = w.project("Release");
    let talk = w.discussion(&release, "Plan the next wave");
    let proposal: AskId = made(&w.ok(
        World::agent(&talk),
        Command::OutcomePropose(OutcomePropose { id: None, title: "Press kit ready".into(), statement: String::new() }),
    ));
    assert!(w.ask(&proposal).record_raised, "the record raised it");
    let question = raised_by(&mut w, &talk);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: talk.clone() }));
    assert_eq!(w.ask(&proposal).state, AskState::Open, "a proposed outcome stays");
    withdrawn(&w, &question);
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: proposal.clone(),
            part: w.ask(&proposal).parts[0].id.clone(),
            value: AnswerValue::Yes,
            note: String::new(),
            through: "the desktop client".into(),
            expect_rev: None,
        }),
    );
    assert!(w.store.all::<Outcome>().unwrap().iter().any(|o| o.title == "Press kit ready"), "his yes still makes it");

    // A setting a thread sends without the member's word (asked): kept.
    let setup = w.thread(None, "Keeping things current");
    // A turn the hub started (no word of the member's): the setting is asked.
    w.hub(Command::HubSteerFolded(SteerFolded::plain(setup.clone(), "Keep us up to date".into(), Actor::Hub, Vec::new(), None))).unwrap();
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: setup.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let channel: Command = serde_json::from_value(json!({ "name": "workspace.set_release_channel", "args": { "release_channel": "stable" } })).unwrap();
    let setting = match &w.ok(World::agent(&setup), channel).output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("asked: {other:?}"),
    };
    assert!(matches!(&w.ask(&setting).parts[0].spec, PartSpec::Change { of: Some(ChangeOf::Setting { .. }), .. }));
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: setup.clone() }));
    assert_eq!(w.ask(&setting).state, AskState::Open, "a setting stays, answerable");

    // A job's gate: a setting too, yet nobody runs the job once its thread
    // is settled, so it is withdrawn with it.
    let worker = w.thread(Some(&release), "Build the release");
    let gate = match &w
        .ok(
            World::agent(&worker),
            Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: "cargo test --locked".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false }),
        )
        .output
    {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("the job was not asked: {other:?}"),
    };
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: worker.clone() }));
    withdrawn(&w, &gate);
    assert!(w.store.all::<Job>().unwrap().is_empty(), "no job starts on it");
}


/// A proposal raised before the record marked what it raised
/// (`record_raised`, 2026-12-09) reads unmarked, yet only its own command
/// raises an outcome, a routine, a project's memory or a setting: settling
/// its thread keeps it open, answerable, as it keeps one raised since. A
/// job's gate from then still goes with the thread, and so does a role's
/// change left unmarked (a member may raise one in a plain ask, which
/// applies nothing by itself). The preflight names the same asks.
#[test]
fn settling_keeps_a_proposal_raised_before_the_mark() {
    let dir = std::env::temp_dir().join(format!("pill-ask-withdraw-legacy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    // The row as written before the mark: the field left out, read as false.
    let unmark = |ask: &AskId| {
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute("UPDATE r_ask SET body = json_remove(body, '$.record_raised') WHERE id = ?1", [ask.as_str()])
            .unwrap();
    };
    let release = w.project("Release");

    // A proposed outcome, unmarked: kept.
    let talk = w.discussion(&release, "Plan the next wave");
    let proposal: AskId = made(&w.ok(
        World::agent(&talk),
        Command::OutcomePropose(OutcomePropose { id: None, title: "Press kit ready".into(), statement: String::new() }),
    ));
    unmark(&proposal);
    assert!(!w.ask(&proposal).record_raised, "read as a row from before the mark");
    let question = raised_by(&mut w, &talk);
    let stops = w
        .store
        .what_stops(&LifecyclePreflight { action: LifecycleAction::Archive, target: LifecycleTarget::Thread { thread: talk.clone() } }, &|_| true, &|_| true)
        .unwrap();
    let named: Vec<String> = stops.asks.iter().map(|a| a.id.clone()).collect();
    assert_eq!(named, vec![question.to_string()], "the preflight names the question alone");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: talk.clone() }));
    assert_eq!(w.ask(&proposal).state, AskState::Open, "an unmarked proposed outcome stays");
    withdrawn(&w, &question);
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(),
            ask: proposal.clone(),
            part: w.ask(&proposal).parts[0].id.clone(),
            value: AnswerValue::Yes,
            note: String::new(),
            through: "the desktop client".into(),
            expect_rev: None,
        }),
    );
    assert!(w.store.all::<Outcome>().unwrap().iter().any(|o| o.title == "Press kit ready"), "his yes still makes it");

    // A setting a thread sent, unmarked: kept.
    let setup = w.thread(None, "Keeping things current");
    // A turn the hub started (no word of the member's): the setting is asked.
    w.hub(Command::HubSteerFolded(SteerFolded::plain(setup.clone(), "Keep us up to date".into(), Actor::Hub, Vec::new(), None))).unwrap();
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: setup.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let channel: Command = serde_json::from_value(json!({ "name": "workspace.set_release_channel", "args": { "release_channel": "stable" } })).unwrap();
    let setting = match &w.ok(World::agent(&setup), channel).output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("asked: {other:?}"),
    };
    unmark(&setting);
    assert!(!w.ask(&setting).record_raised);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: setup.clone() }));
    assert_eq!(w.ask(&setting).state, AskState::Open, "an unmarked setting stays, answerable");

    // A job's gate, unmarked: withdrawn with its thread, as ever.
    let worker = w.thread(Some(&release), "Build the release");
    let gate = match &w
        .ok(
            World::agent(&worker),
            Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: "cargo test --locked".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false }),
        )
        .output
    {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("the job was not asked: {other:?}"),
    };
    unmark(&gate);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: worker.clone() }));
    withdrawn(&w, &gate);
    assert!(w.store.all::<Job>().unwrap().is_empty(), "no job starts on it");

    // A role's change, unmarked: a plain ask, withdrawn with its thread.
    let role = w.project_role(&release, ProjectRole::Workhorse);
    let asker = w.thread(Some(&release), "Tune the workhorse");
    let plain: AskId = made(&w.ok(World::agent(&asker), raise(&asker, json!({}))));
    let mut row = w.ask(&plain);
    row.parts[0].spec = PartSpec::Change { of: Some(ChangeOf::Role { role: Some(role) }), before: "One at once".into(), after: "Two at once".into() };
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE r_ask SET body = ?1 WHERE id = ?2", rusqlite::params![serde_json::to_string(&row).unwrap(), plain.as_str()])
        .unwrap();
    assert!(
        matches!(&w.ask(&plain).parts[0].spec, PartSpec::Change { of: Some(ChangeOf::Role { .. }), .. }),
        "{:?}",
        w.ask(&plain).parts[0].spec
    );
    assert!(!w.ask(&plain).record_raised);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: asker.clone() }));
    withdrawn(&w, &plain);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What settling a thread would withdraw is told as the one settling it
/// would act (`ask.withdraw`'s rule): a thread outside projects that did
/// not start a project's worker is told of none of its asks, as it
/// withdraws none; the worker's Hive and the member are told of them.
#[test]
fn the_preflight_names_only_the_asks_the_settler_withdraws() {
    let mut w = World::new();
    let release = w.project("Release");
    let release_hive = w.discussion(&release, "Plan the next wave");
    let stranger = w.thread(None, "Tidy the inbox");
    let worker = w.thread(Some(&release), "Write the notes");
    let ask = raised_by(&mut w, &worker);
    let asked = LifecyclePreflight { action: LifecycleAction::Archive, target: LifecycleTarget::Thread { thread: worker.clone() } };
    let named = |w: &World, by: Actor| -> Vec<String> {
        w.store.what_stops_as(&asked, &|_| true, &|_| true, &by).unwrap().asks.iter().map(|a| a.id.clone()).collect()
    };
    assert!(named(&w, World::agent(&stranger)).is_empty(), "a settler that may not withdraw it is told of none");
    assert_eq!(named(&w, World::agent(&release_hive)), vec![ask.to_string()]);
    assert_eq!(named(&w, World::agent(&worker)), vec![ask.to_string()]);
    assert_eq!(named(&w, w.member()), vec![ask.to_string()]);

    // And settling does as it told.
    w.ok(World::agent(&stranger), Command::ThreadArchive(OnThread { thread: worker.clone() }));
    assert_eq!(w.ask(&ask).state, AskState::Open);
}

/// An ask the record raises for a worker (its gated `job.start`, asked of
/// the member) is the worker's: its project's Hive withdraws it, and the
/// job never starts on it.
#[test]
fn a_hive_withdraws_a_gate_ask_raised_for_its_worker() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Build the release");
    let other_hive = w.discussion(&release, "Plan the next wave");
    let other = w.project("Marketing");
    let other_projects_hive = w.hive(&other);
    let applied = w.ok(
        World::agent(&worker),
        Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: "cargo test --locked".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false }),
    );
    let ask = match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("the job was not asked of the member: {other:?}"),
    };
    let row = w.ask(&ask);
    assert_eq!(row.thread.as_ref(), Some(&worker), "the gate ask is the worker's");
    assert!(matches!(row.parts[0].spec, PartSpec::Change { .. }), "{:?}", row.parts[0].spec);

    refused_as_not_allowed(&mut w, &other_projects_hive, &ask);
    w.ok(World::agent(&other_hive), withdraw(&ask));
    withdrawn(&w, &ask);
    assert!(w.store.all::<Job>().unwrap().is_empty(), "a withdrawn gate ask starts no job");
}

/// Judged by the raising thread's project, not the ask's: a worker of one
/// project asking about another project's item lists its ask under that
/// project, raised to that project's Hive, yet only the worker's own
/// project's Hive withdraws it.
#[test]
fn an_ask_about_another_projects_item_is_withdrawn_by_the_askers_hive() {
    let mut w = World::new();
    let release = w.project("Release");
    let marketing = w.project("Marketing");
    let worker = w.thread(Some(&release), "Write the notes");
    let release_hive = w.discussion(&release, "Plan the next wave");
    let marketing_hive = w.hive(&marketing);
    let outcome = w.outcome(&marketing, "Launch campaign");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Write the launch post"));

    let ask: AskId = made(&w.ok(World::agent(&worker), raise(&worker, json!({ "item": item }))));
    assert_eq!(w.ask(&ask).project.as_ref(), Some(&marketing), "its project is its item's");
    refused_as_not_allowed(&mut w, &marketing_hive, &ask);
    w.ok(World::agent(&release_hive), withdraw(&ask));
    withdrawn(&w, &ask);
}

// ------------------------------------------- a dismissal's note wakes the asker

const NOTE: &str = "Ship it Monday instead.";

fn dismiss(ask: &AskId, note: &str) -> Command {
    Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: note.into() })
}

/// What reached `thread` in `events` as a wake: each message queued for it
/// and each steer into its running turn.
fn woke<'a>(events: &'a [Event], thread: &ThreadId) -> Vec<&'a Event> {
    events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::ThreadMessageQueued | EventKind::ThreadSteered) && e.row.id == thread.as_str())
        .collect()
}

/// What the hub told `thread`, waiting in its queue.
fn told_to(w: &World, thread: &ThreadId) -> String {
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    row.queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A thread outside projects whose turn runs now, with room for it.
fn running(w: &mut World, title: &str) -> ThreadId {
    let thread = w.thread(None, title);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(turn_aside(started.output), Output::Started);
    thread
}

/// The told message says which ask, that it was dismissed, the note as
/// given (its ends trimmed, each line kept), and that it is no answer.
fn says_dismissed(text: &str, title: &str, ask: &AskId, note: &str) {
    assert!(text.contains(&format!("The member dismissed your ask \u{201c}{title}\u{201d} ({ask}) with a note:")), "{text}");
    assert!(text.contains(&note.trim().replace('\n', "\n  ")), "{text}");
    assert!(text.contains("Dismissing is not an answer; do not treat it as approval."), "{text}");
}

/// A member dismissing an ask with a note wakes the idle thread that asked:
/// the note is queued for its next turn, with the ask's title and id; the
/// ask is withdrawn with no part answered. So in a project and outside one.
#[test]
fn a_members_dismissal_with_a_note_wakes_the_asker() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    let home = w.thread(None, "Tidy the inbox");
    for asker in [&worker, &home] {
        let ask = raised_by(&mut w, asker);
        let applied = w.ok(w.member(), dismiss(&ask, "  Ship it Monday instead.\nThe venue moved.  \n"));
        withdrawn(&w, &ask);
        assert!(w.ask(&ask).parts.iter().all(|p| p.answer.is_none()), "no part answered");
        let woken = woke(&applied.events, asker);
        assert_eq!(woken.len(), 1, "{asker}: {:?}", applied.events);
        assert_eq!(woken[0].kind, EventKind::ThreadMessageQueued);
        assert!(woken[0].detail["message"].as_str().unwrap().starts_with(TOLD), "{:?}", woken[0].detail);
        says_dismissed(&told_to(&w, asker), "Ship the release notes?", &ask, "Ship it Monday instead.\nThe venue moved.");
    }
}

/// With no note, or one of only spaces and line breaks, a dismissal goes
/// quietly: nothing is queued for the asker and nothing steers it.
#[test]
fn a_members_dismissal_with_no_note_wakes_nobody() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    for note in ["", "   \n\t "] {
        let before = thread_row(&w, &worker).queued.len();
        let ask = raised_by(&mut w, &worker);
        let applied = w.ok(w.member(), dismiss(&ask, note));
        withdrawn(&w, &ask);
        assert!(woke(&applied.events, &worker).is_empty(), "note {note:?}: {:?}", applied.events);
        assert_eq!(thread_row(&w, &worker).queued.len(), before, "note {note:?}: nothing queued");
        assert_eq!(told_to(&w, &worker), "", "note {note:?}");
    }
}

/// A running asker hears the note at once, steered into its turn.
#[test]
fn a_running_asker_is_steered_the_note() {
    let mut w = World::new();
    w.place("The office machine", 8);
    let asker = running(&mut w, "Planning the launch");
    let ask = raised_by(&mut w, &asker);
    let applied = w.ok(w.member(), dismiss(&ask, NOTE));
    withdrawn(&w, &ask);
    let woken = woke(&applied.events, &asker);
    assert_eq!(woken.len(), 1, "{:?}", applied.events);
    assert_eq!(woken[0].kind, EventKind::ThreadSteered, "steered, never queued behind the turn");
    says_dismissed(woken[0].detail["text"].as_str().unwrap(), "Ship the release notes?", &ask, NOTE);
    assert_eq!(thread_row(&w, &asker).state, ThreadState::Running);
}

/// A settled (archived) ordinary thread is never woken by a note: it stays
/// settled and nothing is queued on it.
#[test]
fn a_settled_asker_is_not_woken() {
    let mut w = World::new();
    let release = w.project("Release");
    let stranger = w.thread(None, "Tidy the inbox");
    let worker = w.thread(Some(&release), "Write the notes");
    let ask = raised_by(&mut w, &worker);
    // Settled by a thread that may not withdraw its ask: the ask stays open.
    w.ok(World::agent(&stranger), Command::ThreadArchive(OnThread { thread: worker.clone() }));
    assert_eq!(thread_row(&w, &worker).state, ThreadState::Archived);
    assert_eq!(w.ask(&ask).state, AskState::Open);
    let before = thread_row(&w, &worker).queued.len();
    let applied = w.ok(w.member(), dismiss(&ask, NOTE));
    withdrawn(&w, &ask);
    assert!(woke(&applied.events, &worker).is_empty(), "{:?}", applied.events);
    let row = thread_row(&w, &worker);
    assert_eq!(row.state, ThreadState::Archived, "it stays settled");
    assert_eq!(row.queued.len(), before, "nothing queued");
    assert!(events_of(&applied.events, EventKind::ThreadCreated).is_empty(), "no thread opens for it: {:?}", applied.events);
}

/// A hidden Hive worker archived since it asked never drops the note: an
/// item's worker hears it in a fresh worker for the same item, the
/// project's check-in in a check-in of the project; each said to be for the
/// earlier one.
#[test]
fn an_archived_hidden_worker_is_told_in_a_worker_of_its_scope() {
    let mut w = World::new();
    let release = w.project("Release");
    let outcome = w.outcome(&release, "Ship version 4");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Write the notes"));
    let scopes = [Some(ReactionScope::Item { item }), None];
    for scope in scopes {
        let mut create = new_thread(Some(&release), "Hive: Write the notes");
        create.origin = Some(ThreadOrigin::Hub { why: "Check-in".into(), hidden: true, scope: scope.clone() });
        let hidden: ThreadId = made(&w.hub(Command::ThreadCreate(create)).unwrap());
        let ask = raised_by(&mut w, &hidden);
        w.ok(w.member(), Command::ThreadArchive(OnThread { thread: hidden.clone() }));
        assert_eq!(w.ask(&ask).state, AskState::Open, "a hidden worker keeps its ask");

        w.ok(w.member(), dismiss(&ask, NOTE));
        withdrawn(&w, &ask);
        assert_eq!(thread_row(&w, &hidden).state, ThreadState::Archived, "the archived worker stays settled");
        let earlier = format!("An ask was dismissed for an earlier check-in ({hidden}): ");
        let took: Vec<Thread> = w
            .store
            .all::<Thread>()
            .unwrap()
            .into_iter()
            .filter(|t| t.id != hidden && t.state != ThreadState::Archived && t.queued.iter().any(|m| m.text.contains(&earlier)))
            .collect();
        assert_eq!(took.len(), 1, "scope {scope:?}: one worker of its scope takes it");
        assert!(took[0].origin.is_hidden_hub(), "{:?}", took[0].origin);
        assert_eq!(took[0].project.as_ref(), Some(&release));
        says_dismissed(&told_to(&w, &took[0].id), "Ship the release notes?", &ask, NOTE);
    }
}

/// The owner's assistant dismissing another thread's ask for the owner, with
/// a note, wakes that thread; its own ask, or any with no note, wakes no one.
#[test]
fn the_owners_assistant_dismissing_with_a_note_wakes_the_asker() {
    const SENDBLUE: &str = "dev.pill.sendblue";
    const OWNER_PHONE: &str = "+1 555 0100";
    let at = |kind: &str, address: &str| ChannelAddress { kind: kind.into(), address: address.into() };
    let mut w = World::new();
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant");
    let home = w.thread(None, "Plan the trip");

    // Another thread's ask, with a note: that thread wakes.
    let ask = raised_by(&mut w, &home);
    let applied = w.ok(World::agent(&assistant), dismiss(&ask, NOTE));
    withdrawn(&w, &ask);
    assert_eq!(woke(&applied.events, &home).len(), 1, "{:?}", applied.events);
    says_dismissed(&told_to(&w, &home), "Ship the release notes?", &ask, NOTE);

    // With no note: nobody.
    let ask = raised_by(&mut w, &home);
    let before = (thread_row(&w, &home).queued.len(), told_to(&w, &home));
    let applied = w.ok(World::agent(&assistant), dismiss(&ask, " "));
    withdrawn(&w, &ask);
    assert!(woke(&applied.events, &home).is_empty(), "{:?}", applied.events);
    assert_eq!((thread_row(&w, &home).queued.len(), told_to(&w, &home)), before, "nothing more told");

    // Its own ask, with a note: never woken by its own doing.
    let own = raised_by(&mut w, &assistant);
    let before = (thread_row(&w, &assistant).queued.len(), told_to(&w, &assistant));
    let applied = w.ok(World::agent(&assistant), dismiss(&own, NOTE));
    withdrawn(&w, &own);
    assert!(woke(&applied.events, &assistant).is_empty(), "{:?}", applied.events);
    assert_eq!((thread_row(&w, &assistant).queued.len(), told_to(&w, &assistant)), before);
}

/// Withdrawals that are no dismissal wake nobody, whatever note they carry:
/// the hub's own, the asker's, its project's Hive's and its starter's.
#[test]
fn a_withdrawal_that_is_no_dismissal_wakes_nobody() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    let other_hive = w.discussion(&release, "Plan the next wave");
    let workhorse = w.project_role(&release, ProjectRole::Workhorse);
    let mut child = new_thread(Some(&release), "Check the links");
    child.role = Some(workhorse);
    let child: ThreadId = made(&w.ok(World::agent(&worker), Command::ThreadCreate(child)));
    let hive = w.hive(&release);

    let cases: [(&str, &ThreadId, Actor); 5] = [
        ("the hub", &worker, Actor::Hub),
        ("the asker itself", &worker, World::agent(&worker)),
        ("another Hive discussion", &worker, World::agent(&other_hive)),
        ("the Hive that started it", &worker, World::agent(&hive)),
        ("the thread that started it", &child, World::agent(&worker)),
    ];
    for (who, asker, by) in cases {
        let ask = raised_by(&mut w, asker);
        let before = (thread_row(&w, asker).queued.len(), told_to(&w, asker));
        let applied = w.ok(by, dismiss(&ask, NOTE));
        withdrawn(&w, &ask);
        assert!(woke(&applied.events, asker).is_empty(), "{who}: {:?}", applied.events);
        assert_eq!((thread_row(&w, asker).queued.len(), told_to(&w, asker)), before, "{who}: nothing told");
    }
}

/// Drafts merged into one ask: dismissed with a note, each thread that
/// asked is told once.
#[test]
fn a_merged_ask_tells_each_asking_thread_once() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let press = w.role("press", |role| role.drafts_outward = true);
    let writer = w.thread_in(&launch, &press, "The announcement");
    let billing = w.thread_in(&launch, &press, "The invoice");
    let draft = |asker: &ThreadId, title: &str, text: &str| {
        raise(asker, json!({ "title": title, "parts": [{ "kind": "draft", "recipient": "Dana Reyes", "text": text }] }))
    };
    let first: AskId = made(&w.ok(World::agent(&writer), draft(&writer, "Tell Dana the date", "The launch is on the 4th.")));
    w.pass(MINUTE);
    let joined: AskId = made(&w.ok(World::agent(&billing), draft(&billing, "Send Dana the invoice", "Your invoice is attached.")));
    assert_eq!(joined, first, "the drafts merged");
    let merged = w.ask(&first);
    let threads: Vec<_> = merged.merged.iter().filter_map(|m| m.thread.clone()).collect();
    assert!(threads.contains(&writer) && threads.contains(&billing), "{:?}", merged.merged);

    let applied = w.ok(w.member(), dismiss(&first, NOTE));
    withdrawn(&w, &first);
    for asker in [&writer, &billing] {
        assert_eq!(woke(&applied.events, asker).len(), 1, "{asker} told once: {:?}", applied.events);
        let text = told_to(&w, asker);
        assert_eq!(text.matches("The member dismissed your ask").count(), 1, "{text}");
        assert!(text.contains(NOTE) && text.contains(first.as_str()), "{text}");
    }
}

/// A blocking ask dismissed with a note: withdrawn, and its thread woken
/// with the note, in the one command. With no note: withdrawn, and nothing
/// queued.
#[test]
fn a_blocking_ask_dismissed_with_a_note_wakes_its_thread_at_once() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    for note in [NOTE, ""] {
        let ask: AskId = made(&w.ok(World::agent(&worker), raise(&worker, json!({ "blocking": true, "title": format!("Ship it now? ({note:?})") }))));
        assert!(w.ask(&ask).blocking);
        let applied = w.ok(w.member(), dismiss(&ask, note));
        withdrawn(&w, &ask);
        assert_eq!(events_of(&applied.events, EventKind::AskWithdrawn).len(), 1);
        let queued: Vec<_> = events_of(&applied.events, EventKind::ThreadMessageQueued).into_iter().filter(|e| e.row.id == worker.as_str()).collect();
        if note.is_empty() {
            assert!(queued.is_empty(), "no note, nothing queued: {:?}", applied.events);
        } else {
            assert_eq!(queued.len(), 1, "{:?}", applied.events);
            let at = |kind: EventKind| applied.events.iter().position(|e| e.kind == kind).unwrap();
            assert!(at(EventKind::AskWithdrawn) < at(EventKind::ThreadMessageQueued), "withdrawn before it is woken: {:?}", applied.events);
            assert!(told_to(&w, &worker).contains(NOTE));
        }
    }
}

/// A dismissal's note is as long as the member makes it: a note of many
/// paragraphs past 25,000 characters is taken, kept whole (trimmed) and
/// told whole to the thread that asked, which is woken once.
#[test]
fn a_dismissal_note_of_any_length_is_kept_and_told_whole() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");

    let long = raised_by(&mut w, &worker);
    let note = (0..220)
        .map(|n| format!("Paragraph {n}: the reason this ask no longer applies, said in full with every detail the asker needs to carry on without asking again."))
        .collect::<Vec<_>>()
        .join("\n\n");
    assert!(note.chars().count() > 25_000, "{}", note.chars().count());
    let applied = w.ok(w.member(), dismiss(&long, &format!("  {note}  \n")));
    withdrawn(&w, &long);
    assert_eq!(w.ask(&long).withdrawn.as_ref().map(|d| d.note.as_str()), Some(note.as_str()), "kept whole, trimmed");
    assert_eq!(woke(&applied.events, &worker).len(), 1, "{:?}", applied.events);
    let told = told_to(&w, &worker);
    assert!(told.contains("Paragraph 0:") && told.contains("Paragraph 219:"), "told whole");
}

/// An ask a worker raised to its Hive (`for_hive`), dismissed by the
/// member with a note, wakes the worker that asked; the Hive it was raised
/// to is not told.
#[test]
fn a_dismissal_of_an_ask_raised_to_hive_wakes_the_asker_not_hive() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Write the kit");
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    let ask = made(&w.ok(World::agent(&worker), raise(&worker, json!({ "title": "Matte or gloss?", "parts": [part] }))));
    let hive = w.ask(&ask).for_hive.clone().expect("raised to Hive");
    // Hive was told of the ask when it was raised to it: that stays as it is.
    let hive_before = told_to(&w, &hive);
    let applied = w.ok(w.member(), dismiss(&ask, NOTE));
    withdrawn(&w, &ask);
    let woken = woke(&applied.events, &worker);
    assert_eq!(woken.len(), 1, "{:?}", applied.events);
    says_dismissed(&told_to(&w, &worker), "Matte or gloss?", &ask, NOTE);
    assert!(woke(&applied.events, &hive).is_empty(), "Hive is not told: {:?}", applied.events);
    let hive_after = told_to(&w, &hive);
    assert_eq!(hive_after, hive_before, "nothing more for Hive");
    assert!(!hive_after.contains("dismissed your ask"), "{hive_after}");
}

/// A second noted dismissal while the first one's told message still waits
/// joins it: one told message, both notes in it, each with its ask.
#[test]
fn a_dismissal_note_joins_a_told_message_already_waiting() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    let first = raised_by(&mut w, &worker);
    // Later than a retry of the first would be: an ask of its own.
    w.pass(3 * MINUTE);
    let second = raised_by(&mut w, &worker);
    w.ok(w.member(), dismiss(&first, NOTE));
    let waiting = thread_row(&w, &worker).queued.len();
    w.ok(w.member(), dismiss(&second, "Use the old logo."));
    withdrawn(&w, &second);
    let row = thread_row(&w, &worker);
    assert_eq!(row.queued.len(), waiting, "joined, never a second message: {:?}", row.queued);
    let told = told_to(&w, &worker);
    says_dismissed(&told, "Ship the release notes?", &first, NOTE);
    says_dismissed(&told, "Ship the release notes?", &second, "Use the old logo.");
}

/// A dismissal's note is kept as it is sent, its ends trimmed: the
/// withdrawal on the ask and its `AskWithdrawn` event hold the trimmed
/// note, so padding never swells either, however long.
#[test]
fn a_dismissal_note_is_kept_trimmed() {
    let mut w = World::new();
    let release = w.project("Release");
    let worker = w.thread(Some(&release), "Write the notes");
    for (sent, kept) in [
        ("  Ship it Monday instead.\nThe venue moved.  \n".to_owned(), "Ship it Monday instead.\nThe venue moved."),
        (format!("ok{}", " ".repeat(5_000)), "ok"),
        (format!("\n\t{}ok", " ".repeat(5_000)), "ok"),
        ("   \n\t ".to_owned(), ""),
    ] {
        let ask = raised_by(&mut w, &worker);
        let applied = w.ok(w.member(), dismiss(&ask, &sent));
        withdrawn(&w, &ask);
        let held = w.ask(&ask).withdrawn.expect("withdrawn");
        assert_eq!(held.note, kept, "sent {:?}", sent.len());
        let events = events_of(&applied.events, EventKind::AskWithdrawn);
        assert_eq!(events.len(), 1, "{:?}", applied.events);
        assert_eq!(events[0].detail["note"], json!(kept), "sent {:?}", sent.len());
    }
}
