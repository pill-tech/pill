//! Sealed work never names open work: strict two-way isolation across a
//! sealed wall (`sees_thread`, both ways), as every other boundary already
//! has it (`sight_from`, `Viewer::sees_project`, `kept_from_sender`,
//! `discussion_create`). A thread wholly inside a sealed compartment (its
//! Hive, a worker, a helper outside projects under a sealed root) naming
//! an open project, a row of one, an open project's or Home's ask, an open
//! notice, or an open or Home thread to post a notice to, is answered word
//! for word as for a ghost id, and nothing is made or changed. Before, the
//! one-way checks (`!work.sealed() || ...`) let `notice.post` write into an
//! open project (setting off its routines) and told an open project apart
//! from a missing one (`NotAllowed`/`Invalid` instead of `NotFound`).
//!
//! What stays: open work naming open work, sealed work naming its own
//! project and its compartment's other projects, the member naming
//! anything, and a straddler's notice to itself.
//!
//! `itm_01M9JTAMVTMGESYW7CDBD6MRFY` (`#7457` Lead 3 / `#7504` m4).
//!
//! Run with `cargo test -p pill-record --test sealed_commands sealed_to_open_project_guard::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::StoreError;
use serde_json::{json, Value};

const GHOST: &str = "01JD0000000000000000000000";
/// A page's content, kept by the hub: the record holds its hash.
const BLOB: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn ghost<T: std::str::FromStr>(prefix: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("{prefix}_{GHOST}").parse().expect("a well-formed id")
}

fn scope(project: &ProjectId) -> Value {
    json!({ "kind": "project", "project": project })
}

fn one_step() -> Value {
    json!([{ "title": "Look", "closes_on": { "kind": "manual" } }])
}

/// A refusal of a row kept from the caller and one of a row that is not
/// there read the same, word for word, once each names the id it was
/// given, and both are about no row of `kind` at all.
fn read_alike(kind: RowKind, kept: &Rejected, kept_id: &str, missing: &Rejected, missing_id: &str, what: &str) {
    for (refused, id) in [(kept, kept_id), (missing, missing_id)] {
        match refused {
            Rejected::NotFound { row } => {
                assert_eq!(row.kind, kind, "{what}: {refused:?}");
                assert_eq!(row.id, id, "{what}: the refusal names another row than the one given");
            }
            other => panic!("{what}: refused as {other:?}, not as nothing"),
        }
    }
    assert_eq!(
        format!("{kept} | {kept:?}").replace(kept_id, "<id>"),
        format!("{missing} | {missing:?}").replace(missing_id, "<id>"),
        "{what}: an open row and a missing one read apart"
    );
}

/// Whatever the command answers, it is not that the project is not there.
fn not_hidden(result: Result<Applied, Rejected>, project: &ProjectId, what: &str) {
    if let Err(Rejected::NotFound { row }) = &result {
        assert!(!(row.kind == RowKind::Project && row.id == project.as_str()), "{what}: a project the caller may see was refused as nothing: {row:?}");
    }
}

fn seal(w: &mut World, projects: &[&ProjectId], name: &str) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    for project in projects {
        w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: (*project).clone(), compartment: Some(vault.clone()) }));
    }
}

/// A helper of `root`, started by the member, in `project` or outside any.
fn helper_of(w: &mut World, root: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

struct Walls {
    client_a: ProjectId,
    client_b: ProjectId,
    launch: ProjectId,
    office: ProjectId,
}

/// Client A and Client B share one sealed compartment; Spring launch and
/// The office move are open. Each open project has its Hive first, so no
/// thread made later is taken for it.
fn walls(w: &mut World) -> Walls {
    let client_a = w.project("Client A");
    let client_b = w.project("Client B");
    seal(w, &[&client_a, &client_b], "Clients");
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    w.hive(&launch);
    w.hive(&office);
    Walls { client_a, client_b, launch, office }
}

/// The three kinds of thread wholly inside the sealed compartment: its
/// Hive, a worker, and a helper outside projects under a sealed root.
fn sealed_callers(w: &mut World, client_a: &ProjectId) -> Vec<(&'static str, ThreadId)> {
    let hive = w.hive(client_a);
    let worker = w.thread(Some(client_a), "Clause review");
    let helper = helper_of(w, &worker, None, "Looks a clause up");
    vec![("sealed Hive", hive), ("sealed worker", worker), ("projectless helper under a sealed root", helper)]
}

type Make = Box<dyn Fn(&ProjectId) -> Command>;

/// Each command a thread may send naming one project, as `setting::guard`
/// (and `run::create_thread` behind it) reads it.
fn sweep() -> Vec<(&'static str, Make)> {
    vec![
        ("board.post", Box::new(|p: &ProjectId| command("board.post", json!({ "project": p, "channel": "dev/hub", "body": "Status: green." })))),
        ("board.create_channel", Box::new(|p: &ProjectId| command("board.create_channel", json!({ "project": p, "path": "dev/notes", "topic": "Notes." })))),
        ("page.create", Box::new(|p: &ProjectId| command("page.create", json!({ "project": p, "title": "plan.md", "kind": "markdown", "blob": BLOB })))),
        ("rule.add", Box::new(|p: &ProjectId| command("rule.add", json!({ "scope": scope(p), "text": "Keep the desk tidy" })))),
        ("role.create", Box::new(|p: &ProjectId| command("role.create", json!({ "scope": scope(p), "name": "Proofreader", "text": "Reads proofs." })))),
        ("outcome.create", Box::new(|p: &ProjectId| command("outcome.create", json!({ "project": p, "title": "Ship it" })))),
        (
            "routine.propose",
            Box::new(|p: &ProjectId| {
                command(
                    "routine.propose",
                    json!({
                        "scope": scope(p),
                        "name": "Nightly check",
                        "when": { "kind": "every", "interval": 900_000 },
                        "does": { "kind": "check", "name": "nightly" },
                    }),
                )
            }),
        ),
        ("notice.post", Box::new(|p: &ProjectId| command("notice.post", json!({ "project": p, "text": "The print run is booked." })))),
        ("notice.post, empty text", Box::new(|p: &ProjectId| command("notice.post", json!({ "project": p, "text": "" })))),
        ("playbook.create", Box::new(|p: &ProjectId| command("playbook.create", json!({ "scope": scope(p), "name": "Steps", "steps": one_step() })))),
        ("project.rename", Box::new(|p: &ProjectId| command("project.rename", json!({ "project": p, "name": "Renamed" })))),
        ("project.set_stuck_if_silent", Box::new(|p: &ProjectId| command("project.set_stuck_if_silent", json!({ "project": p, "minutes": 30 })))),
        ("contact.add, tied to it", Box::new(|p: &ProjectId| command("contact.add", json!({ "name": "Ana", "projects": [p] })))),
        ("thread.create", Box::new(|p: &ProjectId| Command::ThreadCreate(new_thread(Some(p), "A helper")))),
    ]
}

/// How many rows each command of the sweep would make, and every run.
fn rows(w: &World) -> [usize; 10] {
    [
        w.store.all::<Page>().unwrap().len(),
        w.store.all::<Rule>().unwrap().len(),
        w.store.all::<Role>().unwrap().len(),
        w.store.all::<Outcome>().unwrap().len(),
        w.store.all::<Notice>().unwrap().len(),
        w.store.all::<Playbook>().unwrap().len(),
        w.store.all::<Thread>().unwrap().len(),
        w.store.all::<Contact>().unwrap().len(),
        w.store.all::<Ask>().unwrap().len(),
        w.store.all::<Run>().unwrap().len(),
    ]
}

fn on_notice(w: &mut World, scope: Scope, name: &str) -> RoutineId {
    let when = RoutineWhen::On { event: "notice.posted".into(), filter: None, debounce_ms: Some(1_000), coalesce: true };
    let create = RoutineCreate { id: None, scope, name: name.into(), note: String::new(), reads: None, when, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

/// Every command of the sweep, from each thread wholly inside the sealed
/// compartment, naming an open project reads word for word as naming a
/// ghost `prj_` id, and nothing is made: no notice lands in the open
/// project, so none of its routines (nor the workspace's) is set off.
#[test]
fn sealed_work_names_an_open_project_as_a_missing_one() {
    let mut w = World::new();
    let Walls { client_a, launch, office, .. } = walls(&mut w);
    on_notice(&mut w, Scope::Project { project: launch.clone() }, "Launch watch");
    on_notice(&mut w, Scope::Workspace, "Everywhere");
    let no_project: ProjectId = ghost("prj");
    let before = rows(&w);
    let names = (w.store.find::<Project>(launch.as_str()).unwrap().unwrap().name, w.store.find::<Project>(office.as_str()).unwrap().unwrap().name);
    for (who, by) in sealed_callers(&mut w, &client_a) {
        let before = rows(&w);
        for open in [&launch, &office] {
            for (what, make) in sweep() {
                let kept = w.refused(World::agent(&by), make(open));
                let gone = w.refused(World::agent(&by), make(&no_project));
                read_alike(RowKind::Project, &kept, open.as_str(), &gone, no_project.as_str(), &format!("{who}, naming {open}, {what}"));
            }
        }
        assert_eq!(rows(&w), before, "{who}: nothing was made");
    }
    assert_eq!(rows(&w)[4], before[4], "no notice was posted");
    assert!(w.store.all::<Notice>().unwrap().iter().all(|n| n.project.as_ref() != Some(&launch) && n.project.as_ref() != Some(&office)), "no notice is in an open project");
    assert!(w.store.all::<Run>().unwrap().is_empty(), "no routine ran");
    let after = (w.store.find::<Project>(launch.as_str()).unwrap().unwrap().name, w.store.find::<Project>(office.as_str()).unwrap().unwrap().name);
    assert_eq!(after, names, "the open projects are as they were");
}

/// A row named by its id: the command, the row's kind, its id, a ghost id
/// of that kind, and the command naming an id.
type Named = (&'static str, RowKind, String, String, Box<dyn Fn(&str) -> Command>);

/// An ask raised by `thread`, filed under its project, if any.
fn raise(w: &mut World, thread: &ThreadId) -> AskId {
    made(&w.ok(
        World::agent(thread),
        command(
            "ask.raise",
            json!({
                "thread": thread,
                "title": "Ship the release notes?",
                "context": "The release notes for version 4 are written; publishing them puts them on the site before Friday's launch.",
                "parts": [{ "kind": "approve", "action": "Publish the notes", "does": "Puts them live.", "where": "The site", "undo": "Take them down." }],
            }),
        ),
    ))
}

fn notice_by(w: &mut World, actor: Actor, project: Option<&ProjectId>, thread: Option<&ThreadId>) -> NoticeId {
    made(&w.ok(actor, Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Something happened.".into(), key: None, project: project.cloned(), thread: thread.cloned(), supersedes: Vec::new() })))
}

/// A row of an open project named by its id (a rule, a role, a playbook,
/// a folder of past sessions, a contact tied to it), and an ask of an open
/// project and one of Home, each read word for word as one that is not
/// there to every thread wholly inside the sealed compartment, and each is
/// left as it was. `notice.dismiss` is the member's (or the owner's
/// assistant's) alone, so a project thread is refused it as not allowed
/// for any id: an open notice and a ghost one still read word for word
/// alike, and none is dismissed.
#[test]
fn sealed_work_names_no_row_of_open_work() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let home = w.thread(None, "Setting up");
    let rule: RuleId = made(&w.ok(w.member(), command("rule.add", json!({ "scope": scope(&launch), "text": "Proof twice" }))));
    let role: RoleId = made(&w.ok(w.member(), command("role.create", json!({ "scope": scope(&launch), "name": "Proofreader", "text": "Reads proofs." }))));
    let playbook: PlaybookId = made(&w.ok(w.member(), command("playbook.create", json!({ "scope": scope(&launch), "name": "Steps", "steps": one_step() }))));
    let contact: ContactId = made(&w.ok(w.member(), command("contact.add", json!({ "name": "Ana", "projects": [launch] }))));
    let node: NodeId = IdGen::new().id(START);
    w.ok(w.member(), Command::SourceAdd(SourceAdd { node: node.clone(), path: "/home/launch".into(), name: "Launch sessions".into(), format: SourceFormat::Open, project: Some(launch.clone()) }));
    let folder = format!("{node}:/home/launch");
    let ghost_folder = format!("{node}:/home/{GHOST}");
    let open_ask = raise(&mut w, &open_worker);
    let home_ask = raise(&mut w, &home);
    assert_eq!(w.ask(&open_ask).project.as_ref(), Some(&launch), "the premise: filed under the open project");
    assert_eq!(w.ask(&home_ask).project, None, "the premise: Home's ask is in no project");
    let member = w.member();
    let in_project = notice_by(&mut w, member.clone(), Some(&launch), None);
    let on_thread = notice_by(&mut w, World::agent(&open_worker), None, None);
    let from_home = notice_by(&mut w, World::agent(&home), None, None);
    let workspace = notice_by(&mut w, member, None, None);

    let withdraw = |id: &str| command("ask.withdraw", json!({ "ask": id, "note": "No longer needed." }));
    let answer = |id: &str| Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: id.parse().unwrap(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None });
    let update = |id: &str| command("ask.update", json!({ "ask": id, "reason": "The date moved.", "title": "Ship the notes on Monday?" }));
    let dismiss = |id: &str| command("notice.dismiss", json!({ "notice": id }));
    let node_for = node.clone();
    let named: Vec<Named> = vec![
        ("rule.remove", RowKind::Rule, rule.to_string(), format!("rul_{GHOST}"), Box::new(|id| command("rule.remove", json!({ "rule": id })))),
        ("rule.edit", RowKind::Rule, rule.to_string(), format!("rul_{GHOST}"), Box::new(|id| command("rule.edit", json!({ "rule": id, "text": "Peek" })))),
        ("role.remove", RowKind::Role, role.to_string(), format!("rol_{GHOST}"), Box::new(|id| command("role.remove", json!({ "role": id })))),
        ("playbook.remove", RowKind::Playbook, playbook.to_string(), format!("pbk_{GHOST}"), Box::new(|id| command("playbook.remove", json!({ "playbook": id })))),
        ("contact.remove", RowKind::Contact, contact.to_string(), format!("ctc_{GHOST}"), Box::new(|id| command("contact.remove", json!({ "contact": id })))),
        (
            "source.remove",
            RowKind::SessionSource,
            folder.clone(),
            ghost_folder.clone(),
            Box::new(move |id| command("source.remove", json!({ "node": node_for, "path": id.split_once(':').unwrap().1 }))),
        ),
        ("ask.withdraw, an open project's", RowKind::Ask, open_ask.to_string(), format!("ask_{GHOST}"), Box::new(withdraw)),
        ("ask.answer, an open project's", RowKind::Ask, open_ask.to_string(), format!("ask_{GHOST}"), Box::new(answer)),
        ("ask.update, an open project's", RowKind::Ask, open_ask.to_string(), format!("ask_{GHOST}"), Box::new(update)),
        ("ask.withdraw, Home's", RowKind::Ask, home_ask.to_string(), format!("ask_{GHOST}"), Box::new(withdraw)),
        ("ask.answer, Home's", RowKind::Ask, home_ask.to_string(), format!("ask_{GHOST}"), Box::new(answer)),
        ("ask.update, Home's", RowKind::Ask, home_ask.to_string(), format!("ask_{GHOST}"), Box::new(update)),
    ];
    let notices = [("an open project's", &in_project), ("an open thread's", &on_thread), ("Home's", &from_home), ("the workspace's", &workspace)];
    let ghost_notice = format!("ntc_{GHOST}");
    let snapshot = |w: &World| {
        (
            w.store.find::<Rule>(rule.as_str()).unwrap(),
            w.store.find::<Role>(role.as_str()).unwrap(),
            w.store.find::<Playbook>(playbook.as_str()).unwrap(),
            w.store.find::<Contact>(contact.as_str()).unwrap(),
            w.store.find::<SessionSource>(&folder).unwrap().is_some(),
            (w.ask(&open_ask).state, w.ask(&open_ask).title),
            (w.ask(&home_ask).state, w.ask(&home_ask).title),
            w.store.all::<Notice>().unwrap(),
        )
    };
    let before = snapshot(&w);
    for (who, by) in sealed_callers(&mut w, &client_a) {
        for (what, kind, kept_id, gone_id, make) in &named {
            let kept = w.refused(World::agent(&by), make(kept_id));
            let gone = w.refused(World::agent(&by), make(gone_id));
            read_alike(*kind, &kept, kept_id, &gone, gone_id, &format!("{who}, {what}"));
        }
        for (what, notice) in &notices {
            let kept = w.refused(World::agent(&by), dismiss(notice.as_str()));
            let gone = w.refused(World::agent(&by), dismiss(&ghost_notice));
            assert_eq!(
                format!("{kept} | {kept:?}").replace(notice.as_str(), "<id>"),
                format!("{gone} | {gone:?}").replace(&ghost_notice, "<id>"),
                "{who}, notice.dismiss, {what}: an open notice and a missing one read apart"
            );
        }
    }
    assert_eq!(snapshot(&w), before, "each row is as it was");

    // Controls: the open project's own worker withdraws its ask, and Home
    // its own.
    w.ok(World::agent(&open_worker), withdraw(open_ask.as_str()));
    w.ok(World::agent(&home), withdraw(home_ask.as_str()));
}

/// `#8435` M2: an ask of no project and no thread (the workspace's, here
/// one the hub raised) is open work: each thread wholly inside the sealed
/// compartment, and a straddler, is refused it word for word as a ghost
/// `ask_` id, and it is left as it was; an open thread is never told it is
/// not there.
#[test]
fn a_workspace_ask_reads_as_missing_to_sealed_work_and_a_straddler() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let raised = w
        .hub(command(
            "ask.raise",
            json!({
                "title": "Renew the domain?",
                "context": "The workspace's domain lapses at the end of the month; renewing keeps every project's links working.",
                "parts": [{ "kind": "approve", "action": "Renew the domain", "does": "Pays for another year.", "where": "The registrar", "undo": "Let it lapse next year." }],
            }),
        ))
        .unwrap_or_else(|refused| panic!("the hub raises a workspace ask: {refused:?}"));
    let ask: AskId = made(&raised);
    assert_eq!((w.ask(&ask).project, w.ask(&ask).thread), (None, None), "the premise: the workspace's");
    let ghost_ask = format!("ask_{GHOST}");
    let withdraw = |id: &str| command("ask.withdraw", json!({ "ask": id, "note": "No longer needed." }));
    let mut callers = sealed_callers(&mut w, &client_a);
    let sealed_root = callers[1].1.clone();
    callers.push(("straddler", helper_of(&mut w, &sealed_root, Some(&launch), "Spring launch, from Client A")));
    let before = (w.ask(&ask).state, w.ask(&ask).title);
    for (who, by) in &callers {
        let kept = w.refused(World::agent(by), withdraw(ask.as_str()));
        let gone = w.refused(World::agent(by), withdraw(&ghost_ask));
        read_alike(RowKind::Ask, &kept, ask.as_str(), &gone, &ghost_ask, &format!("{who}, ask.withdraw, the workspace's ask"));
    }
    assert_eq!((w.ask(&ask).state, w.ask(&ask).title), before, "the ask is as it was");
    // Control: an open thread is never told the workspace's ask is not there.
    if let Err(refused) = w.send(World::agent(&open_worker), withdraw(ask.as_str())) {
        assert!(!matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Ask), "an open thread: {refused:?}");
    }
}

fn notice_to(thread: &ThreadId) -> Command {
    Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Peek.".into(), key: None, project: None, thread: Some(thread.clone()), supersedes: Vec::new() })
}

/// A notice to an open thread (a worker, an open project's Hive) or to a
/// Home thread, from each thread wholly inside the sealed compartment and
/// from a straddler, reads word for word as one to a ghost `thr_` id;
/// nothing is posted, so no open routine is set off.
#[test]
fn sealed_work_and_a_straddler_post_no_notice_to_an_open_or_home_thread() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let open_hive = w.hive(&launch);
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let home = w.thread(None, "Setting up");
    on_notice(&mut w, Scope::Project { project: launch.clone() }, "Launch watch");
    on_notice(&mut w, Scope::Workspace, "Everywhere");
    let mut callers = sealed_callers(&mut w, &client_a);
    let sealed_root = callers[1].1.clone();
    callers.push(("straddler", helper_of(&mut w, &sealed_root, Some(&launch), "Spring launch, from Client A")));
    let no_thread: ThreadId = ghost("thr");
    let before = rows(&w);
    for (who, by) in &callers {
        for (target_is, target) in [("an open worker", &open_worker), ("an open Hive", &open_hive), ("a Home thread", &home)] {
            let kept = w.refused(World::agent(by), notice_to(target));
            let gone = w.refused(World::agent(by), notice_to(&no_thread));
            read_alike(RowKind::Thread, &kept, target.as_str(), &gone, no_thread.as_str(), &format!("{who}, to {target_is}"));
        }
    }
    assert_eq!(rows(&w), before, "nothing was posted");
    assert!(w.store.all::<Run>().unwrap().is_empty(), "no routine ran");

    // Controls: a straddler still posts to itself; open threads to each
    // other and from Home; sealed work inside its compartment.
    let straddler = callers.last().unwrap().1.clone();
    w.ok(World::agent(&straddler), notice_to(&straddler));
    w.ok(World::agent(&open_worker), notice_to(&home));
    w.ok(World::agent(&home), notice_to(&open_worker));
    for (who, by) in &callers[..3] {
        let applied = w.send(World::agent(by), notice_to(&sealed_root)).unwrap_or_else(|refused| panic!("{who}, to its sealed root: {refused:?}"));
        assert!(matches!(applied.output, Output::Created { .. }), "{who}: {:?}", applied.output);
    }
}

fn wiki_refused(err: StoreError, named: &ProjectId, what: &str) -> String {
    match err {
        StoreError::Refused(no) => match *no {
            Rejected::NotFound { row } if row.kind == RowKind::Project && row.id == named.as_str() => format!("{:?}", Rejected::NotFound { row: RowRef::new(RowKind::Project, "<project>") }),
            other => panic!("{what}: not refused as nothing: {other:?}"),
        },
        other => panic!("{what}: not refused: {other}"),
    }
}

/// The wiki: a thread wholly inside the sealed compartment naming an open
/// project in a read, a write or an asset reads word for word as naming a
/// ghost `prj_` id, as a straddler naming its own project does. Before,
/// the open project passed (`!work.sealed()`) and was refused as another
/// project's: told apart from nothing.
#[test]
fn the_wiki_names_no_open_project_to_sealed_work_nor_its_own_to_a_straddler() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let no_project: ProjectId = ghost("prj");
    let mut callers: Vec<(String, ThreadId, ProjectId)> = sealed_callers(&mut w, &client_a).into_iter().map(|(who, by)| (format!("{who}, an open project"), by, launch.clone())).collect();
    let sealed_root = callers[1].1.clone();
    let straddler = helper_of(&mut w, &sealed_root, Some(&launch), "Spring launch, from Client A");
    callers.push(("straddler, its own project".into(), straddler, launch.clone()));
    let at = format!("sha256:{}", "a".repeat(64));
    let reads = |w: &World, me: &Actor, p: &ProjectId| -> Vec<(&'static str, StoreError)> {
        vec![
            ("wiki_index", w.store.wiki_index(me, &WikiIndexArgs { project: Some(p.clone()), archived: false, prefix: None, ..Default::default() }, w.now).unwrap_err()),
            ("wiki_read", w.store.wiki_read(me, &WikiReadArgs { project: Some(p.clone()), slug: "rules".into(), version: None, ..Default::default() }, w.now).unwrap_err()),
            ("wiki_search", w.store.wiki_search(me, &WikiSearchArgs { contact: None, all_contacts: false, project: Some(p.clone()), query: "rules".into(), archived: true, limit: None, prefix: None }, w.now).unwrap_err()),
            ("wiki_history", w.store.wiki_history(me, &WikiHistoryArgs { contact: None, project: Some(p.clone()), slug: "rules".into(), limit: None, bodies: Some(true), before: None }).unwrap_err()),
            ("wiki_project_to_write", w.store.wiki_project_to_write(me, Some(p)).unwrap_err()),
            ("wiki_asset_admit", w.store.wiki_asset_admit(me, Some(p), &at).unwrap_err()),
        ]
    };
    for (who, by, project) in &callers {
        let me = World::agent(by);
        for ((what, kept), (_, gone)) in reads(&w, &me, project).into_iter().zip(reads(&w, &me, &no_project)) {
            let what = format!("{who}, {what}");
            assert_eq!(wiki_refused(kept, project, &what), wiki_refused(gone, &no_project, &what), "{what}");
        }
        let write = |p: &ProjectId| Command::WikiWrite(WikiWrite { project: Some(p.clone()), slug: "leak".into(), title: Some("Leak".into()), summary: Some("x".into()), body: "x".into(), ..Default::default() });
        let kept = w.refused(me.clone(), write(project));
        let gone = w.refused(me.clone(), write(&no_project));
        read_alike(RowKind::Project, &kept, project.as_str(), &gone, no_project.as_str(), &format!("{who}, wiki.write"));
    }

    // Controls: a sealed thread reads its own project's wiki; an open
    // worker naming another open project is still told it is another's.
    let sealed_worker = World::agent(&sealed_root);
    assert!(w.store.wiki_read(&sealed_worker, &WikiReadArgs { project: Some(client_a.clone()), slug: "rules".into(), version: None, ..Default::default() }, w.now).is_ok());
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let office = w.project("Another open one");
    let err = w.store.wiki_read(&World::agent(&open_worker), &WikiReadArgs { project: Some(office), slug: "rules".into(), version: None, ..Default::default() }, w.now).unwrap_err().to_string();
    assert!(err.contains("own project"), "{err}");
}

/// The board: a helper outside projects under a sealed root naming an open
/// project's board (`board.post_many` too, which names a project per
/// message and which the guard never reads) reads word for word as a ghost
/// `prj_` id. Home's helper is unchanged: told it works on its own board.
#[test]
fn the_board_names_no_open_project_to_a_sealed_helper_outside_projects() {
    let mut w = World::new();
    let Walls { client_a, launch, .. } = walls(&mut w);
    let no_project: ProjectId = ghost("prj");
    let root = w.thread(Some(&client_a), "Clause review");
    let helper = helper_of(&mut w, &root, None, "Looks a clause up");
    let commands: Vec<(&str, Make)> = vec![
        ("board.post", Box::new(|p: &ProjectId| command("board.post", json!({ "project": p, "channel": "inbox", "body": "Peek" })))),
        ("board.post_many", Box::new(|p: &ProjectId| command("board.post_many", json!({ "posts": [{ "project": p, "channel": "inbox", "body": "Peek" }] })))),
        ("board.mark_read", Box::new(|p: &ProjectId| command("board.mark_read", json!({ "project": p, "seq": 1 })))),
    ];
    let posts = |w: &World| w.store.board_recent_posts(&launch, None, 100).unwrap().0.len();
    let before = posts(&w);
    for (what, make) in &commands {
        let kept = w.refused(World::agent(&helper), make(&launch));
        let gone = w.refused(World::agent(&helper), make(&no_project));
        read_alike(RowKind::Project, &kept, launch.as_str(), &gone, no_project.as_str(), &format!("sealed helper, {what}"));
    }
    assert_eq!(posts(&w), before, "nothing was posted on the open board");

    // Control: a Home thread's helper naming the open project is told it
    // is another's board, not that it is not there.
    let home = w.thread(None, "Setting up");
    for (what, make) in &commands {
        let refused = w.refused(World::agent(&home), make(&launch));
        assert!(!matches!(refused, Rejected::NotFound { .. }), "home, {what}: an open project is not hidden: {refused:?}");
    }
}

/// Non-regression controls: open work naming open work, sealed work naming
/// its own project and its compartment's other one, and the member naming
/// any, are never refused as nothing.
#[test]
fn open_and_same_compartment_work_still_names_what_it_sees() {
    let mut w = World::new();
    let Walls { client_a, client_b, launch, office } = walls(&mut w);
    let open_worker = w.thread(Some(&launch), "Print quotes");
    let home = w.thread(None, "Setting up");
    let callers = sealed_callers(&mut w, &client_a);
    for (what, make) in sweep() {
        // Open to open.
        not_hidden(w.send(World::agent(&open_worker), make(&office)), &office, &format!("open worker, another open project, {what}"));
        not_hidden(w.send(World::agent(&home), make(&launch)), &launch, &format!("home, an open project, {what}"));
        // Sealed to its own project and to its compartment's other one.
        for (who, by) in &callers {
            not_hidden(w.send(World::agent(by), make(&client_a)), &client_a, &format!("{who}, its own project, {what}"));
            not_hidden(w.send(World::agent(by), make(&client_b)), &client_b, &format!("{who}, same compartment, {what}"));
        }
        // The member, anywhere.
        for project in [&client_a, &launch] {
            not_hidden(w.send(w.member(), make(project)), project, &format!("member, {what}"));
        }
    }
    // Home and an open worker still post notices into an open project.
    w.ok(World::agent(&home), command("notice.post", json!({ "project": launch, "text": "From Home." })));
    w.ok(World::agent(&open_worker), command("notice.post", json!({ "project": office, "text": "From the launch." })));
    // A sealed Hive still posts a notice into its own project.
    w.ok(World::agent(&callers[0].1), command("notice.post", json!({ "project": client_a, "text": "Inside." })));
}
