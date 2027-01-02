//! A member forks a thread (`thread.fork`): who may, which threads may be
//! forked (a settled one too, never a channel's conversation), what the fork
//! takes from its source and what it never does, the version and piece it
//! is forked at, and that a fork is a thread of its own, never a helper.
//! The transcript copy itself is the hub's (`Transcripts::fork_copy`).
//!
//! Run with `cargo test -p pill-record --test threads forks::`.

use crate::common;

use std::sync::{Arc, Mutex};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, Said, SqliteStore, Transcripts};
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";

/// The messages members sent, as a transcript would have them: what
/// `thread.edit` reads, to make a thread's versions.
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

fn world(sent: &Sent) -> World {
    World::with(SqliteStore::in_memory().unwrap().with_transcripts(Box::new(sent.clone())))
}

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread is there")
}

fn threads(w: &World) -> Vec<Thread> {
    w.store.all::<Thread>().unwrap()
}

fn fork(thread: &ThreadId, upto: Option<u64>, version: Option<u32>) -> Command {
    Command::ThreadFork(ThreadFork { thread: thread.clone(), upto, version, title: None, id: None, copied: None })
}

fn question(title: &str) -> AskRaise {
    AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: None,
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(PartKind::Text.example()).expect("an example is a part")],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    }
}

fn forked(w: &mut World, command: Command) -> (ThreadId, Applied) {
    let applied = w.ok(w.member(), command);
    (made(&applied), applied)
}

/// Only the member forks: a thread (its own source's agent too), a routine's
/// run or the hub is refused, and no thread is made.
#[test]
fn only_the_member_forks_a_thread() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    let before = threads(&w).len();

    let refused = w.refused(World::agent(&notes), fork(&notes, None, None));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");
    let refused = w.hub(fork(&notes, None, None)).unwrap_err();
    assert!(matches!(refused, Rejected::MembersOnly { .. } | Rejected::HubOnly { .. } | Rejected::NotAllowed { .. }), "{refused:?}");
    assert_eq!(threads(&w).len(), before, "nothing was made");

    // A source that is not there reads as one.
    let ghost: ThreadId = "thr_01JD0000000000000000000000".parse().unwrap();
    let refused = w.refused(w.member(), fork(&ghost, None, None));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");
}

/// A fork's sandbox starts from the template its source was started with.
#[test]
fn a_fork_keeps_its_sources_sandbox_template() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let create: Command = serde_json::from_value(serde_json::json!({ "name": "thread.create", "args": { "title": "On t3os", "sandbox_image": "t3os" } })).unwrap();
    let applied = w.ok(w.member(), create);
    let source: ThreadId = made(&applied);
    let (fork_id, _) = forked(&mut w, fork(&source, Some(3), None));
    assert_eq!(row(&w, &fork_id).sandbox_image.as_deref(), Some("t3os"));
}

/// A fork shows its source's Connect cards, so what the member said Not now
/// to there stays said; the source's later ones are its own.
#[test]
fn a_fork_keeps_what_its_source_was_told_not_to_offer() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let source = w.thread(None, "Plan the launch");
    let not_now = |id: &str| command("integration.suggest_dismiss", json!({ "thread": source, "integrations": [id] }));
    w.ok(w.member(), not_now("linear"));
    let (fork_id, _) = forked(&mut w, fork(&source, Some(3), None));
    w.ok(w.member(), not_now("notion"));
    assert_eq!(row(&w, &fork_id).suggestions_dismissed, ["linear"]);
    assert_eq!(row(&w, &source).suggestions_dismissed, ["linear", "notion"]);
}

/// A fork of a thread that works in its folder itself gets a worktree of its
/// own there: the two never edit one folder.
#[test]
fn a_fork_never_shares_its_sources_folder() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let create: Command = serde_json::from_value(serde_json::json!({ "name": "thread.create", "args": { "title": "In its worktree", "folder": "/code/site-wt-fix", "worktree": false } })).unwrap();
    let source: ThreadId = made(&w.ok(w.member(), create));
    assert!(row(&w, &source).shares_folder);
    let (fork_id, _) = forked(&mut w, fork(&source, Some(3), None));
    let fork = row(&w, &fork_id);
    assert_eq!((fork.folder.as_deref(), fork.shares_folder), (Some("/code/site-wt-fix"), false));
}

/// A fork is a thread of the member's in its source's project and role, on
/// its model and harness, under its source as a fork: titled as the source,
/// marked as a fork (the member's own title when one is given), active, and
/// forked at the piece named. Its making is said twice: as a thread made
/// and as a fork of its source.
#[test]
fn a_fork_is_a_thread_of_its_own_under_its_source() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let launch = w.project("Spring launch");
    let source = w.discussion(&launch, "Plan the launch page");
    let at = row(&w, &source);

    let (fork_id, applied) = forked(&mut w, fork(&source, Some(3), None));
    let made = events_of(&applied.events, EventKind::ThreadCreated);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].detail["forked_from"], source.to_string());
    let said = events_of(&applied.events, EventKind::ThreadForked);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].detail["from"], source.to_string());
    assert_eq!(said[0].detail["upto"], 3);
    assert_eq!(said[0].detail["version"], 1);

    let f = row(&w, &fork_id);
    assert_ne!(f.id, source);
    assert_eq!(f.title, "Plan the launch page (fork)");
    assert_eq!(f.named_by, NamedBy::Auto);
    assert_eq!(f.project, Some(launch.clone()));
    assert_eq!(f.role, at.role, "a discussion's fork is a discussion with the same Hive");
    assert_eq!((f.model.clone(), f.harness.clone(), f.effort.clone(), f.chosen), (at.model.clone(), at.harness.clone(), at.effort.clone(), at.chosen));
    assert_eq!((f.place.clone(), f.folder.clone(), f.target.clone()), (at.place.clone(), at.folder.clone(), at.target.clone()));
    assert_eq!(f.parent, Some(ThreadParent { thread: source.clone(), parent_as: ParentAs::Fork }));
    assert!(matches!(f.origin, ThreadOrigin::Member { .. }));
    assert_ne!(f.state, ThreadState::Archived);
    assert_eq!(f.forked_from_seq, Some(3));
    assert!(f.assistant.is_none() && f.reply_on.is_none());

    // The member's own title, as typed, is kept.
    let mut titled = ThreadFork { thread: source.clone(), upto: None, version: None, title: Some("  Try a darker hero ".into()), id: None, copied: None };
    let (other, _) = forked(&mut w, Command::ThreadFork(titled.clone()));
    let other = row(&w, &other);
    assert_eq!((other.title.as_str(), other.named_by, other.forked_from_seq), ("Try a darker hero", NamedBy::Member, None));
    titled.title = Some("   ".into());
    let refused = w.refused(w.member(), Command::ThreadFork(titled));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
}

/// A settled thread may be forked: the fork starts active, and the source
/// stays settled.
#[test]
fn a_settled_thread_forks_into_an_active_one() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    w.ok(w.member(), command("thread.archive", json!({ "thread": notes })));
    assert_eq!(row(&w, &notes).state, ThreadState::Archived);

    let (f, _) = forked(&mut w, fork(&notes, None, None));
    assert_ne!(row(&w, &f).state, ThreadState::Archived, "the fork is active");
    assert_eq!(row(&w, &notes).state, ThreadState::Archived, "its source stays settled");
}

/// Nothing the source holds or waits on comes with its fork: not its
/// claim (the item stays the source's), its open asks, the messages queued
/// for it, its pin, its place in the member's order, its snooze, the
/// outcomes it is linked to, or its versions.
#[test]
fn nothing_the_source_holds_comes_with_its_fork() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch page");
    let page = w.thread(Some(&launch), "Build the page");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Build the page"));
    w.claim(&page, &item, HOUR).expect("the thread claims its task");
    w.ok(w.member(), command("thread.link", json!({ "thread": page, "outcome": outcome })));
    w.ok(w.member(), command("thread.pin", json!({ "thread": page })));
    w.ok(w.member(), command("thread.snooze", json!({ "thread": page, "until": 4_102_444_800_000u64 })));
    w.ok(w.member(), command("thread.send", json!({ "thread": page, "text": "Use the blue hero" })));
    let raised = w.ok(World::agent(&page), Command::AskRaise(question("Which blue?")));
    let ask: AskId = match raised.output {
        Output::Raised { ask } => ask.id,
        other => panic!("{other:?}"),
    };
    sent.say(&page, 2, &w.owner, "Use the blue hero");
    let source = row(&w, &page);
    assert!(source.pinned && !source.outcomes.is_empty() && source.snoozed_until.is_some());

    let (f, _) = forked(&mut w, fork(&page, None, None));
    let f = row(&w, &f);
    assert!(f.queued.is_empty(), "no queued message");
    assert!(!f.pinned, "no pin");
    assert!(f.rank.is_none(), "no place in the member's order");
    assert!(f.snoozed_until.is_none(), "no snooze");
    assert!(f.outcomes.is_empty(), "no outcome");
    assert!(f.versions.is_empty(), "a clean first version");
    assert!(f.node_paths.is_empty() && f.waits_on_helpers.is_empty() && f.peer_questions.is_empty());
    assert!(f.turn.is_none() && f.running_since.is_none() && f.turn_by.is_none());
    assert_eq!(f.paths, source.paths, "the task's paths are the source's");
    assert_eq!(w.item(&item).claim.map(|claim| claim.thread), Some(page.clone()), "the item stays claimed by the source");
    let theirs = w.ask(&ask);
    assert_eq!(theirs.thread.as_ref(), Some(&page), "the ask stays the source's");
    assert_eq!(theirs.state, AskState::Open);
    let row_after = row(&w, &page);
    assert_eq!((row_after.pinned, row_after.queued.len(), row_after.outcomes.len()), (true, source.queued.len(), 1), "the source is as it was");
}

/// A fork names the version it was forked from and a piece that version
/// shows: a version the thread lacks, piece 0, or a piece the version does
/// not show is refused, and nothing is made.
#[test]
fn a_fork_names_a_version_and_a_piece_it_shows() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    let before = threads(&w).len();
    // A thread never edited has its first version alone.
    let refused = w.refused(w.member(), fork(&notes, None, Some(2)));
    assert!(refused.to_string().contains("no version 2"), "{refused}");
    let refused = w.refused(w.member(), fork(&notes, Some(0), None));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(threads(&w).len(), before);

    // Version 1 wrote pieces 1..=6; the member's message at 4 is edited:
    // version 2 shows 1..=3 until its first turn writes its own.
    sent.say(&notes, 4, &w.owner, "Draft the notes for 4.2");
    w.ok(w.member(), command("thread.edit", json!({ "thread": notes, "message": 4, "text": "Draft the notes for 4.3" })));
    assert_eq!(ThreadVersion::current(&row(&w, &notes).versions), 2);
    let refused = w.refused(w.member(), fork(&notes, Some(5), None));
    assert!(refused.to_string().contains("does not show piece 5"), "{refused}");
    let refused = w.refused(w.member(), fork(&notes, Some(5), Some(2)));
    assert!(refused.to_string().contains("does not show piece 5"), "{refused}");
    assert_eq!(threads(&w).len(), before);

    // Version 1 shows piece 5; version 2 shows piece 2.
    let (old, applied) = forked(&mut w, fork(&notes, Some(5), Some(1)));
    assert_eq!(events_of(&applied.events, EventKind::ThreadForked)[0].detail["version"], 1);
    assert!(row(&w, &old).versions.is_empty(), "its fork starts as one version");
    let (new, applied) = forked(&mut w, fork(&notes, Some(2), None));
    assert_eq!(events_of(&applied.events, EventKind::ThreadForked)[0].detail["version"], 2);
    assert_eq!(row(&w, &new).forked_from_seq, Some(2));

    // The version the hub copied is the one read as forked from, even when
    // the source was made newer between the copy and the record (here:
    // the copy was of version 1, the newest is 2). What was copied is the
    // fork's row's last line before its first turn; a fork told again as
    // its caller sent it is the same fork.
    let copied = ForkCopied { version: 1, last_seq: 5, last_line: "Notes drafted".into(), last_at: Some(1_700_000_000_000) };
    let filled = Command::ThreadFork(ThreadFork { thread: notes.clone(), upto: None, version: None, title: None, id: None, copied: Some(copied) });
    let told = w.envelope(w.member(), filled);
    let applied = w.store.apply(&told, w.now).unwrap();
    assert_eq!(events_of(&applied.events, EventKind::ThreadForked)[0].detail["version"], 1);
    let f = row(&w, &made::<ThreadId>(&applied));
    assert_eq!((f.last_seq, f.last_line.as_str(), f.last_at), (5, "Notes drafted", Some(1_700_000_000_000)));
    let again = w.store.apply(&Envelope { command: fork(&notes, None, None), ..told }, w.now).unwrap();
    assert!(again.replayed, "{again:?}");
    assert_eq!(made::<ThreadId>(&again), f.id);
}

/// A fork of a fork is marked as one once: its title never doubles the
/// mark.
#[test]
fn a_fork_of_a_fork_is_marked_once() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    let (first, _) = forked(&mut w, fork(&notes, None, None));
    assert_eq!(row(&w, &first).title, "Release notes (fork)");
    let (second, _) = forked(&mut w, fork(&first, None, None));
    assert_eq!(row(&w, &second).title, "Release notes (fork)");
}

/// A channel's conversation (the owner's own on a line, as any contact's)
/// is never forked: its words are the people's on that line. A thread at
/// Home with no line is forked as any other.
#[test]
fn a_channels_conversation_is_never_forked() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let owner = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(owner.clone()), ..ChannelAdd::default() }),
    );
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", owner, "what's on today?", 1)));
    let line = threads(&w).into_iter().find(|t| t.assistant.is_some()).expect("the owner's conversation on the line").id;
    let before = threads(&w).len();

    let refused = w.refused(w.member(), fork(&line, None, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(refused.to_string().contains("channel"), "{refused}");
    assert_eq!(threads(&w).len(), before, "nothing was made");

    // A Home thread of the member's, with no line, is forked.
    let home = w.thread(None, "Plan the weekend");
    let (f, _) = forked(&mut w, fork(&home, None, None));
    assert_eq!(row(&w, &f).project, None);
}

/// A fork that waits for room is never listed to its source as a queued
/// helper (`queued_helpers`); a helper of the source waiting there is.
#[test]
fn a_queued_fork_is_never_listed_as_its_sources_queued_helper() {
    let sent = Sent::default();
    let mut w = world(&sent);
    w.place("The Mac", 2);
    let notes = w.thread(None, "Release notes");
    let (f, _) = forked(&mut w, fork(&notes, None, None));
    let going = w.thread(None, "Already going");
    let wants = |thread: &ThreadId| Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false });
    // The source runs (only a running parent's harness asks for a helper), and another thread takes the last room.
    assert_eq!(w.hub(wants(&notes)).unwrap().output, Output::Started, "the premise: the source runs");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started, "the premise: it takes the place's last room");
    let waits = w.hub(wants(&f)).unwrap().output;
    assert!(matches!(waits, Output::Queued { .. }), "the premise: the fork waits for room: {waits:?}");
    assert_eq!(row(&w, &f).state, ThreadState::Queued);
    let asked = HelperWanted { id: None, parent: notes.clone(), title: "Look up the changelog".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    let helper = match w.hub(Command::HubHelperWanted(asked)).unwrap_or_else(|err| panic!("the premise: the running source asks for a helper: {err:?}")).output {
        Output::Queued { who: Runner::Thread { thread }, .. } => thread,
        other => panic!("the premise: the helper waits for room: {other:?}"),
    };
    let told: Vec<ThreadId> = w.store.queued_helpers(&notes).unwrap().into_iter().map(|h| h.thread).collect();
    assert_eq!(told, vec![helper], "its helper is listed, its fork never");
}

/// A fork is never a helper of its source: no helper parent, so its source
/// never waits on it, it is never walked for a read-only role, and it is
/// listed as a thread of its own.
#[test]
fn a_fork_is_never_its_sources_helper() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    let (f, _) = forked(&mut w, fork(&notes, None, None));
    let f = row(&w, &f);
    assert_eq!(helper_parent(f.parent.as_ref()), None);
    // The source waits on no fork: one is no helper of its own.
    let refused = w.refused(World::agent(&notes), Command::ThreadWaitHelpers(ThreadWaitHelpers { thread: None, mode: None, indefinite: None, helpers: vec![f.id.clone()], clear: false, wake_on_blocked: false, timeout_ms: None }));
    assert!(matches!(refused, Rejected::Invalid { .. }) && refused.to_string().contains("is not a helper"), "{refused:?}");
    assert!(row(&w, &notes).waits_on_helpers.is_empty());
    // Nobody names a fork as a new thread's parent: only `thread.fork` makes one.
    let mut create = new_thread(None, "Not a fork");
    create.parent = Some(ThreadParent { thread: notes.clone(), parent_as: ParentAs::Fork });
    let refused = w.refused(w.member(), Command::ThreadCreate(create));
    assert!(matches!(refused, Rejected::Invalid { .. }) && refused.to_string().contains("thread.fork"), "{refused:?}");
    // A read-only walk stops at a fork.
    let reads_only = reads_only_through_helpers::<()>(&f.id, |id| Ok(Some((id == &notes, if id == &f.id { helper_parent(f.parent.as_ref()) } else { None })))).unwrap();
    assert!(!reads_only, "the source's role is never walked to from its fork");
    // Background only as a helper is: a fork is never one.
    assert_ne!(f.idle_priority(), pill_proto::wire::IdlePriority::Low, "{:?}", f.idle_priority());
}

/// A fork keeps its source's own prompt cache lifetime
/// (`thread.set_prompt_cache_ttl`), as it keeps its place.
#[test]
fn a_fork_keeps_its_sources_prompt_cache_lifetime() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let launch = w.project("Spring launch");
    let source = w.discussion(&launch, "Plan the launch page");
    let set = Command::ThreadSetPromptCacheTtl(ThreadSetPromptCacheTtl { thread: source.clone(), prompt_cache_ttl: Some(PromptCacheTtl::Long1h) });
    w.ok(w.member(), set);
    let (fork_id, _) = forked(&mut w, fork(&source, Some(3), None));
    assert_eq!(row(&w, &fork_id).prompt_cache_ttl, Some(PromptCacheTtl::Long1h));
}
