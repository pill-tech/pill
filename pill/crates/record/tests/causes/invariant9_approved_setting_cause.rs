//! Invariant 9 across a yes to a setting: a setting asked for on a
//! routine's run's doing, or said yes to on one, stays that run's once it is
//! done, whoever does it and whenever.
//!
//! A setting the record applies itself on the member's yes
//! (`setting::answered`) writes its own events and its `setting.changed`
//! line on the run's behalf: the run that raised the ask
//! (`Ask::from_routine`, or its history for an ask an older hub kept), or
//! the run the yes to it, or the answer that completed it, was given on
//! (the owner's assistant thread answering for the member on a routine's
//! turn), also when that answer is given in the very step that applies it.
//! A yes that lapsed (its role changed since) says so too: the ask's
//! withdrawal and what the asking thread is told. Several answers in one
//! step each keep their own: a routine's never spills onto the next.
//! A change that is the member's own (`pill_proto::members_own_change`: a
//! key set up) is never the assistant's to say yes to, on a routine's turn
//! or not; its key, given on one, still makes it that run's.
//!
//! A setting the hub finishes (`hub_finishes`), sent again as the member on
//! his yes (`setting-approved:<ask>:<part>`), and the hub's use of the
//! answer after it (`setting-used:<ask>:<part>`, its `setting.changed`),
//! are that run's doing too; a field only the hub fills in
//! (`hub_filled`) may differ from what the ask kept, and nothing else may.
//!
//! A person's settings still set routines off: an ask raised and said yes
//! to on a person's turn, also when the assistant thread is on a routine's
//! turn by the time the hub finishes it.
//!
//! Run with `cargo test -p pill-record --test causes invariant9_approved_setting_cause::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore};
use serde_json::json;

// ------------------------------------------------------------- the world

struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Ops {
    /// Kept for as long as the test runs: the record lives in it.
    _dir: TempDir,
    path: std::path::PathBuf,
    ops: ProjectId,
}

/// A project with its Hive and room for every thread's turn, kept on disk
/// so the test can write the record as an older hub left it.
fn world(name: &str) -> (World, Ops) {
    let dir = std::env::temp_dir().join(format!(
        "pill-inv9-approved-setting-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let ops = w.project("Ops");
    w.hive(&ops);
    let office = w.place("The office machine", 16);
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces { project: ops.clone(), threads: Some(vec![PlaceSwitch { place: office, on: true }]), jobs: None, job_box: None }),
    );
    (w, Ops { _dir: TempDir(dir), path, ops })
}

fn in_project(project: &ProjectId) -> Scope {
    Scope::Project { project: project.clone() }
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A routine of the project that posts into `shared`, a discussion people
/// work in.
fn poster_into(w: &mut World, project: &ProjectId, shared: &ThreadId) -> RoutineId {
    let n = w.store.all::<Routine>().unwrap().len();
    let create = RoutineCreate {
        id: None,
        scope: in_project(project),
        name: format!("Morning post {n}"),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Post the summary.".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: shared.clone() }, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

fn wants(thread: &ThreadId, person_waiting: bool) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting, move_up_only_if_queued: false })
}

/// A thread on a turn that took the member's own message.
fn on_his_turn(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Keep going".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(w.hub(wants(thread, true)).unwrap().output, Output::Started, "{thread} starts at once");
    let row = thread_row(w, thread);
    assert!(matches!((&row.state, &row.turn_by), (ThreadState::Running, Some(Actor::Member { .. }))), "{row:?}");
    assert!(row.turn_routine.is_none(), "his turn: {row:?}");
}

/// Ends the turn a thread runs, its message taken.
fn turn_over(w: &mut World, thread: &ThreadId) {
    if let Some(took) = thread_row(w, thread).may_take().map(str::to_owned) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
    }
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

/// A person's whole turn on `thread`, after whatever ran before it.
fn his_turn_runs(w: &mut World, thread: &ThreadId) {
    on_his_turn(w, thread);
    turn_over(w, thread);
}

/// `shared` on the turn `poster`'s run started.
fn on_the_posters_turn(w: &mut World, poster: &RoutineId, shared: &ThreadId) {
    // A routine runs at most once a minute.
    w.pass(61_000);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: poster.clone() }));
    assert_eq!(w.hub(wants(shared, false)).unwrap().output, Output::Started, "{shared} starts at once");
    assert_eq!(thread_row(w, shared).turn_routine.as_ref(), Some(poster), "the routine's turn");
}

/// A discussion of the project, on the turn a routine's run started there:
/// the discussion and the routine.
fn on_a_routines_turn(w: &mut World, project: &ProjectId) -> (ThreadId, RoutineId) {
    let n = w.store.all::<Thread>().unwrap().len();
    let shared = w.discussion(project, &format!("Shared {n}"));
    let poster = poster_into(w, project, &shared);
    on_the_posters_turn(w, &poster, &shared);
    (shared, poster)
}

/// A routine's turn ends, and a person's turn runs after it.
fn its_turn_ends(w: &mut World, thread: &ThreadId) {
    turn_over(w, thread);
    his_turn_runs(w, thread);
}

/// A thread of the project whose last turn was a person's, on no turn now.
fn a_persons_thread(w: &mut World, project: &ProjectId, title: &str) -> ThreadId {
    let thread = w.thread(Some(project), title);
    his_turn_runs(w, &thread);
    thread
}

// --------------------------------------------------------------- settings

fn gates(project: &ProjectId) -> Command {
    Command::ProjectSetGates(ProjectSetGates { project: project.clone(), gates: default_gates() })
}

fn rename(node: &NodeId, name: &str) -> Command {
    Command::NodeRename(NodeRename { node: node.clone(), name: name.into() })
}

fn join_token(multi: bool, digest: String) -> Command {
    Command::NodeJoinToken(NodeJoinToken { multi, expires: None, max_uses: None, digest })
}

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

fn a_node(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: digest(n) })))
}

fn role_update(args: serde_json::Value) -> Command {
    Command::RoleUpdate(serde_json::from_value(args).expect("a role's change"))
}

fn key_account(name: &str) -> Command {
    Command::AccountAdd(AccountAdd {
        name: name.into(),
        provider: "a provider".into(),
        kind: AccountKind::Key,
        plan: String::new(),
        format: "messages".into(),
        address: "https://models.example".into(),
        credential: String::new(),
        key_in: None,
        models: Default::default(),
        billed_by_use: false,
        serves: Serves::Any,
        key: None,
    })
}

/// A Git account signed in through pill.dev with no token named: a
/// thread's is asked with a part for its token, and applied by the record
/// itself on the member's yes.
fn git_account(login: &str) -> Command {
    Command::GitAccountAdd(GitAccountAdd {
        id: None,
        forge: Forge::Github,
        host: String::new(),
        base_url: None,
        login: login.into(),
        sign_in: GitSignIn::App { secret_ref: String::new(), how: GitAuth::Token },
        token: None,
    })
}

/// A setting `thread` asks for, raised as an ask of the member.
fn asks(w: &mut World, thread: &ThreadId, command: Command) -> Ask {
    let applied = w.ok(World::agent(thread), command);
    match &applied.output {
        Output::Raised { ask } => w.ask(&ask.id),
        other => panic!("no ask was raised: {other:?}"),
    }
}

fn answer_at(ask: &Ask, at: usize, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[at].id.clone(), value, through: "the app".into(), note: String::new(), expect_rev: None, note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new() })
}

fn say_yes(ask: &Ask) -> Command {
    answer_at(ask, 0, AnswerValue::Yes)
}

fn the_key() -> AnswerValue {
    AnswerValue::Given { kept: None, secret: None, saved: None, fresh: false, how_kept: None, replace: false, kept_for: None }
}

/// The setting kept in an ask's change.
fn kept_setting(w: &World, ask: &AskId) -> Command {
    match &w.ask(ask).parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => (**command).clone(),
        other => panic!("{other:?}"),
    }
}

/// The hub sends a setting it finishes again as the member, on his yes to
/// `ask` (`finish_held`).
fn hub_sends_again(w: &mut World, ask: &Ask, command: Command) -> Applied {
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), w.member(), command);
    w.store.apply(&envelope, w.now).unwrap()
}

/// Then the hub marks the yes used: its `setting.changed` line.
fn hub_uses(w: &mut World, ask: &Ask) -> Applied {
    let used = w
        .hub(Command::HubAnswerUsed(AnswerUse { ask: ask.id.clone(), part: ask.parts[0].id.clone(), draft: None, spend: None, last_message: None, unapplied: None }))
        .unwrap();
    assert_eq!(used.output, Output::AnswerUsed, "{:?}", used.output);
    used
}

// ------------------------------------------------------------ the check

type Said = (EventKind, u64, Option<String>);

fn said(event: &Event) -> Said {
    (event.kind, event.seq, event.detail.get("routine").and_then(|r| r.as_str()).map(str::to_owned))
}

/// The one event of `kind` a step wrote.
fn one(applied: &Applied, kind: EventKind) -> Said {
    let found: Vec<&Event> = applied.events.iter().filter(|e| e.kind == kind).collect();
    assert_eq!(found.len(), 1, "one {}: {:?}", kind.as_str(), applied.events);
    said(found[0])
}

/// The one event of `kind` a step wrote about `row`.
fn one_about(applied: &Applied, kind: EventKind, row: &RowRef) -> Said {
    let found: Vec<&Event> = applied.events.iter().filter(|e| e.kind == kind && &e.row == row).collect();
    assert_eq!(found.len(), 1, "one {} about {row:?}: {:?}", kind.as_str(), applied.events);
    said(found[0])
}

/// Every event of `kind` a step wrote, at least one.
fn all_of(applied: &Applied, kind: EventKind) -> Vec<Said> {
    let found: Vec<Said> = applied.events.iter().filter(|e| e.kind == kind).map(said).collect();
    assert!(!found.is_empty(), "a {}: {:?}", kind.as_str(), applied.events);
    found
}

/// A new routine of the workspace on `event`, set off by event `seq`.
fn trigger(w: &mut World, event: EventKind, seq: u64) -> Result<Applied, Rejected> {
    let name = event.as_str();
    let n = w.store.all::<Routine>().unwrap().len();
    let when = RoutineWhen::On { event: name.into(), filter: None, debounce_ms: Some(1_000), coalesce: true };
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: format!("Watch {name} {n}"), note: String::new(), reads: None, when, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.hub(Command::HubRoutineTriggerEvent(RoutineTriggerEvent {
        routine,
        event: name.into(),
        payload: None,
        cause: Some(seq),
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    }))
}

/// Event `seq` sets off no routine, refused as a routine's run's doing,
/// nor starts a run as its cause.
fn never_sets_off(w: &mut World, event: EventKind, seq: u64, what: &str) {
    let refused = trigger(w, event, seq);
    assert!(matches!(refused, Err(Rejected::NotAllowed { .. })), "{what}: {} {seq} sets a routine off: {refused:?}", event.as_str());
    let n = w.store.all::<Routine>().unwrap().len();
    let create = RoutineCreate { id: None, scope: Scope::Workspace, name: format!("By hand {n}"), note: String::new(), reads: None, when: RoutineWhen::Manual, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    let refused = w.hub(Command::HubRunStarted(RunStart { id: None, routine, asked: false, cause: Some(seq) }));
    assert!(matches!(refused, Err(Rejected::NotAllowed { .. })), "{what}: {} {seq} starts a run as its cause: {refused:?}", event.as_str());
}

/// Event `seq` is a person's doing: it sets a routine off.
fn sets_off(w: &mut World, event: EventKind, seq: u64, what: &str) {
    match trigger(w, event, seq) {
        Ok(ran) => assert!(matches!(ran.output, Output::Created { .. }), "{what}: {} {seq}: {:?}", event.as_str(), ran.output),
        Err(refused) => panic!("{what}: {} {seq} sets off no routine: {refused:?}", event.as_str()),
    }
}

/// Each of these says `routine`, and none sets a routine off.
fn the_runs(w: &mut World, said: &[Said], routine: &RoutineId, what: &str) {
    for (kind, seq, mark) in said {
        assert_eq!(mark.as_deref(), Some(routine.as_str()), "{what}: its {} says the routine", kind.as_str());
        never_sets_off(w, *kind, *seq, what);
    }
}

/// None of these says a routine, and each sets routines off.
fn a_persons(w: &mut World, said: &[Said], what: &str) {
    for (kind, seq, mark) in said {
        assert_eq!(mark.as_deref(), None, "{what}: its {} says no routine", kind.as_str());
        sets_off(w, *kind, *seq, what);
    }
}

/// What a direct setting's yes wrote: its project's `project.gates_set` and
/// its `setting.changed` line.
fn gates_set(applied: &Applied) -> [Said; 2] {
    [one(applied, EventKind::ProjectGatesSet), one(applied, EventKind::SettingChanged)]
}

/// The ask as an older hub kept it: no routine on the row.
fn as_an_older_hub_kept(o: &Ops, ask: &AskId) {
    let raw = rusqlite::Connection::open(&o.path).unwrap();
    let changed = raw.execute("UPDATE r_ask SET body = json_remove(body, '$.from_routine') WHERE id = ?1", [ask.as_str()]).unwrap();
    assert_eq!(changed, 1, "{ask} is there to rewrite");
}

// ------------------------------- the owner's assistant thread, for him

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

/// The member's iMessage line, his assistant's.
fn imessage(w: &mut World) {
    let at = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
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
            member_address: Some(at),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
}

/// The member writes on his line: to his assistant thread, opened for it
/// when he has none.
fn he_writes(w: &mut World, text: &str) -> ThreadId {
    let at = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at, text, 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// A turn of `thread` that takes everything waiting for it.
fn takes_all(w: &mut World, thread: &ThreadId) -> Thread {
    w.hub(wants(thread, false)).unwrap();
    let row = thread_row(w, thread);
    assert_eq!(row.state, ThreadState::Running, "{thread} runs: {row:?}");
    for message in &row.queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id.clone() })).unwrap();
    }
    row
}

fn ends(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

/// His assistant thread, after a first turn of his own.
fn his_assistant(w: &mut World) -> ThreadId {
    imessage(w);
    let mine = he_writes(w, "hi");
    takes_all(w, &mine);
    ends(w, &mine);
    mine
}

/// A routine of the workspace that turns in the owner's assistant thread.
fn brief_into(w: &mut World, assistant: &ThreadId) -> RoutineId {
    let n = w.store.all::<Routine>().unwrap().len();
    let create = RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: format!("Morning brief {n}"),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Look over what came in overnight".into(), thread: None, role: None, to: RoutineTarget::Thread { thread: assistant.clone() }, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

/// The owner's assistant thread, on a turn the brief's run started.
fn on_the_briefs_turn(w: &mut World, brief: &RoutineId, assistant: &ThreadId) {
    // A routine runs at most once a minute.
    w.pass(61_000);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: brief.clone() }));
    assert_eq!(takes_all(w, assistant).turn_routine.as_ref(), Some(brief), "the routine's turn of his assistant thread");
}

/// The brief's turn ends, and his own turn runs after it.
fn the_briefs_turn_ends(w: &mut World, assistant: &ThreadId) {
    ends(w, assistant);
    he_writes(w, "thanks");
    assert!(takes_all(w, assistant).turn_routine.is_none(), "his own turn");
    ends(w, assistant);
}

// -------------------- 1. a setting asked on a routine's turn, later yes

#[test]
fn a_setting_asked_on_a_routines_turn_stays_its_own_on_the_members_later_yes() {
    let (mut w, o) = world("direct-member-yes");
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let ask = asks(&mut w, &shared, gates(&o.ops));
    assert_eq!(ask.from_routine.as_ref(), Some(&poster), "the ask keeps the routine");
    its_turn_ends(&mut w, &shared);

    let yes = w.ok(w.member(), say_yes(&ask));
    the_runs(&mut w, &gates_set(&yes), &poster, "a setting the member's later yes applied");
}

/// A pinned page's change with where its words may have come from: held
/// with the hub's tags, and the run's once the member's later yes applies
/// it, tags and all.
#[test]
fn a_held_page_write_with_retention_sources_stays_the_runs_on_the_members_later_yes() {
    let (mut w, o) = world("held-write-sources");
    let tags = vec![RetentionSource { integration_id: "google-workspace".into(), profile_id: None, at: w.now }];
    let write = |body: &str, expected_version: Option<u32>, retention_sources: Vec<RetentionSource>| {
        Command::WikiWrite(WikiWrite {
            project: Some(o.ops.clone()),
            slug: "plan".into(),
            title: Some("Plan".into()),
            summary: Some("The plan".into()),
            body: body.into(),
            change_summary: "Figures added".into(),
            expected_version,
            retention_sources,
            ..WikiWrite::default()
        })
    };
    w.ok(w.member(), write("The plan.", None, Vec::new()));
    w.ok(w.member(), Command::WikiPin(WikiPin { project: Some(o.ops.clone()), slug: "plan".into(), pinned: true, ..Default::default() }));
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let ask = asks(&mut w, &shared, write("The plan, with figures.", Some(1), tags.clone()));
    assert_eq!(ask.from_routine.as_ref(), Some(&poster), "the ask keeps the routine");
    assert_eq!(kept_setting(&w, &ask.id).retention_sources(), vec![&tags], "and the hub's tags");
    its_turn_ends(&mut w, &shared);

    let yes = w.ok(w.member(), say_yes(&ask));
    let page = w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.slug == "plan").unwrap();
    assert_eq!((page.body.as_str(), &page.retention_sources), ("The plan, with figures.", &tags));
    let marks = [one(&yes, EventKind::WikiWritten), one(&yes, EventKind::SettingChanged)];
    the_runs(&mut w, &marks, &poster, "a held page's change the member's later yes applied");
}

// ------------- 2. a person's ask, the assistant's yes on a routine's turn

#[test]
fn the_owners_assistants_yes_on_a_routines_turn_applies_a_setting_as_that_runs() {
    let (mut w, o) = world("direct-assistant-yes");
    let mine = his_assistant(&mut w);
    let errands = a_persons_thread(&mut w, &o.ops, "Errands");
    let ask = asks(&mut w, &errands, gates(&o.ops));
    assert_eq!(ask.from_routine, None, "a person's ask");

    let brief = brief_into(&mut w, &mine);
    on_the_briefs_turn(&mut w, &brief, &mine);
    // Applied in the very step its yes is given: read from that step.
    let yes = w.ok(World::agent(&mine), say_yes(&ask));
    the_briefs_turn_ends(&mut w, &mine);
    the_runs(&mut w, &gates_set(&yes), &brief, "a setting the assistant's yes on a routine's turn applied");
}

// ------------------------------------------------ 3. a two-part setting

#[test]
fn a_two_part_setting_is_the_runs_whichever_of_its_answers_was_given_on_it() {
    let (mut w, _o) = world("two-parts");
    let mine = his_assistant(&mut w);
    let brief = brief_into(&mut w, &mine);
    let keys = w.thread(None, "Keys");

    // Its change said yes to on the brief's turn; its token given later by
    // the member himself.
    let first = asks(&mut w, &keys, git_account("team-bot"));
    assert_eq!((first.parts.len(), first.from_routine.as_ref()), (2, None), "a change and its token, a person's: {first:?}");
    on_the_briefs_turn(&mut w, &brief, &mine);
    let half = w.ok(World::agent(&mine), say_yes(&first));
    assert!(half.events.iter().all(|e| e.kind != EventKind::GitAccountAdded), "not before its token: {:?}", half.events);
    the_briefs_turn_ends(&mut w, &mine);
    let done = w.ok(w.member(), answer_at(&first, 1, the_key()));
    let marks = [one(&done, EventKind::GitAccountAdded), one(&done, EventKind::SettingChanged)];
    the_runs(&mut w, &marks, &brief, "a Git account whose yes was given on a routine's turn");

    // Its change said yes to by the member; its token given on the
    // brief's turn, in the very step that applies it.
    let second = asks(&mut w, &keys, git_account("other-bot"));
    w.ok(w.member(), say_yes(&second));
    on_the_briefs_turn(&mut w, &brief, &mine);
    let done = w.ok(World::agent(&mine), answer_at(&second, 1, the_key()));
    the_briefs_turn_ends(&mut w, &mine);
    let marks = [one(&done, EventKind::GitAccountAdded), one(&done, EventKind::SettingChanged)];
    the_runs(&mut w, &marks, &brief, "a Git account completed on a routine's turn");
    // Its token given first, on the brief's turn; its change said yes to
    // later by the member himself, in the step that applies it.
    let third = asks(&mut w, &keys, git_account("third-bot"));
    on_the_briefs_turn(&mut w, &brief, &mine);
    let half = w.ok(World::agent(&mine), answer_at(&third, 1, the_key()));
    assert!(half.events.iter().all(|e| e.kind != EventKind::GitAccountAdded), "not before its yes: {:?}", half.events);
    the_briefs_turn_ends(&mut w, &mine);
    let done = w.ok(w.member(), say_yes(&third));
    let marks = [one(&done, EventKind::GitAccountAdded), one(&done, EventKind::SettingChanged)];
    the_runs(&mut w, &marks, &brief, "a Git account whose token was given first on a routine's turn");
}

/// A key account (`hub_finishes`, #34851) asked with its key: the hub adds
/// it as the member once both are answered, and what it writes, and its
/// use of the yes, are the run any of its answers was given on: the key's
/// alone too, though the member's own yes (his alone to give) was not.
#[test]
fn a_two_part_setting_the_hub_finishes_is_the_runs_whichever_of_its_answers_was_given_on_it() {
    let (mut w, _o) = world("two-parts-hub");
    let mine = his_assistant(&mut w);
    let brief = brief_into(&mut w, &mine);
    let keys = w.thread(None, "Keys");
    let hub_added = |sent: &Applied, used: &Applied, name: &str| -> Vec<Said> {
        let account = RowRef::new(RowKind::Account, name);
        vec![one_about(sent, EventKind::AccountAdded, &account), one(used, EventKind::SettingChanged), one(used, EventKind::AnswerUsed)]
    };

    // Its change said yes to by the member; its key given on the brief's
    // turn: nothing added by the record, the hub sends it again after.
    let first = asks(&mut w, &keys, key_account("the team key"));
    assert_eq!((first.parts.len(), first.from_routine.as_ref()), (2, None), "a change and its key, a person's: {first:?}");
    w.ok(w.member(), say_yes(&first));
    on_the_briefs_turn(&mut w, &brief, &mine);
    let half = w.ok(World::agent(&mine), answer_at(&first, 1, the_key()));
    assert!(half.events.iter().all(|e| e.kind != EventKind::AccountAdded), "the hub finishes it: {:?}", half.events);
    the_briefs_turn_ends(&mut w, &mine);
    let kept = kept_setting(&w, &first.id);
    let sent = hub_sends_again(&mut w, &first, kept);
    let used = hub_uses(&mut w, &first);
    the_runs(&mut w, &hub_added(&sent, &used, "the team key"), &brief, "a key account whose key was given on a routine's turn");

    // Its change is the member's own to say yes to, never his assistant's
    // (`members_own_change`): refused on the brief's turn, nothing added;
    // the member's yes and key after it are a person's.
    let second = asks(&mut w, &keys, key_account("the other key"));
    on_the_briefs_turn(&mut w, &brief, &mine);
    let refused = w.refused(World::agent(&mine), say_yes(&second));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("is the member's own to approve")), "the assistant's yes to a key set up: {refused:?}");
    assert!(w.ask(&second.id).parts[0].answer.is_none(), "its change still waits on the member");
    the_briefs_turn_ends(&mut w, &mine);
    let half = w.ok(w.member(), say_yes(&second));
    assert!(half.events.iter().all(|e| e.kind != EventKind::AccountAdded), "not before its key: {:?}", half.events);
    let half = w.ok(w.member(), answer_at(&second, 1, the_key()));
    assert!(half.events.iter().all(|e| e.kind != EventKind::AccountAdded), "the hub finishes it: {:?}", half.events);
    let kept = kept_setting(&w, &second.id);
    let sent = hub_sends_again(&mut w, &second, kept);
    let used = hub_uses(&mut w, &second);
    for (kind, seq, mark) in hub_added(&sent, &used, "the other key") {
        assert_eq!(mark, None, "a key account the member answered himself after a routine's turn: its {} {seq} says no routine", kind.as_str());
    }

    // Both answered by the member himself: a person's, no run's.
    let third = asks(&mut w, &keys, key_account("the third key"));
    w.ok(w.member(), say_yes(&third));
    w.ok(w.member(), answer_at(&third, 1, the_key()));
    let kept = kept_setting(&w, &third.id);
    let sent = hub_sends_again(&mut w, &third, kept);
    let used = hub_uses(&mut w, &third);
    for (kind, _, mark) in hub_added(&sent, &used, "the third key") {
        assert_eq!(mark, None, "a key account both of whose answers were the member's: its {} says no routine", kind.as_str());
    }
}

// ------------------------------------------------- 4. a yes that lapsed

/// A yes to a role's change after the role changed: the ask withdrawn,
/// and the thread that asked told, each the run's doing.
fn lapses_for_the_run(w: &mut World, yes: &Applied, asker: &ThreadId, routine: &RoutineId, what: &str) {
    assert!(events_of(&yes.events, EventKind::RoleUpdated).is_empty(), "{what}: no change: {:?}", yes.events);
    let told = thread_row(w, asker);
    let message = told.queued.iter().find(|m| m.text.contains("the role changed after you proposed it")).unwrap_or_else(|| panic!("{what}: told: {:?}", told.queued));
    assert_eq!(message.from_routine.as_ref(), Some(routine), "{what}: what it is told is the run's");
    let mut marks = all_of(yes, EventKind::AskWithdrawn);
    marks.extend(all_of(yes, EventKind::ThreadMessageQueued));
    the_runs(w, &marks, routine, what);
}

#[test]
fn a_yes_that_lapsed_says_whose_run_it_was() {
    let (mut w, o) = world("lapsed");
    let careful = w.role("Careful", |r| r.scope = in_project(&o.ops));

    // Raised on a routine's turn.
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let ask = asks(&mut w, &shared, role_update(json!({ "role": careful, "at_once": 3 })));
    assert_eq!(ask.from_routine.as_ref(), Some(&poster), "the ask keeps the routine");
    its_turn_ends(&mut w, &shared);
    w.ok(w.member(), role_update(json!({ "role": careful, "reads_only": true })));
    let yes = w.ok(w.member(), say_yes(&ask));
    lapses_for_the_run(&mut w, &yes, &shared, &poster, "a lapsed yes to a routine's ask");

    // A person's ask, said yes to by the assistant on a routine's turn.
    let mine = his_assistant(&mut w);
    let errands = a_persons_thread(&mut w, &o.ops, "Errands");
    let ask = asks(&mut w, &errands, role_update(json!({ "role": careful, "at_once": 4 })));
    assert_eq!(ask.from_routine, None, "a person's ask");
    w.ok(w.member(), role_update(json!({ "role": careful, "reads_only": false })));
    let brief = brief_into(&mut w, &mine);
    on_the_briefs_turn(&mut w, &brief, &mine);
    let yes = w.ok(World::agent(&mine), say_yes(&ask));
    the_briefs_turn_ends(&mut w, &mine);
    lapses_for_the_run(&mut w, &yes, &errands, &brief, "a lapsed yes the assistant gave on a routine's turn");
}

// --------------------------------- 5. several answers, each its own run

#[test]
fn several_answers_in_one_step_never_share_a_runs_mark() {
    let (mut w, o) = world("many");
    let lab = w.project("Lab");
    // A routine's ask first, so it is answered first.
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let routines = asks(&mut w, &shared, gates(&o.ops));
    its_turn_ends(&mut w, &shared);
    let bench = w.thread(Some(&lab), "Bench");
    let persons = asks(&mut w, &bench, gates(&lab));
    assert_eq!((routines.from_routine.as_ref(), persons.from_routine.as_ref()), (Some(&poster), None));
    assert!(routines.id < persons.id, "the routine's is answered first");

    let both = AskAnswerMany {
        retention_sources: Default::default(),
        answers: [&routines, &persons].iter().map(|ask| OneAnswer { ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, note: String::new(), expect_rev: None, note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new() }).collect(),
        through: "the app".into(),
        kept_files: Vec::new(),
    };
    let yes = w.ok(w.member(), Command::AskAnswerMany(both));
    let about = |project: &ProjectId| RowRef::new(RowKind::Project, project.as_str());
    let line = |thread: &ThreadId| -> Said {
        let found: Vec<&Event> = yes.events.iter().filter(|e| e.kind == EventKind::SettingChanged && e.row == RowRef::new(RowKind::Thread, thread.as_str())).collect();
        assert_eq!(found.len(), 1, "one setting.changed of {thread}: {:?}", yes.events);
        said(found[0])
    };
    let run = [one_about(&yes, EventKind::ProjectGatesSet, &about(&o.ops)), line(&shared)];
    let person = [one_about(&yes, EventKind::ProjectGatesSet, &about(&lab)), line(&bench)];
    the_runs(&mut w, &run, &poster, "the routine's ask, answered first");
    a_persons(&mut w, &person, "the person's ask, answered after it in the same step");
}

// --------------------- 6. a setting the hub finishes, on the member's yes

/// What the hub's finish of a setting wrote: its own events (each about
/// the node) and the `setting.changed` line of its use.
fn hub_finished(sent: &Applied, used: &Applied, node: &NodeId) -> Vec<Said> {
    let row = RowRef::new(RowKind::Node, node.as_str());
    vec![one_about(sent, EventKind::NodeRenamed, &row), one(used, EventKind::SettingChanged), one(used, EventKind::AnswerUsed)]
}

#[test]
fn a_setting_the_hub_finishes_stays_the_runs_on_the_members_later_yes() {
    let (mut w, o) = world("finished-member-yes");
    let node = a_node(&mut w, "Studio", 1);
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let ask = asks(&mut w, &shared, rename(&node, "The studio"));
    assert_eq!(ask.from_routine.as_ref(), Some(&poster), "the ask keeps the routine");
    its_turn_ends(&mut w, &shared);

    w.ok(w.member(), say_yes(&ask));
    let kept = kept_setting(&w, &ask.id);
    let sent = hub_sends_again(&mut w, &ask, kept);
    let used = hub_uses(&mut w, &ask);
    let marks = hub_finished(&sent, &used, &node);
    the_runs(&mut w, &marks, &poster, "a setting the hub finished on the member's yes");
}

// ----------- 7. ... on the assistant's yes, finished once its turn ended

#[test]
fn a_setting_the_hub_finishes_on_the_assistants_yes_on_a_routines_turn_is_that_runs() {
    let (mut w, o) = world("finished-assistant-yes");
    let node = a_node(&mut w, "Studio", 1);
    let mine = his_assistant(&mut w);
    let errands = a_persons_thread(&mut w, &o.ops, "Errands");
    let ask = asks(&mut w, &errands, rename(&node, "The studio"));
    assert_eq!(ask.from_routine, None, "a person's ask");

    let brief = brief_into(&mut w, &mine);
    on_the_briefs_turn(&mut w, &brief, &mine);
    w.ok(World::agent(&mine), say_yes(&ask));
    the_briefs_turn_ends(&mut w, &mine);

    let kept = kept_setting(&w, &ask.id);
    let sent = hub_sends_again(&mut w, &ask, kept);
    let used = hub_uses(&mut w, &ask);
    let marks = hub_finished(&sent, &used, &node);
    the_runs(&mut w, &marks, &brief, "a setting the hub finished on the assistant's yes on a routine's turn");
}

// ------------------------------------- 8. what only the hub fills in

#[test]
fn a_setting_sent_again_with_what_the_hub_fills_in_is_the_runs_and_nothing_else_is() {
    let (mut w, o) = world("hub-filled");
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let mismatched = asks(&mut w, &shared, join_token(false, String::new()));
    let filled = asks(&mut w, &shared, join_token(false, String::new()));
    assert_eq!(filled.from_routine.as_ref(), Some(&poster), "the ask keeps the routine");
    its_turn_ends(&mut w, &shared);
    w.ok(w.member(), say_yes(&mismatched));
    w.ok(w.member(), say_yes(&filled));

    // The kept token, its digest filled in by the hub: the run's.
    let kept = kept_setting(&w, &filled.id);
    assert_eq!(kept, join_token(false, String::new()), "kept without its digest");
    let sent = hub_sends_again(&mut w, &filled, join_token(false, digest(7)));
    assert!(matches!(sent.output, Output::Enrollment { .. }), "{:?}", sent.output);
    assert!(!sent.events.is_empty(), "a token made");
    let marks: Vec<Said> = sent.events.iter().map(said).collect();
    the_runs(&mut w, &marks, &poster, "a token the hub made on the member's yes");

    // Another token, differing in more than what the hub fills in, sent
    // under another ask's yes: not that ask's, so no run's.
    let sent = hub_sends_again(&mut w, &mismatched, join_token(true, digest(8)));
    assert!(!sent.events.is_empty(), "a token made");
    for event in &sent.events {
        assert_eq!(said(event).2, None, "a token the ask never asked for takes no routine from it: {event:?}");
    }
}

// ----------------------- 8b. a custom sandbox provider the hub describes

fn custom_provider(plugin: &str) -> SandboxProviderAdd {
    SandboxProviderAdd { kind: SandboxKind::Custom, plugin: plugin.into(), name: None, credential: None, fields: None, capabilities: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: false }
}

/// What the hub fills in of a custom provider from its plugin's own
/// description (`places::before`): its fields, capabilities, setup page,
/// tier, and its name when none was given.
fn as_the_hub_describes(mut add: SandboxProviderAdd, name: &str) -> Command {
    add.fields = Some(SandboxFields { active_count: true, ..Default::default() });
    add.capabilities = Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() });
    add.setup_url = Some("https://lab.example/keys".into());
    add.tier = Some(PluginTier::unknown("Lab", &[]));
    add.name = Some(name.into());
    Command::SandboxProviderAdd(add)
}

#[test]
fn a_custom_sandbox_provider_the_hub_describes_is_the_runs_and_nothing_else_is() {
    let (mut w, o) = world("custom-provider");
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let mismatched = asks(&mut w, &shared, Command::SandboxProviderAdd(custom_provider("/opt/pill-sandbox-lab")));
    let described = asks(&mut w, &shared, Command::SandboxProviderAdd(custom_provider("/opt/pill-sandbox-lab")));
    assert_eq!(described.from_routine.as_ref(), Some(&poster), "the ask keeps the routine");
    its_turn_ends(&mut w, &shared);
    w.ok(w.member(), say_yes(&mismatched));
    w.ok(w.member(), say_yes(&described));

    // The kept provider, as the hub describes it: the run's.
    let sent = hub_sends_again(&mut w, &described, as_the_hub_describes(custom_provider("/opt/pill-sandbox-lab"), "Lab Docker"));
    let used = hub_uses(&mut w, &described);
    let marks = [one(&sent, EventKind::SandboxProviderAdded), one(&used, EventKind::SettingChanged), one(&used, EventKind::AnswerUsed)];
    the_runs(&mut w, &marks, &poster, "a custom provider the hub described on the member's yes");

    // Another plugin, sent under the other ask's yes: not that ask's.
    let sent = hub_sends_again(&mut w, &mismatched, as_the_hub_describes(custom_provider("/opt/pill-sandbox-other"), "Other Docker"));
    assert!(!sent.events.is_empty(), "a provider added");
    for event in &sent.events {
        assert_eq!(said(event).2, None, "a provider the ask never asked for takes no routine from it: {event:?}");
    }
}

// ----------------------- 8c. a yes the hub used without doing it

#[test]
fn a_setting_the_hub_could_not_do_tells_the_asker_on_the_runs_behalf() {
    let (mut w, o) = world("unapplied");
    let node = a_node(&mut w, "Studio", 1);
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let ask = asks(&mut w, &shared, rename(&node, "The studio"));
    its_turn_ends(&mut w, &shared);
    w.ok(w.member(), say_yes(&ask));

    let used = w
        .hub(Command::HubAnswerUsed(AnswerUse { ask: ask.id.clone(), part: ask.parts[0].id.clone(), draft: None, spend: None, last_message: None, unapplied: Some("was refused after a restart: the machine is gone".into()) }))
        .unwrap();
    assert!(events_of(&used.events, EventKind::SettingChanged).is_empty(), "nothing changed: {:?}", used.events);
    let told = thread_row(&w, &shared);
    let message = told.queued.iter().find(|m| m.text.contains("was not made")).unwrap_or_else(|| panic!("told: {:?}", told.queued));
    assert_eq!(message.from_routine.as_ref(), Some(&poster), "what it is told is the run's");
    // Its `answer.used` and whatever telling the thread wrote.
    one(&used, EventKind::AnswerUsed);
    let marks: Vec<Said> = used.events.iter().map(said).collect();
    the_runs(&mut w, &marks, &poster, "a yes the hub used without doing it");
}

// ----------------------------------------- 9. an ask an older hub kept

#[test]
fn a_setting_asked_before_asks_kept_their_routine_is_read_from_its_history() {
    let (mut w, o) = world("legacy");
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let ask = asks(&mut w, &shared, gates(&o.ops));
    its_turn_ends(&mut w, &shared);
    as_an_older_hub_kept(&o, &ask.id);
    assert_eq!(w.ask(&ask.id).from_routine, None, "kept as an older hub kept it");

    let yes = w.ok(w.member(), say_yes(&ask));
    the_runs(&mut w, &gates_set(&yes), &poster, "a setting an older ask asked for");

    // A setting the hub finishes, asked in another discussion on another
    // routine's turn.
    let node = a_node(&mut w, "Studio", 1);
    let (shared, poster) = on_a_routines_turn(&mut w, &o.ops);
    let renamed = asks(&mut w, &shared, rename(&node, "The studio"));
    its_turn_ends(&mut w, &shared);
    as_an_older_hub_kept(&o, &renamed.id);
    w.ok(w.member(), say_yes(&renamed));
    let kept = kept_setting(&w, &renamed.id);
    let sent = hub_sends_again(&mut w, &renamed, kept);
    let used = hub_uses(&mut w, &renamed);
    let marks = hub_finished(&sent, &used, &node);
    the_runs(&mut w, &marks, &poster, "a setting the hub finished for an older ask");
}

// ------------------------------------------------- 10. a person's work

#[test]
fn a_persons_settings_still_set_routines_off() {
    let (mut w, o) = world("persons");
    let node = a_node(&mut w, "Studio", 1);
    let mine = his_assistant(&mut w);
    let errands = a_persons_thread(&mut w, &o.ops, "Errands");

    // The member's yes to a person's setting.
    let ask = asks(&mut w, &errands, gates(&o.ops));
    assert_eq!(ask.from_routine, None, "a person's ask");
    let yes = w.ok(w.member(), say_yes(&ask));
    a_persons(&mut w, &gates_set(&yes), "the member's yes to a person's setting");

    // The member's yes to a person's setting the hub finishes.
    let ask = asks(&mut w, &errands, rename(&node, "The studio"));
    w.ok(w.member(), say_yes(&ask));
    let kept = kept_setting(&w, &ask.id);
    let sent = hub_sends_again(&mut w, &ask, kept);
    let used = hub_uses(&mut w, &ask);
    let row = RowRef::new(RowKind::Node, node.as_str());
    assert_eq!(one_about(&sent, EventKind::NodeRenamed, &row).2, None, "the person's rename says no routine");
    a_persons(&mut w, &[one(&used, EventKind::SettingChanged)], "the member's yes to a person's setting the hub finished");

    // The assistant's yes on his own turn, finished by the hub once the
    // assistant is on a routine's turn.
    let ask = asks(&mut w, &errands, rename(&node, "The old studio"));
    he_writes(&mut w, "go ahead and rename it");
    assert!(takes_all(&mut w, &mine).turn_routine.is_none(), "his own turn");
    let yes = w.ok(World::agent(&mine), say_yes(&ask));
    assert!(yes.events.iter().all(|e| e.detail.get("routine").is_none()), "his turn's yes: {:?}", yes.events);
    ends(&mut w, &mine);
    let brief = brief_into(&mut w, &mine);
    on_the_briefs_turn(&mut w, &brief, &mine);
    let kept = kept_setting(&w, &ask.id);
    let sent = hub_sends_again(&mut w, &ask, kept);
    let used = hub_uses(&mut w, &ask);
    assert_eq!(one_about(&sent, EventKind::NodeRenamed, &row).2, None, "a rename his turn's yes asked for says no routine");
    a_persons(&mut w, &[one(&used, EventKind::SettingChanged)], "the assistant's yes on his own turn, finished on a routine's turn");

    // And a direct setting the assistant says yes to on his own turn.
    ends(&mut w, &mine);
    let ask = asks(&mut w, &errands, gates(&o.ops));
    he_writes(&mut w, "set the gates");
    assert!(takes_all(&mut w, &mine).turn_routine.is_none(), "his own turn");
    let yes = w.ok(World::agent(&mine), say_yes(&ask));
    ends(&mut w, &mine);
    a_persons(&mut w, &gates_set(&yes), "the assistant's yes to a person's setting on his own turn");
}
