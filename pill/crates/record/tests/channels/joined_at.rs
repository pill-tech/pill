//! G15: when a person first wrote in a thread (`Thread::joined_at`) is kept
//! on its row for good. A discussion an agent opened with the project's
//! Hive that the member wrote in stays among their Discussions after its
//! turn ends and whoever takes its turns since, as the hub reads it
//! (`members_discussion`, the record's Discussion scan) and as a list reads
//! the row cut to what it draws (`slim_thread`), which keeps `joined_at`
//! at rest where it drops `turn_by`.
//!
//! Run with `cargo test -p pill-record --test channels joined_at::`.

use crate::common;

use common::*;
use pill_proto::client::slim_thread;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::SqliteStore;

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread is there")
}

fn send(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn steer(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSteer(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn slim(w: &World, thread: &ThreadId) -> serde_json::Value {
    serde_json::from_str(&slim_thread(&row(w, thread))).unwrap()
}

/// A discussion an agent opened with the project's Hive.
fn agents_discussion(w: &mut World, project: &ProjectId, title: &str) -> (ThreadId, ThreadId) {
    let hive = w.hive(project);
    let role = w.project_role(project, ProjectRole::Hive);
    let opened = w.thread_in(project, &role, title);
    let thread = row(w, &opened);
    assert!(matches!(thread.origin, ThreadOrigin::Thread { .. }), "the premise: an agent opened it");
    assert!(!thread.pinned && thread.joined_at.is_none() && !thread.members_discussion(), "the premise: nobody wrote in it");
    (hive, opened)
}

#[test]
fn a_members_message_marks_an_agents_discussion_theirs_for_good() {
    let mut w = World::new();
    let project = w.project("Launch");
    let (hive, opened) = agents_discussion(&mut w, &project, "Pricing plan");

    // An agent writing in it is no person: it stays an agent discussion.
    w.ok(World::agent(&hive), send(&opened, "Here is the draft"));
    assert_eq!(row(&w, &opened).joined_at, None, "an agent's message");
    assert!(slim(&w, &opened).get("joined_at").is_none(), "the cut row has none where nobody wrote in it");
    assert!(!SqliteStore::listed_as_discussion(&row(&w, &opened)));

    // The member writes in it: kept with the time, once.
    w.pass(1_000);
    w.ok(w.member(), send(&opened, "Make it cheaper"));
    let joined = row(&w, &opened).joined_at.expect("a member's message marks it");
    assert!(row(&w, &opened).members_discussion());
    assert!(SqliteStore::listed_as_discussion(&row(&w, &opened)));
    w.pass(1_000);
    w.ok(w.member(), send(&opened, "And shorter"));
    assert_eq!(row(&w, &opened).joined_at, Some(joined), "set once");

    // An agent's message after it, unpinned: the member's still, and the
    // row cut for a list says so at rest, where it holds no `turn_by`.
    w.ok(World::agent(&hive), send(&opened, "Revised"));
    let mut thread = row(&w, &opened);
    assert!(!thread.pinned, "the premise: not pinned (the record pins nothing on a reply)");
    assert_eq!(thread.joined_at, Some(joined), "an agent writing after leaves it");
    assert!(thread.members_discussion() && SqliteStore::listed_as_discussion(&thread));
    thread.state = ThreadState::Warm;
    thread.turn_by = Some(World::agent(&hive));
    let cut: serde_json::Value = serde_json::from_str(&slim_thread(&thread)).unwrap();
    assert_eq!(cut["joined_at"], serde_json::json!(joined), "kept at rest: {cut}");
    assert!(cut.get("turn_by").is_none(), "at rest the cut row has no turn_by: {cut}");
    assert!(thread.members_discussion(), "the hub reads it as the member's, its last turn an agent's");
}

#[test]
fn a_members_steer_marks_it_and_an_agents_does_not() {
    let mut w = World::new();
    let project = w.project("Launch");
    let (hive, opened) = agents_discussion(&mut w, &project, "Pricing plan");
    if row(&w, &opened).state != ThreadState::Running {
        w.hub(Command::HubTurnWanted(TurnWanted { thread: opened.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    }
    assert_eq!(row(&w, &opened).state, ThreadState::Running, "the premise: it runs, so a steer reaches it");

    w.ok(World::agent(&hive), steer(&opened, "Look at the competitors too"));
    assert_eq!(row(&w, &opened).joined_at, None, "an agent's steer");

    w.ok(w.member(), steer(&opened, "Skip the enterprise tier"));
    assert!(row(&w, &opened).joined_at.is_some(), "a member's steer marks it");
    assert!(SqliteStore::listed_as_discussion(&row(&w, &opened)));
}

// ------------------------------------------------- G15 residuals (M1, M4)

use std::sync::{Arc, Mutex};

use pill_record::{RecordStore, Said, Transcripts};

/// The messages members sent, as a transcript would have them: what
/// `thread.edit` reads to know a piece is a member's own message.
#[derive(Clone, Default)]
struct Sent(Arc<Mutex<Vec<(ThreadId, u64, Said)>>>);

impl Sent {
    fn say(&self, thread: &ThreadId, seq: u64, member: &MemberId, text: &str) {
        self.0.lock().unwrap().push((thread.clone(), seq, Said { member: member.clone(), text: text.into(), at: None }));
    }
}

impl Transcripts for Sent {
    fn message(&self, thread: &ThreadId, seq: u64) -> Option<Said> {
        self.0.lock().unwrap().iter().find(|(t, s, _)| t == thread && *s == seq).map(|(_, _, said)| said.clone())
    }
}

fn attached(thread: &ThreadId, text: &str, steer: bool) -> Command {
    Command::ThreadSendAttached(pill_proto::attach::SendAttached {
        thread: thread.clone(),
        text: text.into(),
        notes: Vec::new(),
        refs: Vec::new(),
        events: Vec::new(),
        steer,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft: None,
    })
}

/// Asks the thread a turn, so a steer reaches it.
fn running(w: &mut World, thread: &ThreadId) {
    if row(w, thread).state != ThreadState::Running {
        w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    }
    assert_eq!(row(w, thread).state, ThreadState::Running, "the premise: it runs, so a steer reaches it");
}

#[test]
fn a_members_edit_marks_a_discussion_from_before_joined_at() {
    let sent = Sent::default();
    let mut w = World::with(SqliteStore::in_memory().unwrap().with_transcripts(Box::new(sent.clone())));
    let project = w.project("Launch");
    let (hive, opened) = agents_discussion(&mut w, &project, "Pricing plan");
    // A message the member sent before `joined_at` was kept: the transcript
    // has it as theirs, the row has no `joined_at`.
    sent.say(&opened, 3, &w.owner, "Make it cheaper");
    let edit = |text: &str| Command::ThreadEdit(ThreadEdit { thread: opened.clone(), message: 3, text: text.into(), version: None });

    // An agent may not edit it, and marks nothing trying.
    let refused = w.refused(World::agent(&hive), edit("Make it free"));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");
    assert_eq!(row(&w, &opened).joined_at, None, "a refused edit marks nothing");

    w.pass(1_000);
    w.ok(w.member(), edit("Make it much cheaper"));
    let thread = row(&w, &opened);
    assert_eq!(thread.joined_at, Some(w.now), "a member's edit writes in it");
    assert!(SqliteStore::listed_as_discussion(&thread));
    assert_eq!(slim(&w, &opened)["joined_at"], serde_json::json!(w.now));
}

#[test]
fn send_attached_marks_it_as_a_send_or_a_steer_does_and_only_for_a_member() {
    let mut w = World::new();
    let project = w.project("Launch");

    // Plain (queued, as `thread.send`).
    let (hive, plain) = agents_discussion(&mut w, &project, "Pricing plan");
    w.ok(World::agent(&hive), attached(&plain, "Here is the draft", false));
    assert_eq!(row(&w, &plain).joined_at, None, "an agent's attached message");
    w.pass(1_000);
    w.ok(w.member(), attached(&plain, "Make it cheaper", false));
    assert_eq!(row(&w, &plain).joined_at, Some(w.now), "a member's attached message marks it");
    assert!(SqliteStore::listed_as_discussion(&row(&w, &plain)));

    // With `steer: true` (into the running turn, as `thread.steer`).
    let (_, steered) = agents_discussion(&mut w, &project, "Hiring plan");
    running(&mut w, &steered);
    w.ok(World::agent(&hive), attached(&steered, "Look at the competitors too", true));
    assert_eq!(row(&w, &steered).joined_at, None, "an agent's attached steer");
    w.pass(1_000);
    w.ok(w.member(), attached(&steered, "Skip the enterprise tier", true));
    assert_eq!(row(&w, &steered).joined_at, Some(w.now), "a member's attached steer marks it");
    assert!(SqliteStore::listed_as_discussion(&row(&w, &steered)));
}

#[test]
fn a_members_message_on_a_channel_marks_it_and_a_reaction_or_edit_does_not() {
    const SPEAKER: &str = "dev.example.speaker";
    let mut w = World::new();
    w.ok(
        w.member(),
        Command::PluginInstall(PluginInstall {
            id: SPEAKER.into(),
            name: "Speaker".into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: "sha256:19".into(),
            source: PluginSource::File { path: "/Users/me/speaker.zip".into() },
            package: format!("/hub/plugins/{SPEAKER}"),
            permissions: PluginPermissions { network: vec!["api.speaker.example".into()], public_webhook: true, files: Vec::new() },
            offers: PluginOffers { audience: Audience::SelfOnly, addresses: vec!["device".into()], voices: true, ..PluginOffers::default() },
        }),
    );
    let room = ChannelAddress { kind: "device".into(), address: "living-room".into() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "Living room".into(), plugin: Some(SPEAKER.into()), assistant: true, own_address: Some(room.clone()), ..ChannelAdd::default() }),
    );
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("an assistant thread");
    assert_eq!(row(&w, &assistant).joined_at, None, "the premise: nobody wrote in it");

    // The member's reaction and edit there are heard (each queued), never
    // written in it.
    for (n, event) in [(1, InboundEvent::Reaction), (2, InboundEvent::Edit)] {
        let mut heard = ChannelReceived::text("Living room", room.clone(), "Loved “Lights off”", n);
        heard.event = event;
        let applied = w.hub(Command::HubChannelReceived(heard)).unwrap();
        assert_eq!(events_of(&applied.events, EventKind::ThreadMessageQueued).len(), 1, "{event:?} is delivered: {:?}", applied.output);
        assert_eq!(row(&w, &assistant).joined_at, None, "a member's {event:?} on a channel");
    }

    // Their message there is.
    w.pass(1_000);
    w.hub(Command::HubChannelReceived(ChannelReceived::text("Living room", room.clone(), "Lights off", 3))).unwrap();
    assert_eq!(row(&w, &assistant).joined_at, Some(w.now), "a member's message on a channel marks it");
}

/// The negative half: no actor but a member writes in it as a person,
/// however it sends. A Sidebar Page carries the member viewing it
/// (`Actor::Page { member }`), and is still no member: a reader widening
/// "by a member" to every actor naming one would list a page's message as
/// the member's own. A routine's run and the hub are no person either.
#[test]
fn a_page_a_routine_and_the_hub_never_mark_it() {
    let mut w = World::new();
    let project = w.project("Launch");
    let (_, opened) = agents_discussion(&mut w, &project, "Pricing plan");

    // A Sidebar Page of the project, sending "via page" while the member views it.
    let publish = SidebarPageUpsert {
        project: Some(project.clone()),
        home: false,
        slug: Some("triage".into()),
        title: Some("Release board".into()),
        icon: Some("kanban".into()),
        bundle_sha256: format!("sha256:{:064x}", 7),
        ..Default::default()
    };
    let page = match w.ok(w.member(), Command::SidebarPageUpsert(publish)).output {
        Output::SidebarPage { id, .. } => id,
        other => panic!("not a page: {other:?}"),
    };
    let via_page = Actor::Page { page: page.clone(), member: w.owner.clone() };
    assert_eq!(via_page.page().map(|(_, member)| member), Some(&w.owner), "the premise: a page's actor names the member");
    w.ok(via_page, send(&opened, "[via page] retry the deploy"));
    let thread = row(&w, &opened);
    assert!(matches!(&thread.queued.last().unwrap().by, Actor::Page { page: p, .. } if p == &page), "the premise: queued as the page's: {:?}", thread.queued);
    assert_eq!(thread.joined_at, None, "a page's message is no member's");
    assert!(!SqliteStore::listed_as_discussion(&thread), "nor does it list it among the member's Discussions");

    // A routine's run of the project.
    let create = serde_json::json!({ "name": "routine.create", "args": {
        "scope": { "kind": "project", "project": project },
        "name": "CI watch", "when": { "kind": "manual" },
        "does": { "kind": "check", "name": "ci" },
    } });
    let routine: RoutineId = made(&w.ok(w.member(), serde_json::from_value(create).unwrap()));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    w.ok(Actor::Routine { routine }, send(&opened, "CI is red"));
    assert_eq!(row(&w, &opened).joined_at, None, "a routine's message is no member's");

    // The hub.
    w.hub(send(&opened, "From the hub")).expect("the hub writes in a thread");
    assert_eq!(row(&w, &opened).joined_at, None, "the hub's message is no member's");
    assert!(!SqliteStore::listed_as_discussion(&row(&w, &opened)));
    assert!(slim(&w, &opened).get("joined_at").is_none());
}

fn workspace(w: &World) -> Workspace {
    w.store.find(WORKSPACE_KEY).unwrap().unwrap()
}

fn migrate(id: &str) -> Envelope {
    Envelope::new(id, Actor::Hub, Command::HubLegacyJoinedAt(NoArgs {}))
}

/// A new workspace holds no row from before `joined_at` was kept: it starts
/// settled, and the hub's first start marks nothing.
#[test]
fn a_new_workspace_has_nothing_from_before_joined_at() {
    let mut w = World::new();
    assert!(workspace(&w).threads_joined_at_settled, "a new workspace starts settled");
    let out = w.store.apply(&migrate("migrate-legacy-joined-at-v1"), w.now).unwrap();
    assert!(matches!(out.output, Output::Skipped { .. }), "{:?}", out.output);
    assert!(workspace(&w).threads_joined_at_settled);
}

/// M1: a row from before `joined_at` was kept, whose last turn a member's
/// message took, is read as the member's by the hub (`turn_by`) and as an
/// agent's by a list reading the row cut to what it draws (no `turn_by` at
/// rest). `hub.legacy_joined_at`, said as the hub starts, gives it
/// `joined_at` once per record, as of its last turn's end, so both agree;
/// nothing else is touched, and a repeat changes nothing, even for a row a
/// member's turn took since without a `joined_at`.
#[test]
fn discussions_from_before_joined_at_whose_last_turn_was_a_members_are_given_it_once() {
    let dir = std::env::temp_dir().join(format!("pill-legacy-joined-at-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let project = w.project("Launch");
    let mut ids = pill_proto::IdGen::new();
    let turns: Vec<TurnId> = (0..4).map(|n| ids.id::<TurnId>(START + n)).collect();
    let rewrite = |w: &World, thread: &ThreadId, change: &dyn Fn(&mut Thread)| {
        let mut thread_row = row(w, thread);
        change(&mut thread_row);
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute("UPDATE r_thread SET body = ?1 WHERE id = ?2", rusqlite::params![serde_json::to_string(&thread_row).unwrap(), thread.as_str()]).unwrap();
    };
    let member = w.member();
    let ended = |at: Millis, n: usize| Some(TurnOver { turn: turns[n].clone(), how: HowEnded::Completed, reason: None, at, tried: Vec::new() });
    let hub_origin: ThreadOrigin = serde_json::from_value(serde_json::json!({ "kind": "hub", "why": "Stale work" })).unwrap();

    // An agent's discussion the member wrote in, its turn ended: as an
    // upgraded record holds it.
    let (hive, legacy) = agents_discussion(&mut w, &project, "Pricing plan");
    let ended_at = w.now - 5 * MINUTE;
    rewrite(&w, &legacy, &|t| {
        t.turn_by = Some(member.clone());
        t.joined_at = None;
        t.last_turn = ended(ended_at, 0);
        t.last_at = Some(ended_at - MINUTE);
    });
    // The hub's, the member's turn running still (no `last_turn`): as of
    // its last activity.
    let (_, hubs) = agents_discussion(&mut w, &project, "Stale work");
    let active_at = w.now - 2 * MINUTE;
    rewrite(&w, &hubs, &|t| {
        t.origin = hub_origin.clone();
        t.turn_by = Some(member.clone());
        t.joined_at = None;
        t.last_turn = None;
        t.last_at = Some(active_at);
    });
    // Left as they are: an agent's whose last turn an agent took, one the
    // member wrote in since G15 (it has its own), and the member's own.
    let (_, agents) = agents_discussion(&mut w, &project, "Hiring plan");
    rewrite(&w, &agents, &|t| {
        t.turn_by = Some(World::agent(&hive));
        t.last_turn = ended(ended_at, 1);
    });
    let (_, kept) = agents_discussion(&mut w, &project, "Roadmap");
    rewrite(&w, &kept, &|t| {
        t.turn_by = Some(member.clone());
        t.joined_at = Some(42);
        t.last_turn = ended(ended_at, 2);
    });
    // No turn ended and no activity kept: as of now.
    let (_, quiet) = agents_discussion(&mut w, &project, "Quiet plan");
    rewrite(&w, &quiet, &|t| {
        t.turn_by = Some(member.clone());
        t.joined_at = None;
        t.last_turn = None;
        t.last_at = None;
    });
    let own = w.discussion(&project, "My notes");
    rewrite(&w, &own, &|t| {
        t.turn_by = Some(member.clone());
        t.joined_at = None;
        t.last_turn = ended(ended_at, 3);
    });

    // The premise: split at rest. The hub reads it as the member's by
    // `turn_by`; the row cut for a list has neither `turn_by` nor
    // `joined_at`.
    for id in [&legacy, &hubs, &quiet] {
        let mut thread = row(&w, id);
        assert!(thread.members_discussion() && thread.joined_at.is_none(), "the premise: {id}");
        thread.state = ThreadState::Warm;
        let cut: serde_json::Value = serde_json::from_str(&slim_thread(&thread)).unwrap();
        assert!(cut.get("turn_by").is_none() && cut.get("joined_at").is_none(), "the premise, split at rest: {cut}");
    }
    let before_agents = row(&w, &agents);
    let before_own = row(&w, &own);
    // As an upgraded record holds its workspace: without the mark.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE r_workspace SET body = json_remove(body, '$.threads_joined_at_settled')", []).unwrap();
    drop(raw);
    assert!(!workspace(&w).threads_joined_at_settled, "the premise: a record from before");
    let rev_before = w.store.revision();

    // Never a member's or an agent's to send.
    for actor in [w.member(), World::agent(&hive)] {
        assert!(w.store.apply(&Envelope::new(format!("not-hub-{actor:?}"), actor, Command::HubLegacyJoinedAt(NoArgs {})), w.now).is_err());
    }
    assert_eq!(row(&w, &legacy).joined_at, None, "a refused send marks nothing");

    let out = w.store.apply(&migrate("migrate-legacy-joined-at-v1"), w.now).unwrap();
    assert!(matches!(out.output, Output::Done), "{:?}", out.output);
    assert!(workspace(&w).threads_joined_at_settled, "marked done on the record");
    assert_eq!(row(&w, &legacy).joined_at, Some(ended_at), "as of its last turn's end");
    assert_eq!(row(&w, &hubs).joined_at, Some(active_at), "no turn ended: as of its last activity");
    assert_eq!(row(&w, &quiet).joined_at, Some(w.now), "neither: as of now");
    // Every device is told: each row given it is in the sync feed since.
    let synced: Vec<Thread> = w
        .store
        .changes_since(SyncCollection::Threads, rev_before)
        .unwrap()
        .into_iter()
        .filter_map(|change| match change {
            Change::Put { row: AnyRow::Thread(thread) } => Some(thread),
            _ => None,
        })
        .collect();
    for (id, at) in [(&legacy, ended_at), (&hubs, active_at), (&quiet, w.now)] {
        let thread = synced.iter().find(|t| &t.id == id).unwrap_or_else(|| panic!("{id} is synced: {synced:?}"));
        assert_eq!(thread.joined_at, Some(at), "{id} synced with its joined_at");
    }
    for id in [&agents, &kept, &own] {
        assert!(!synced.iter().any(|t| &t.id == id), "{id} untouched, not synced");
    }
    for id in [&legacy, &hubs, &quiet] {
        let mut thread = row(&w, id);
        assert!(SqliteStore::listed_as_discussion(&thread), "{id}");
        thread.state = ThreadState::Warm;
        let cut: serde_json::Value = serde_json::from_str(&slim_thread(&thread)).unwrap();
        assert_eq!(cut["joined_at"], serde_json::json!(thread.joined_at.unwrap()), "a list reads it as the hub does: {cut}");
    }
    assert_eq!(row(&w, &agents), before_agents, "an agent's last turn: untouched");
    assert_eq!(row(&w, &kept).joined_at, Some(42), "one that has it keeps it");
    assert_eq!(row(&w, &own), before_own, "the member's own discussion: untouched");

    // The next start: the same id replays.
    let again = w.store.apply(&migrate("migrate-legacy-joined-at-v1"), w.now).unwrap();
    assert!(again.replayed);

    // Since: the member's agent-to-agent message to an agent's discussion
    // takes its next turn as theirs (`turn_by` a member) but is no message
    // of theirs in it, so it keeps no `joined_at`. A later start, under a
    // new id once the command log forgot the first, is skipped by the
    // record's own mark and leaves it so.
    w.pass(HOUR);
    let (_, since) = agents_discussion(&mut w, &project, "Vendor review");
    let a2a: pill_proto::assistant::A2aSend = serde_json::from_value(serde_json::json!({
        "to": { "kind": "thread", "thread": since },
        "text": "Please check the vendor terms",
    }))
    .unwrap();
    w.ok(w.member(), Command::AssistantA2aSend(a2a));
    running(&mut w, &since);
    let taken = row(&w, &since);
    assert!(matches!(taken.turn_by, Some(Actor::Member { .. })) && taken.joined_at.is_none(), "the premise: {:?}", taken.turn_by);
    let later = w.store.apply(&migrate("migrate-legacy-joined-at-v1-after-retention"), w.now).unwrap();
    assert!(matches!(later.output, Output::Skipped { .. }), "{:?}", later.output);
    assert_eq!(row(&w, &since).joined_at, None, "a row since is never read as from before");
    assert_eq!(row(&w, &legacy).joined_at, Some(ended_at), "set once");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}
