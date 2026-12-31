//! Only a member or the hub chooses the id of a new row (#7197). A thread, a
//! routine's run or an outside caller that names one is refused before any
//! row is read (`setting::guard`, and `Ctx::new_id` behind it), in the same
//! words (`CHOSEN_ID_REFUSED`) whatever the id names: a sealed
//! compartment's row, an open one, a removed one's marker or nothing at
//! all. Nothing is written, nothing asked. A caller whose own row is gone is
//! still refused as that first. A member and the hub choose ids as before,
//! a taken one told `Exists`; the owner's assistant still changes a live
//! subscription by its id.
//!
//! `itm_01M9J10ZECDF405PE80VBWWKNY`.
//!
//! Run with `cargo test -p pill-record --test check_in_sight chosen_id_oracle::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, CHOSEN_ID_REFUSED};
use serde_json::{json, Value};

const SOMEDAY: Millis = 4_102_444_800_000;
const GONE_CALLER: &str = "thr_01JD0000000000000000000001";
const GONE_ROUTINE: &str = "rtn_01JD0000000000000000000001";
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn chosen() -> Rejected {
    Rejected::invalid(CHOSEN_ID_REFUSED)
}

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-chosen-id-oracle-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("record.db")
}

/// A row of `kind` marked removed, as `Ctx::remove` leaves it: its marker
/// still holds the id.
fn removed(path: &std::path::Path, kind: &str, id: &str) {
    let conn = rusqlite::Connection::open(path).unwrap();
    let changed = conn.execute(&format!("UPDATE r_{kind} SET gone = 1 WHERE id = ?1"), [id]).unwrap();
    assert_eq!(changed, 1, "the {kind} row {id} is there to mark");
}

fn scope(project: &ProjectId) -> Value {
    json!({ "kind": "project", "project": project })
}

/// A record with a sealed compartment (Client A) and an open project
/// (Spring launch), and rows of several kinds on each side of the wall,
/// and removed: what an id could name.
struct Fixture {
    w: World,
    path: std::path::PathBuf,
    open: ProjectId,
    /// The caller: a worker of the open project.
    worker: ThreadId,
    open_item: ItemId,
    /// For each id prefix the fixture holds rows of: a sealed row's id, an
    /// open row's, a removed row's, and one never used.
    ids: Vec<(&'static str, [String; 4])>,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let path = temp_db(name);
        let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
        let a: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "A", "sealed": true }))));
        let sealed = w.project("Client A");
        w.ok(w.member(), command("project.set_compartment", json!({ "project": sealed, "compartment": a })));
        let open = w.project("Spring launch");
        let worker = w.thread(Some(&open), "Print quotes");

        let sealed_thread = w.thread(Some(&sealed), "Client A plans");
        let open_thread = w.thread(Some(&open), "Order paper");
        let doomed = w.thread(Some(&open), "Soon removed");
        w.ok(w.member(), command("thread.remove", json!({ "thread": doomed })));

        let sealed_outcome = w.outcome(&sealed, "Client A's audit");
        let open_outcome = w.outcome(&open, "The launch");
        let old_outcome = w.outcome(&open, "An old one");
        let (sealed_item, _) = w.file(w.member(), item_under(&sealed_outcome, "Audit the books"));
        let (open_item, _) = w.file(w.member(), item_under(&open_outcome, "Print flyers"));
        let (old_item, _) = w.file(w.member(), item_under(&open_outcome, "Old flyers"));

        let wake = |w: &mut World, thread: &ThreadId| -> WakeId {
            made(&w.ok(
                w.member(),
                Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(SOMEDAY), event: None }),
            ))
        };
        let sealed_wake = wake(&mut w, &sealed_thread);
        let open_wake = wake(&mut w, &open_thread);
        let old_wake = wake(&mut w, &open_thread);
        let old_project = w.project("Last year");
        let page = |w: &mut World, project: &ProjectId, slug: &str, n: u64| -> SidebarPageId {
            let up = SidebarPageUpsert {
                project: Some(project.clone()),
                slug: Some(slug.into()),
                title: Some("Probe board".into()),
                bundle_sha256: format!("sha256:{n:064x}"),
                ..SidebarPageUpsert::default()
            };
            match w.ok(w.member(), Command::SidebarPageUpsert(up)).output {
                Output::SidebarPage { id, .. } => id,
                other => panic!("not a page: {other:?}"),
            }
        };
        let sealed_page = page(&mut w, &sealed, "client-board", 1);
        let open_page = page(&mut w, &open, "launch-board", 2);
        let old_page = page(&mut w, &open, "old-board", 3);

        removed(&path, "item", old_item.as_str());
        removed(&path, "outcome", old_outcome.as_str());
        removed(&path, "wake", old_wake.as_str());
        removed(&path, "project", old_project.as_str());
        removed(&path, "sidebar_page", old_page.as_str());

        let ids = vec![
            ("thr_", [sealed_thread.to_string(), open_thread.to_string(), doomed.to_string(), "thr_01JD0000000000000000000000".into()]),
            ("itm_", [sealed_item.to_string(), open_item.to_string(), old_item.to_string(), "itm_01JD0000000000000000000000".into()]),
            ("out_", [sealed_outcome.to_string(), open_outcome.to_string(), old_outcome.to_string(), "out_01JD0000000000000000000000".into()]),
            ("wak_", [sealed_wake.to_string(), open_wake.to_string(), old_wake.to_string(), "wak_01JD0000000000000000000000".into()]),
            ("prj_", [sealed.to_string(), open.to_string(), old_project.to_string(), "prj_01JD0000000000000000000000".into()]),
            ("spg_", [sealed_page.to_string(), open_page.to_string(), old_page.to_string(), "spg_01JD0000000000000000000000".into()]),
            ("cmp_", [a.to_string(), "cmp_01JD0000000000000000000001".into(), "cmp_01JD0000000000000000000002".into(), "cmp_01JD0000000000000000000000".into()]),
        ];
        Fixture { w, path, open, worker, open_item, ids }
    }

    /// The four ids of a prefix: real rows where the fixture holds them,
    /// else four never used.
    fn four(&self, prefix: &str) -> Vec<String> {
        match self.ids.iter().find(|(p, _)| *p == prefix) {
            Some((_, ids)) => ids.to_vec(),
            None => (0..4).map(|n| format!("{prefix}01JD000000000000000000000{n}")).collect(),
        }
    }
}

/// Every command a thread could name a new row's id with, by its name and
/// the prefix of the id: made with that id.
fn naming(f: &Fixture, name: &str, id: &str) -> Command {
    let open = &f.open;
    let worker = &f.worker;
    match name {
        "project.create" => command(name, json!({ "id": id, "name": "Probe" })),
        "outcome.create" => command(name, json!({ "id": id, "project": open, "title": "Probe" })),
        "outcome.propose" => command(name, json!({ "id": id, "project": open, "title": "Probe" })),
        "item.file" => command(name, json!({ "id": id, "title": "Probe" })),
        "playbook.create" => command(name, json!({ "id": id, "scope": scope(open), "name": "Probe", "steps": [] })),
        "playbook.copy" => command(name, json!({ "id": id, "playbook": "pbk_01JD0000000000000000000009", "to_project": open })),
        "hold.set" => command(name, json!({ "id": id, "reason": "Probe", "releases": { "kind": "go" }, "items": [f.open_item] })),
        "thing.upsert" => command(name, json!({ "id": id, "key": "probe" })),
        "ask.raise" => command(name, json!({ "id": id, "title": "Probe", "parts": [] })),
        "notice.post" => command(name, json!({ "id": id, "text": "Probe" })),
        "rule.add" => command(name, json!({ "id": id, "scope": scope(open), "text": "Probe" })),
        "role.create" => command(name, json!({ "id": id, "scope": scope(open), "name": "Probe" })),
        "thread.create" => command(name, json!({ "id": id, "project": open, "title": "Probe" })),
        "wake.set" => command(name, json!({ "id": id, "target": { "kind": "thread", "thread": worker }, "due_at": SOMEDAY })),
        "routine.propose" | "routine.create" => command(
            name,
            json!({ "id": id, "scope": scope(open), "name": "Probe", "when": { "kind": "manual" }, "does": { "kind": "check", "name": "ci" } }),
        ),
        "connection.make" => command(
            name,
            json!({ "id": id, "name": "Probe", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "probe" } }),
        ),
        "git_account.add" => command(
            name,
            json!({ "id": id, "forge": "github", "login": "probe", "sign_in": { "kind": "app", "secret_ref": "git:probe", "how": "token" } }),
        ),
        "pr.link" => command(name, json!({ "id": id, "repo": "example/probe", "number": 1 })),
        "resource.add" => command(name, json!({ "id": id, "name": "Probe", "at_once": 1 })),
        "place.add" => Command::PlaceAdd(PlaceAdd {
            region: None,
            reach: None,
            kind: PlaceKind::Node,
            id: Some(id.parse().unwrap()),
            keeps_idle: None,
            updates: None,
            provider: String::new(),
            name: "Probe".into(),
            location: Where::Here,
            at_once: 1,
            when_full: WhenFull::Queue,
        }),
        "job.start" => Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: Some(id.parse().unwrap()), thread: worker.clone(), command: "cargo test".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false }),
        "job.start (sandbox)" => Command::JobStart(JobStart {
            secret_ask: None,
            id: Some(id.parse().unwrap()),
            thread: worker.clone(),
            command: "cargo test".into(),
            place: None,
            sandbox: Some(JobSandbox { keep: false, ..JobSandbox::default() }),
            secrets: Default::default(),
            notify_on_end: None,
            node: None,
            folder: None,
            if_allowed: false,
        }),
        "page.create" => command(name, json!({ "id": id, "project": open, "title": "probe.md", "content": "x" })),
        "note.add" => command(name, json!({ "id": id, "page": "pag_01JD0000000000000000000009", "kind": "text" })),
        "board.create_channel" => command(name, json!({ "id": id, "project": open, "path": "dev/probe" })),
        "board.post" | "board.reply" => command(name, json!({ "id": id, "project": open, "channel": "dev/hub", "body": "Probe" })),
        "board.post_many" => command(
            name,
            json!({ "project": open, "posts": [{ "channel": "dev/hub", "body": "One" }, { "id": id, "channel": "dev/hub", "body": "Two" }] }),
        ),
        "board.task_create" => command(name, json!({ "id": id, "project": open, "channel": "dev/hub", "text": "Probe" })),
        "board.schedule" => command(name, json!({ "id": id, "project": open, "body": "Probe" })),
        "board.watch" => command(name, json!({ "id": id, "project": open })),
        "contact.add" => command(name, json!({ "id": id, "name": "Probe" })),
        "compartment.create" => command(name, json!({ "id": id, "name": "Probe" })),
        "device.pair" | "node.pair" => command(name, json!({ "id": id, "name": "Probe", "public_key": "k" })),
        "assistant.contact.preapprove" => command(name, json!({ "id": id, "line": "imessage", "access": { "tier": "trusted" } })),
        "assistant.a2a.send" => command(name, json!({ "id": id, "text": "Probe" })),
        "sidebar_page.upsert" => command(
            name,
            json!({ "id": id, "project": open, "slug": "probe-board", "title": "Probe board", "bundle_sha256": format!("sha256:{:064x}", 9) }),
        ),
        other => panic!("{other}: give it arguments here"),
    }
}

/// Each command, by its name, and the prefix of its new row's id.
const NAMED: &[(&str, &str)] = &[
    ("thread.create", "thr_"),
    ("wake.set", "wak_"),
    ("item.file", "itm_"),
    ("ask.raise", "ask_"),
    ("outcome.propose", "ask_"),
    ("outcome.create", "out_"),
    ("project.create", "prj_"),
    ("job.start", "job_"),
    ("job.start (sandbox)", "job_"),
    ("connection.make", "con_"),
    ("git_account.add", "gac_"),
    ("board.create_channel", "bch_"),
    ("board.post", "bpo_"),
    ("board.reply", "bpo_"),
    ("board.post_many", "bpo_"),
    ("board.task_create", "bpo_"),
    ("board.schedule", "bsc_"),
    ("board.watch", "bwt_"),
    ("page.create", "pag_"),
    ("note.add", "not_"),
    ("thing.upsert", "thg_"),
    ("hold.set", "hld_"),
    ("notice.post", "ntc_"),
    ("rule.add", "rul_"),
    ("role.create", "rol_"),
    ("playbook.create", "pbk_"),
    ("playbook.copy", "pbk_"),
    ("routine.propose", "rtn_"),
    ("routine.create", "rtn_"),
    ("pr.link", "prl_"),
    ("resource.add", "res_"),
    ("place.add", "plc_"),
    ("contact.add", "ctc_"),
    ("compartment.create", "cmp_"),
    ("device.pair", "dev_"),
    ("node.pair", "nod_"),
    ("assistant.contact.preapprove", "apv_"),
    ("assistant.a2a.send", "aam_"),
    ("sidebar_page.upsert", "spg_"),
];

/// What `by` is told for each of `ids` named by `name`: one refusal, the
/// same for all, and nothing written for any.
fn refused_alike(f: &mut Fixture, by: &Actor, name: &str, ids: &[String]) -> Rejected {
    let mut told: Vec<Rejected> = Vec::new();
    for id in ids {
        let sent = naming(f, name, id);
        let before = f.w.store.revision();
        let refused = f.w.refused(by.clone(), sent);
        assert_eq!(f.w.store.revision(), before, "{by:?}, {name} naming {id}: something was written");
        told.push(refused);
    }
    for (refused, id) in told.iter().zip(ids).skip(1) {
        assert_eq!(refused, &told[0], "{by:?}, {name}: {id} is told apart from {}", ids[0]);
        assert_eq!(format!("{refused}"), format!("{}", told[0]), "{by:?}, {name}: the words differ for {id}");
    }
    told.remove(0)
}

/// A thread naming a new row's id is refused alike for a sealed row's id,
/// an open row's, a removed row's and one never used, before anything is
/// read or written: for every command that makes a row under one. A
/// member's command a thread may never send is refused as the member's
/// alone first, alike for every id too.
#[test]
fn a_thread_names_no_new_rows_id_and_is_told_alike_whatever_it_names() {
    let mut f = Fixture::new("thread");
    let by = World::agent(&f.worker);
    let asks = f.w.store.all::<Ask>().unwrap().len();
    for (name, prefix) in NAMED {
        let ids = f.four(prefix);
        let refused = refused_alike(&mut f, &by, name, &ids);
        let base = name.split(' ').next().unwrap();
        let member_only = naming(&f, name, &ids[0]).caller() == Caller::Member;
        if member_only && !pill_proto::thread_may_send(base) {
            assert!(matches!(refused, Rejected::MembersOnly { .. }), "{name}: {refused:?}");
        } else {
            assert_eq!(refused, chosen(), "{name}");
        }
    }
    assert_eq!(f.w.store.all::<Ask>().unwrap().len(), asks, "something was asked of the member");
    let _ = std::fs::remove_dir_all(f.path.parent().unwrap());
}

/// `job.start` naming an id, from a thread whose turn is the member's own,
/// is refused the same as from any other thread: the guard comes first.
/// Left out, on his direct word, it starts at once as him under an id the
/// record mints (`left_out`, direct-instruction authority).
#[test]
fn a_thread_on_the_members_turn_names_no_jobs_id_either() {
    let mut f = Fixture::new("members-turn");
    let home = f.w.thread(None, "Setting up");
    f.w.ok(f.w.member(), Command::ThreadSend(ThreadText { thread: home.clone(), text: "run the tests".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    f.w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: home.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let on_his_turn = f.w.store.find::<Thread>(home.as_str()).unwrap().unwrap();
    assert!(matches!(on_his_turn.turn_by, Some(Actor::Member { .. })), "{:?}", on_his_turn.turn_by);
    // Left out, the record takes it as ever: asked of the member under an
    // id it mints, or started.
    let left_out = f.w.ok(World::agent(&home), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: home.clone(), command: "cargo build".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false }));
    assert!(matches!(left_out.output, Output::Created { .. }), "{:?}", left_out.output);
    let jobs = f.w.store.all::<Job>().unwrap().len();
    let asks = f.w.store.all::<Ask>().unwrap().len();
    let by = World::agent(&home);
    let ids = f.four("job_");
    for id in &ids {
        let job = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: Some(id.parse().unwrap()), thread: home.clone(), command: "cargo test".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false });
        let before = f.w.store.revision();
        assert_eq!(f.w.refused(by.clone(), job), chosen(), "{id}");
        assert_eq!(f.w.store.revision(), before);
    }
    assert_eq!(f.w.store.all::<Job>().unwrap().len(), jobs);
    assert_eq!(f.w.store.all::<Ask>().unwrap().len(), asks);
    let _ = std::fs::remove_dir_all(f.path.parent().unwrap());
}

/// A thread of the open project, on a turn the member's message started:
/// `by_thread` applies what is in its scope directly, as him (`asked_by`).
/// Naming no id, its `routine.create` is made at once, never asked, and
/// the setting line names the member. Naming one, it is refused before
/// that swap, word for word the same for a sealed project's routine, an
/// open one's, a removed one's and an id never used: nothing written,
/// nothing asked.
#[test]
fn a_thread_on_the_members_turn_names_no_routines_id_and_makes_one_unnamed() {
    let mut f = Fixture::new("members-turn-routine");
    let open = f.open.clone();
    let sealed: ProjectId = f.four("prj_")[0].parse().unwrap();
    let talk = f.w.thread(Some(&open), "Plan the week");
    f.w.ok(f.w.member(), Command::ThreadSend(ThreadText { thread: talk.clone(), text: "add a nightly CI check".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    f.w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: talk.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let on_his_turn = f.w.store.find::<Thread>(talk.as_str()).unwrap().unwrap();
    assert_eq!(on_his_turn.state, ThreadState::Running, "the turn runs");
    assert!(on_his_turn.turn.is_some(), "a turn goes");
    assert!(matches!(on_his_turn.turn_by, Some(Actor::Member { .. })), "{:?}", on_his_turn.turn_by);
    let member = f.w.member().member().cloned().unwrap();

    let create = |id: Option<&str>, project: &ProjectId, name: &str| {
        let mut args = json!({ "scope": scope(project), "name": name, "when": { "kind": "manual" }, "does": { "kind": "check", "name": "ci" } });
        if let Some(id) = id {
            args["id"] = json!(id);
        }
        command("routine.create", args)
    };
    let by = World::agent(&talk);

    // Left out: applied directly, as the member, and no ask raised.
    let asks = f.w.store.all::<Ask>().unwrap().len();
    let unnamed = f.w.ok(by.clone(), create(None, &open, "Nightly CI"));
    assert!(matches!(unnamed.output, Output::Created { .. }), "applied directly, not asked: {:?}", unnamed.output);
    let lines = events_of(&unnamed.events, EventKind::SettingChanged);
    assert_eq!(lines.len(), 1, "{:?}", unnamed.events);
    assert_eq!(lines[0].detail["asked_by"], member.to_string());
    assert_eq!(lines[0].detail["command"], "routine.create");
    assert_eq!(f.w.store.all::<Ask>().unwrap().len(), asks, "something was asked of the member");

    // Named: a sealed project's routine, an open one's, a removed one's,
    // and an id never used.
    let theirs: RoutineId = made(&f.w.ok(f.w.member(), create(None, &sealed, "Client A nightly")));
    let ours: RoutineId = made(&f.w.ok(f.w.member(), create(None, &open, "Launch nightly")));
    let old: RoutineId = made(&f.w.ok(f.w.member(), create(None, &open, "Old nightly")));
    removed(&f.path, "routine", old.as_str());
    let ids = [theirs.to_string(), ours.to_string(), old.to_string(), "rtn_01JD0000000000000000000000".to_string()];
    let routines = f.w.store.all::<Routine>().unwrap().len();
    let asks = f.w.store.all::<Ask>().unwrap().len();
    let mut told: Vec<Rejected> = Vec::new();
    for id in &ids {
        let before = f.w.store.revision();
        let refused = f.w.refused(by.clone(), create(Some(id), &open, "Probe"));
        assert_eq!(f.w.store.revision(), before, "{id}: something was written");
        told.push(refused);
    }
    for (refused, id) in told.iter().zip(&ids) {
        assert_eq!(refused, &chosen(), "{id}");
        assert_eq!(format!("{refused} | {refused:?}"), format!("{} | {:?}", told[0], told[0]), "{id} is told apart from {}", ids[0]);
    }
    assert_eq!(f.w.store.all::<Routine>().unwrap().len(), routines, "a routine was made");
    assert_eq!(f.w.store.all::<Ask>().unwrap().len(), asks, "something was asked of the member");
    let _ = std::fs::remove_dir_all(f.path.parent().unwrap());
}

/// A routine that runs now, of `scope`.
fn running_routine(w: &mut World, scope: Value, name: &str, test: bool) -> RoutineId {
    let create = json!({ "scope": scope, "name": name, "when": { "kind": "manual" }, "does": { "kind": "check", "name": "ci" } });
    let routine: RoutineId = made(&w.ok(w.member(), command("routine.create", create)));
    if test {
        w.ok(w.member(), Command::RoutineTest(OnRoutine { routine: routine.clone() }));
    }
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    routine
}

/// A routine's run, in earnest or in test, names no new row's id: refused
/// alike for a sealed row's id and one never used, before what its run may
/// send is checked. An outside caller is refused the same. A caller whose
/// own row is gone is refused as that, whatever it names.
#[test]
fn a_routine_or_an_outside_caller_names_no_new_rows_id_and_a_gone_caller_is_gone_first() {
    let mut f = Fixture::new("routine");
    let open = f.open.clone();
    let earnest = running_routine(&mut f.w, scope(&open), "Nightly", false);
    let trial = running_routine(&mut f.w, scope(&open), "Trial", true);
    let callers = [
        Actor::Routine { routine: earnest },
        Actor::Routine { routine: trial },
        Actor::Outside { name: "Zapier".into() },
    ];
    for by in &callers {
        for name in ["item.file", "thread.create", "wake.set"] {
            let prefix = NAMED.iter().find(|(n, _)| *n == name).unwrap().1;
            let ids = f.four(prefix);
            assert_eq!(refused_alike(&mut f, by, name, &ids), chosen(), "{by:?}, {name}");
        }
    }
    let gone_thread = World::agent(&GONE_CALLER.parse().unwrap());
    let gone_routine = Actor::Routine { routine: GONE_ROUTINE.parse().unwrap() };
    for name in ["item.file", "thread.create", "wake.set"] {
        let prefix = NAMED.iter().find(|(n, _)| *n == name).unwrap().1;
        let ids = f.four(prefix);
        let refused = refused_alike(&mut f, &gone_thread, name, &ids);
        assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Thread, GONE_CALLER) }, "gone thread, {name}");
        let refused = refused_alike(&mut f, &gone_routine, name, &ids);
        assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Routine, GONE_ROUTINE) }, "gone routine, {name}");
    }
    let _ = std::fs::remove_dir_all(f.path.parent().unwrap());
}

/// A member and the hub still choose a new row's id: a free one is the
/// row's, a taken one (open, sealed or removed) is told `Exists`.
#[test]
fn a_member_and_the_hub_still_choose_ids() {
    let mut f = Fixture::new("member");
    let member = f.w.member();
    let free: ThreadId = "thr_01JD0000000000000000000007".parse().unwrap();
    let made_thread = f.w.ok(member.clone(), naming(&f, "thread.create", free.as_str()));
    assert_eq!(made::<ThreadId>(&made_thread), free);
    for taken in f.four("thr_").into_iter().take(3).chain([free.to_string()]) {
        let refused = f.w.refused(member.clone(), naming(&f, "thread.create", &taken));
        assert_eq!(refused, Rejected::Exists { row: RowRef::new(RowKind::Thread, taken.clone()) }, "{taken}");
    }

    // The hub: a workspace role under the id it gives, once.
    let role: RoleId = "rol_01JD0000000000000000000007".parse().unwrap();
    let create = |id: &RoleId| -> Command {
        command("role.create", json!({ "id": id, "scope": { "kind": "workspace" }, "name": format!("Probe {}", &id.as_str()[4..8]) }))
    };
    let made_role = f.w.hub(create(&role)).unwrap();
    assert_eq!(made::<RoleId>(&made_role), role);
    let again = f.w.hub(create(&role)).unwrap_err();
    assert_eq!(again, Rejected::Exists { row: RowRef::new(RowKind::Role, role.as_str()) });
    let _ = std::fs::remove_dir_all(f.path.parent().unwrap());
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("no ask was raised: {other:?}"),
    }
}

/// A thread's `job.start` asked of the member still gets the id the record
/// mints, kept in the ask; the member's yes, sent again by the hub as him,
/// starts the job under it.
#[test]
fn a_job_asked_of_the_member_still_starts_under_the_minted_id() {
    let mut w = World::new();
    let build = w.thread(None, "Build");
    let asked = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: build.clone(), command: "cargo test --locked".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false });
    let ask = raised(&w.ok(World::agent(&build), asked));
    let kept = match &ask.parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::JobStart(job) => job.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let id = kept.id.clone().expect("the record minted the job's id");
    w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }));
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), w.member(), Command::JobStart(kept));
    let started = w.store.apply(&envelope, w.now).unwrap();
    assert!(matches!(&started.output, Output::Created { row } if row.id == id.as_str()), "{:?}", started.output);
}

/// The owner's assistant and a subscriber's ids: a live subscription is
/// changed by its id; a removed one's id and one never used are a new
/// row's, refused alike (`Ctx::new_id`); any other thread is refused as
/// not allowed before any subscription is read.
#[test]
fn the_owners_assistant_changes_a_live_subscription_by_its_id_and_chooses_no_new_one() {
    let mut w = World::new();
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into(), "group_id".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let owner = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(owner.clone()), ..ChannelAdd::default() }),
    );
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", owner, "hi", 1)));
    let mine = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap();
    let project = w.project("Ops");
    let worker = w.thread(Some(&project), "deploy");
    let upsert = |id: Option<&str>, target: SubTarget| {
        Command::AssistantSubscriptionUpsert(SubscriptionUpsert { id: id.map(|id| id.parse().unwrap()), target, note: "tell me".into(), on: true })
    };

    let live: SubscriptionId = made(&w.ok(World::agent(&mine), upsert(None, SubTarget::NeedsYou)));
    let gone: SubscriptionId = made(&w.ok(World::agent(&mine), upsert(None, SubTarget::Thread { thread: worker.clone() })));
    w.ok(World::agent(&mine), Command::AssistantSubscriptionRemove(OnSubscription { subscription: gone.clone() }));

    let changed = w.ok(World::agent(&mine), upsert(Some(live.as_str()), SubTarget::NeedsYou));
    assert!(matches!(changed.output, Output::Done), "{:?}", changed.output);
    let free = "asb_01JD0000000000000000000000";
    let before = w.store.revision();
    let removed_told = w.refused(World::agent(&mine), upsert(Some(gone.as_str()), SubTarget::Thread { thread: worker.clone() }));
    let free_told = w.refused(World::agent(&mine), upsert(Some(free), SubTarget::Thread { thread: worker.clone() }));
    assert_eq!(removed_told, chosen());
    assert_eq!(free_told, removed_told, "a removed subscription is told apart from none");
    assert_eq!(w.store.revision(), before);

    for id in [live.as_str(), gone.as_str(), free] {
        let refused = w.refused(World::agent(&worker), upsert(Some(id), SubTarget::NeedsYou));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{id}: {refused:?}");
    }
    assert_eq!(w.store.all::<Subscription>().unwrap().len(), 1);
}
