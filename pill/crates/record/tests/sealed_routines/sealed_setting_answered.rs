//! Every setting a thread asks of the member is weighed again on his yes,
//! as the thread that asked (`#13348` N2), not only a routine's
//! (`sealed_routine_setting_answered`).
//!
//! The record checks what a thread's setting names, and the project it is
//! about, when the ask is raised (`setting::guard`, `setting::by_thread`).
//! Walls may move while the ask is open: a project sealed, the asker moved
//! behind a wall. The member's yes (`setting::answered`) then weighs the
//! setting again as the asking thread before anything is done: what it
//! would now refuse closes the ask (the yes spent, the ask withdrawn),
//! changes nothing, records no setting changed, and tells the thread why
//! in words that name no sealed row. A role sealed away reads as one
//! removed. A setting on its own side of every wall is still done on the
//! yes, and a job asked of the member is still left for the hub to start
//! under the id the record minted for it.
//!
//! Step 4 (`waves/active #15952`): a new connection's reach is weighed
//! again too (it is checked where it is worked out, `routine::make_reach`,
//! not by `guard`); a job refused at the yes is told it did not start and
//! is never left for the hub; and a role or pinned page both changed and
//! walled off reads as refused, never by the name the command's own lapse
//! would give.
//!
//! Rebased onto per-contact wikis (#14404): the owner's assistant's change
//! to a pinned page of a contact's wiki is weighed again too (the contact
//! wiki matrix, `wiki::scope_to_write`): moved into a sealed project before
//! the yes, it reaches no contact wiki, so nothing is written.
//!
//! `itm_01M9VCF0C29M3S3QVG37BB75R5`.
//!
//! Run with `cargo test -p pill-record --test sealed_routines sealed_setting_answered::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const REFUSED_TOLD: &str = "Your change (`";
const ROLE_REMOVED_TOLD: &str = "Your change to a role was not made: the role was removed after you proposed it.";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn seal(w: &mut World, projects: &[&ProjectId], name: &str) -> CompartmentId {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    for project in projects {
        w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: (*project).clone(), compartment: Some(vault.clone()) }));
    }
    vault
}

/// The member's own playbook in `project`, of one step.
fn playbook(w: &mut World, project: &ProjectId, name: &str) -> PlaybookId {
    made(&w.ok(
        w.member(),
        command(
            "playbook.create",
            json!({
                "scope": { "kind": "project", "project": project },
                "name": name,
                "guidance": "Step by step",
                "steps": [{ "title": "Draft the posters", "closes_on": { "kind": "manual" } }],
            }),
        ),
    ))
}

fn copy(book: &PlaybookId, to: &ProjectId) -> Command {
    command("playbook.copy", json!({ "playbook": book, "to_project": to }))
}

/// The playbooks of `project`, by name.
fn playbooks_in(w: &World, project: &ProjectId) -> Vec<String> {
    w.store
        .all::<Playbook>()
        .unwrap()
        .into_iter()
        .filter(|p| p.scope == Scope::Project { project: project.clone() })
        .map(|p| p.name)
        .collect()
}

fn raised(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("no ask raised: {other:?}"),
    }
}

/// The thread asks; the ask must be raised.
fn ask(w: &mut World, by: &ThreadId, command: Command) -> AskId {
    raised(&w.ok(World::agent(by), command))
}

fn yes_to(w: &World, ask: &AskId) -> Command {
    let part = w.ask(ask).parts[0].id.clone();
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part, value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None, kept_files: Vec::new() })
}

/// What the thread was told of its asks that could not be done, starting
/// with `start`.
fn told(w: &World, thread: &ThreadId, start: &str) -> Vec<String> {
    w.store
        .find::<Thread>(thread.as_str())
        .unwrap()
        .map(|t| t.queued.into_iter().map(|m| m.text).filter(|t| t.starts_with(start)).collect())
        .unwrap_or_default()
}

/// Every row the record keeps of the kinds a refused yes must leave alone.
fn rows(w: &World) -> Value {
    json!({
        "playbooks": w.store.all::<Playbook>().unwrap(),
        "projects": w.store.all::<Project>().unwrap(),
        "roles": w.store.all::<Role>().unwrap(),
        "connections": w.store.all::<Connection>().unwrap(),
        "jobs": w.store.all::<Job>().unwrap(),
        "wiki": w.store.all::<WikiPage>().unwrap(),
    })
}

/// The member's yes to `ask`, which the record refuses as the thread that
/// asked: accepted, the ask closed with the yes spent, nothing changed, no
/// setting changed. Returns the ask's note and what the thread was told.
fn refused_on_yes(w: &mut World, ask: &AskId, asker: &ThreadId, start: &str, what: &str) -> (String, String) {
    let before = rows(w);
    let told_before = told(w, asker, start).len();
    let yes = yes_to(w, ask);
    let applied = w.send(w.member(), yes).unwrap_or_else(|e| panic!("{what}: the yes is taken, and the ask closed: {e} ({e:?})"));
    assert!(events_of(&applied.events, EventKind::SettingChanged).is_empty(), "{what}: a setting changed on a refused yes");
    assert_eq!(rows(w), before, "{what}: nothing changed");
    let row = w.ask(ask);
    let withdrawn = row.withdrawn.clone().unwrap_or_else(|| panic!("{what}: the ask is closed, never left open on a yes"));
    assert!(row.parts[0].answer.as_ref().and_then(|a| a.used).is_some(), "{what}: the yes is spent");
    let now = told(w, asker, start);
    assert!(now.len() > told_before, "{what}: the thread is told");
    (withdrawn.note, now.last().cloned().unwrap())
}

fn assert_silent(what: &str, words: &str, secrets: &[String]) {
    for secret in secrets {
        assert!(!words.contains(secret.as_str()), "{what}: says `{secret}` across the wall:\n{words}");
    }
}

/// Two open projects (Spring launch, Summer fair) and a Home thread outside
/// projects.
struct Walls {
    w: World,
    launch: ProjectId,
    fair: ProjectId,
    home: ThreadId,
}

fn walls() -> Walls {
    walls_in(World::new())
}

fn walls_in(mut w: World) -> Walls {
    let launch = w.project("Spring launch");
    let fair = w.project("Summer fair");
    let home = w.thread(None, "Setting up");
    Walls { w, launch, fair, home }
}

/// The brief's case: Home asks to copy an open project's playbook into
/// another open project; the member seals the source before his yes.
/// Nothing is copied across the wall, and nothing names the sealed project
/// or its playbook.
#[test]
fn a_playbook_copy_whose_source_is_sealed_before_the_yes_is_not_made() {
    let mut s = walls();
    let book = playbook(&mut s.w, &s.launch, "Poster run");
    let asked = ask(&mut s.w, &s.home.clone(), copy(&book, &s.fair));
    let vault = seal(&mut s.w, &[&s.launch.clone()], "Launch vault");
    let (note, told) = refused_on_yes(&mut s.w, &asked, &s.home, REFUSED_TOLD, "source sealed");
    assert!(told.starts_with("Your change (`playbook.copy`) was not made"), "{told}");
    let secrets = ["Spring launch".to_owned(), "Poster run".to_owned(), "Launch vault".to_owned(), "Draft the posters".to_owned(), s.launch.to_string(), vault.to_string()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told, &secrets);
    assert!(playbooks_in(&s.w, &s.fair).is_empty(), "nothing copied into the open project");
}

/// The destination sealed before the yes: nothing is copied into it.
#[test]
fn a_playbook_copy_whose_destination_is_sealed_before_the_yes_is_not_made() {
    let mut s = walls();
    let book = playbook(&mut s.w, &s.launch, "Poster run");
    let asked = ask(&mut s.w, &s.home.clone(), copy(&book, &s.fair));
    seal(&mut s.w, &[&s.fair.clone()], "Fair vault");
    let (note, told) = refused_on_yes(&mut s.w, &asked, &s.home, REFUSED_TOLD, "destination sealed");
    let secrets = ["Summer fair".to_owned(), "Fair vault".to_owned()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told, &secrets);
    assert!(playbooks_in(&s.w, &s.fair).is_empty(), "nothing copied into the sealed project");
}

/// The asker moved into a sealed project before the yes: a sealed thread
/// sees no open project, so it copies nothing between two.
#[test]
fn a_playbook_copy_whose_asker_moved_behind_a_wall_is_not_made() {
    let mut s = walls();
    let book = playbook(&mut s.w, &s.launch, "Poster run");
    let mover = s.w.thread(None, "Moving out");
    let asked = ask(&mut s.w, &mover, copy(&book, &s.fair));
    let client = s.w.project("Client A");
    seal(&mut s.w, &[&client], "Clients");
    s.w.ok(s.w.member(), Command::ThreadMove(ThreadMove { thread: mover.clone(), project: Some(client.clone()) }));
    let (_, told) = refused_on_yes(&mut s.w, &asked, &mover, REFUSED_TOLD, "asker moved");
    assert_silent("told", &told, &["Spring launch".to_owned(), "Summer fair".to_owned(), "Poster run".to_owned()]);
    assert!(playbooks_in(&s.w, &s.fair).is_empty(), "nothing copied");
}

/// Walls as they were: the copy is made on the yes, as before.
#[test]
fn a_playbook_copy_whose_walls_held_is_made_on_the_yes() {
    let mut s = walls();
    let book = playbook(&mut s.w, &s.launch, "Poster run");
    let asked = ask(&mut s.w, &s.home.clone(), copy(&book, &s.fair));
    let yes = yes_to(&s.w, &asked);
    let applied = s.w.ok(s.w.member(), yes);
    assert_eq!(events_of(&applied.events, EventKind::SettingChanged).len(), 1, "the setting changed");
    assert_eq!(playbooks_in(&s.w, &s.fair), vec!["Poster run".to_owned()], "copied");
    let row = s.w.ask(&asked);
    assert!(row.withdrawn.is_none(), "answered, not withdrawn");
    assert!(row.parts[0].answer.as_ref().and_then(|a| a.used).is_some(), "the yes is spent");
    assert!(told(&s.w, &s.home, REFUSED_TOLD).is_empty(), "nothing told of a refusal");
}

/// Another project's rename, asked from Home; the project sealed before
/// the yes. It is not renamed, and its name is never told.
#[test]
fn another_projects_rename_sealed_before_the_yes_is_not_made() {
    let mut s = walls();
    let asked = ask(&mut s.w, &s.home.clone(), command("project.rename", json!({ "project": s.launch, "name": "Autumn launch" })));
    seal(&mut s.w, &[&s.launch.clone()], "Launch vault");
    let (note, told) = refused_on_yes(&mut s.w, &asked, &s.home, REFUSED_TOLD, "renamed project sealed");
    assert!(told.starts_with("Your change (`project.rename`) was not made"), "{told}");
    let secrets = ["Spring launch".to_owned(), "Launch vault".to_owned()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told, &secrets);
    let project = s.w.store.find::<Project>(s.launch.as_str()).unwrap().unwrap();
    assert_eq!(project.name, "Spring launch", "not renamed");
}

/// A project role's change that is the member's alone, asked from Home;
/// the project sealed before the yes. It is not made, and the thread reads
/// it as a role removed, word for word: never the role's name, nor that it
/// is there behind a wall.
#[test]
fn a_role_change_sealed_before_the_yes_reads_as_a_role_removed() {
    let mut s = walls();
    let role = s.w.project_role(&s.launch, ProjectRole::Workhorse);
    let name = s.w.store.find::<Role>(role.as_str()).unwrap().unwrap().name;
    let asked = ask(&mut s.w, &s.home.clone(), command("role.update", json!({ "role": role, "at_once": 7 })));
    seal(&mut s.w, &[&s.launch.clone()], "Launch vault");
    let (note, told) = refused_on_yes(&mut s.w, &asked, &s.home, "Your change to a role", "role's project sealed");
    assert_eq!(told, ROLE_REMOVED_TOLD, "a sealed role reads as one removed");
    let secrets = ["Spring launch".to_owned(), "Launch vault".to_owned()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told, &[name, role.to_string()]);
    assert_ne!(s.w.store.find::<Role>(role.as_str()).unwrap().unwrap().at_once, Some(7), "not changed");
}

/// A job a thread asked of the member is weighed again as the thread too,
/// under the id the record minted for it and kept in the ask: that id is
/// no id the thread chose, so the yes is still left for the hub to start
/// it (the yes not spent, the ask not withdrawn).
#[test]
fn a_job_asked_of_the_member_is_still_left_for_the_hub() {
    let mut s = walls();
    let worker = s.w.thread(Some(&s.launch.clone()), "Print run");
    s.w.ok(s.w.member(), command("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key", "use_for_heavy_jobs": true })));
    s.w.ok(s.w.member(), command("workspace.set_asks_first", json!({ "asks_first": "commands" })));
    let asked = ask(&mut s.w, &worker, command("job.start", json!({ "thread": worker, "command": "make", "sandbox": {} })));
    let Some(PartSpec::Change { of: Some(ChangeOf::Setting { command: kept }), .. }) = s.w.ask(&asked).parts.first().map(|p| p.spec.clone()) else {
        panic!("a job's ask")
    };
    assert!(matches!(&*kept, Command::JobStart(JobStart { id: Some(_), .. })), "the record minted its id: {kept:?}");
    let yes = yes_to(&s.w, &asked);
    s.w.ok(s.w.member(), yes);
    let row = s.w.ask(&asked);
    assert!(row.withdrawn.is_none(), "not withdrawn: {:?}", row.withdrawn);
    assert!(row.parts[0].answer.as_ref().is_some_and(|a| a.used.is_none()), "the yes is left for the hub");
    assert!(told(&s.w, &worker, REFUSED_TOLD).is_empty(), "nothing told of a refusal");
}

fn only(projects: &[&ProjectId]) -> Reach {
    Reach { projects: ProjectReach::Only { projects: projects.iter().map(|p| (*p).clone()).collect() }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() }
}

/// A thread's new reader connection, reaching `reach`.
fn make_connection(name: &str, reach: Reach) -> Command {
    Command::ConnectionMake(ConnectionMake {
        id: None,
        name: name.into(),
        reader: "blob:reader-1".into(),
        reader_text: None,
        runs_on: RunsOn::Kind { kind: "any".into() },
        declares: Declares { reads: vec![Readable { what: "inbox".into(), options: Vec::new() }], ..Declares::default() },
        credential: None,
        kind: None,
        backend: ConnectionBackend::Reader,
        summary: Some("Reads the launch inbox".into()),
        use_when: None,
        reach: Some(reach),
    })
}

fn connection_named(w: &World, name: &str) -> bool {
    w.store.all::<Connection>().unwrap().iter().any(|c| c.name == name)
}

/// P1-1: a new connection Home asks for, reaching only an open project;
/// the project sealed before the yes. No connection is made for sealed
/// work, and nothing names the project or its vault.
#[test]
fn a_connection_whose_reach_is_sealed_before_the_yes_is_not_made() {
    let mut s = walls();
    let asked = ask(&mut s.w, &s.home.clone(), make_connection("Launch inbox", only(&[&s.launch])));
    seal(&mut s.w, &[&s.launch.clone()], "Launch vault");
    let (note, told) = refused_on_yes(&mut s.w, &asked, &s.home, REFUSED_TOLD, "reach sealed");
    assert!(told.starts_with("Your change (`connection.make`) was not made"), "{told}");
    let secrets = ["Spring launch".to_owned(), "Launch vault".to_owned()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told, &secrets);
    assert!(!connection_named(&s.w, "Launch inbox"), "no connection made");
}

/// P1-1, the other ways a reach's walls move: the asker moved into a sealed
/// project (sealed work sees no open project), and a sealed thread's reach
/// naming another project of its compartment, which the member then moves
/// out to open work (sealed work never writes into open work).
#[test]
fn a_connection_whose_reach_moved_across_a_wall_before_the_yes_is_not_made() {
    let mut s = walls();
    // The asker moved behind a wall.
    let mover = s.w.thread(None, "Moving out");
    let moved = ask(&mut s.w, &mover, make_connection("Fair inbox", only(&[&s.fair])));
    let client_a = s.w.project("Client A");
    let client_b = s.w.project("Client B");
    seal(&mut s.w, &[&client_a, &client_b], "Clients");
    s.w.ok(s.w.member(), Command::ThreadMove(ThreadMove { thread: mover.clone(), project: Some(client_a.clone()) }));
    let (_, told) = refused_on_yes(&mut s.w, &moved, &mover, REFUSED_TOLD, "asker moved");
    assert_silent("told", &told, &["Summer fair".to_owned()]);
    assert!(!connection_named(&s.w, "Fair inbox"));

    // Sealed work's reach, its project moved out to open work.
    let sealed = s.w.thread(Some(&client_a), "Contract desk");
    let opened = ask(&mut s.w, &sealed, make_connection("Client B inbox", only(&[&client_b])));
    s.w.ok(s.w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client_b.clone(), compartment: None }));
    let (note, told) = refused_on_yes(&mut s.w, &opened, &sealed, REFUSED_TOLD, "reach moved to open work");
    assert_silent("note", &note, &["Client B".to_owned()]);
    assert_silent("told", &told, &["Client B".to_owned()]);
    assert!(!connection_named(&s.w, "Client B inbox"), "sealed work wrote into open work");
}

/// A place the member adds for every open project and thread outside them.
fn place(w: &mut World, name: &str) -> PlaceId {
    w.place(name, 2)
}

/// P2-2 (a): a job Home asks the member to run at a place; the place kept
/// for a sealed compartment, or removed, before the yes. Not started: the
/// yes is spent, so the hub never finishes it, no job row is made, and the
/// thread is told it did not start, naming neither the place nor the vault.
#[test]
fn a_job_whose_place_is_walled_off_or_removed_before_the_yes_does_not_start() {
    let mut s = walls();
    s.w.ok(s.w.member(), command("workspace.set_asks_first", json!({ "asks_first": "commands" })));
    let sealed_place = place(&mut s.w, "Build box");
    let gone_place = place(&mut s.w, "Spare box");
    let home = s.home.clone();
    let walled = ask(&mut s.w, &home, command("job.start", json!({ "thread": home, "command": "make release", "place": sealed_place })));
    let removed = ask(&mut s.w, &home, command("job.start", json!({ "thread": home, "command": "make release", "place": gone_place })));
    let client = s.w.project("Client A");
    let vault = seal(&mut s.w, &[&client], "Clients");
    s.w.ok(
        s.w.member(),
        Command::ReachSet(ReachSet {
            inherit: false,
            target: ReachTarget::Place { place: sealed_place.clone() },
            reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![vault.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() }),
            force: true,
        }),
    );
    s.w.ok(s.w.member(), Command::PlaceRemove(OnPlace { place: gone_place.clone() }));
    const STARTED: &str = "The job you asked for (`make release`) did not start";
    let (note, told) = refused_on_yes(&mut s.w, &walled, &home, STARTED, "place walled off");
    let secrets = ["Build box".to_owned(), "Clients".to_owned(), "Client A".to_owned(), vault.to_string()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told, &secrets);
    let (_, told_gone) = refused_on_yes(&mut s.w, &removed, &home, STARTED, "place removed");
    // Walled off and removed read alike, but for the id the thread named.
    assert_eq!(told.replace(sealed_place.as_str(), "PLACE"), told_gone.replace(gone_place.as_str(), "PLACE"), "walled off and removed told apart");
    assert!(s.w.store.all::<Job>().unwrap().is_empty(), "a job row was made");
}

/// P2-2 (b): a project role's change asked from Home; the member changes
/// the role and then seals its project before the yes. The role's own
/// lapse (which names it) never answers: it reads word for word as a role
/// removed, naming neither the role, its project nor the vault.
#[test]
fn a_role_changed_and_sealed_before_the_yes_reads_as_a_role_removed() {
    let mut s = walls();
    let role = s.w.project_role(&s.launch, ProjectRole::Workhorse);
    let name = s.w.store.find::<Role>(role.as_str()).unwrap().unwrap().name;
    let asked = ask(&mut s.w, &s.home.clone(), command("role.update", json!({ "role": role, "at_once": 7 })));
    s.w.ok(s.w.member(), command("role.update", json!({ "role": role, "text": "Builds the posters" })));
    seal(&mut s.w, &[&s.launch.clone()], "Launch vault");
    let (note, told) = refused_on_yes(&mut s.w, &asked, &s.home, "Your change to a role", "role changed and sealed");
    assert_eq!(told, ROLE_REMOVED_TOLD, "a sealed role reads as one removed, never as one changed");
    let secrets = ["Spring launch".to_owned(), "Launch vault".to_owned(), name.clone()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told, &[name, role.to_string(), "Spring launch".to_owned()]);
}

/// P2-2 (b): a thread of an open project proposes a change to its pinned
/// page; the member changes the page and moves the asker into a sealed
/// project before the yes (a helper: a workhorse never leaves its role's
/// project). The page's own lapse (which names its title and
/// slug) never answers: the change is refused naming neither the page, its
/// slug, its project nor the vault.
#[test]
fn a_pinned_page_changed_and_walled_off_before_the_yes_is_refused_by_no_name() {
    let mut s = walls();
    let me = s.w.member();
    let page = |body: &str, expected: Option<u32>| WikiWrite {
        project: Some(s.launch.clone()),
        slug: "poster-runbook".into(),
        title: expected.is_none().then(|| "Poster runbook".to_owned()),
        summary: Some("How the posters go out".into()),
        body: body.into(),
        expected_version: expected,
        change_summary: if expected.is_some() { "Rewrote it".into() } else { String::new() },
        ..Default::default()
    };
    s.w.ok(me.clone(), Command::WikiWrite(page("Print, then post.", None)));
    s.w.ok(me.clone(), Command::WikiPin(WikiPin { project: Some(s.launch.clone()), contact: None, slug: "poster-runbook".into(), pinned: true }));
    // A helper (no role of its own, so the member may move it), moved into
    // the project to work on its wiki.
    let mut create = new_thread(None, "Poster desk");
    create.parent = Some(ThreadParent { thread: s.home.clone(), parent_as: ParentAs::Helper });
    let writer: ThreadId = made(&s.w.ok(me.clone(), Command::ThreadCreate(create)));
    s.w.ok(me.clone(), Command::ThreadMove(ThreadMove { thread: writer.clone(), project: Some(s.launch.clone()) }));
    let asked = ask(&mut s.w, &writer, Command::WikiWrite(page("Post, then print.", Some(1))));
    s.w.ok(me.clone(), Command::WikiWrite(page("Print twice, then post.", Some(1))));
    let client = s.w.project("Client A");
    let vault = seal(&mut s.w, &[&client], "Clients");
    s.w.ok(me, Command::ThreadMove(ThreadMove { thread: writer.clone(), project: Some(client.clone()) }));
    let (note, told) = refused_on_yes(&mut s.w, &asked, &writer, REFUSED_TOLD, "page changed and walled off");
    assert!(told.starts_with("Your change (`wiki.write`) was not made"), "{told}");
    let secrets = ["Poster runbook".to_owned(), "poster-runbook".to_owned(), "Spring launch".to_owned(), "Clients".to_owned(), vault.to_string()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told, &secrets);
}

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const LINE_PHONE: &str = "+15550999";
const TARA_PHONE: &str = "+15550111";

fn phone(address: &str) -> ChannelAddress {
    ChannelAddress { kind: "phone".into(), address: address.into() }
}

/// An assistant line with the owner's contact, the owner's assistant
/// thread, and a trusted person (Tara) whose wiki has a pinned page
/// (`home`) the member wrote. The assistant thread and Tara's id.
fn assistant_with_tara(w: &mut World) -> (ThreadId, ContactId) {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into(), "group_id".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(phone(OWNER_PHONE)), own_address: Some(phone(LINE_PHONE)), ..ChannelAdd::default() }),
    );
    if !w.store.all::<Contact>().unwrap().iter().any(|c| c.tier() == Tier::Owner) {
        w.ok(w.member(), Command::AssistantContactAddOwnerLine(OwnerLineAdd { line: "imessage".into(), handle: OWNER_PHONE.into() }));
    }
    let guests = w.place("Guests", 8);
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", phone(TARA_PHONE), "hi", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == TARA_PHONE && r.state == RequestState::Waiting).unwrap().id;
    let tara: ContactId = made(&w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(guests)),
            name: Some("Tara".into()),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    let me = w.member();
    w.ok(me.clone(), Command::WikiWrite(WikiWrite { contact: Some(tara.clone()), slug: "home".into(), title: Some("Tara's home".into()), summary: Some("Where Tara lives".into()), body: "Lives in Dubai Marina.".into(), ..Default::default() }));
    w.ok(me, Command::WikiPin(WikiPin { project: None, contact: Some(tara.clone()), slug: "home".into(), pinned: true }));
    let assistant = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant");
    (assistant, tara)
}

fn contact_page(w: &World, contact: &ContactId, slug: &str) -> WikiPage {
    w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.contact.as_ref() == Some(contact) && p.slug == slug).expect("the page")
}

fn rewrite_contact_page(contact: &ContactId, body: &str) -> Command {
    Command::WikiWrite(WikiWrite { contact: Some(contact.clone()), slug: "home".into(), body: body.into(), expected_version: Some(1), change_summary: "Moved house".into(), ..Default::default() })
}

/// #14404: the owner's assistant proposes a change to a pinned page of
/// Tara's wiki (its own ask, on its own thread); the member moves it into
/// a sealed project before the yes. Sealed in, it reaches no contact wiki
/// (`wiki::scope_to_write`), which `guard` alone does not check: the yes is
/// refused, nothing is written, and neither the note nor what it is told
/// names Tara or her page. Left where it was, the same yes writes it.
#[test]
fn a_contact_wiki_change_whose_asker_is_sealed_in_before_the_yes_is_not_written() {
    let dir = std::env::temp_dir().join(format!("pill-sealed-setting-assistant-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut s = walls_in(World::with(pill_record::SqliteStore::open(&path).unwrap()));
    let (assistant, tara) = assistant_with_tara(&mut s.w);
    let walled = ask(&mut s.w, &assistant, rewrite_contact_page(&tara, "Lives in Al Barsha."));
    assert_eq!(s.w.ask(&walled).thread.as_ref(), Some(&assistant), "the owner's side raises its own ask");
    let client = s.w.project("Client A");
    let vault = seal(&mut s.w, &[&client], "Clients");
    // Moved behind the wall as a record from before such a move was
    // refused (`#8067` P2-1) left it: the compartment opened on disk for
    // the move, then sealed again.
    let sealed_on_disk = |sealed: bool| {
        let raw = rusqlite::Connection::open(&path).unwrap();
        let changed = raw
            .execute("UPDATE r_compartment SET body = json_set(body, '$.sealed', json(?1)) WHERE id = ?2", rusqlite::params![sealed.to_string(), vault.as_str()])
            .unwrap();
        assert_eq!(changed, 1, "{vault} rewritten");
    };
    sealed_on_disk(false);
    s.w.ok(s.w.member(), Command::ThreadMove(ThreadMove { thread: assistant.clone(), project: Some(client.clone()) }));
    sealed_on_disk(true);
    let (note, told) = refused_on_yes(&mut s.w, &walled, &assistant, REFUSED_TOLD, "assistant sealed in");
    assert!(told.starts_with("Your change (`wiki.write`) was not made"), "{told}");
    let secrets = ["Tara".to_owned(), "Dubai Marina".to_owned(), "Al Barsha".to_owned(), tara.to_string(), "Clients".to_owned(), vault.to_string()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told, &secrets);
    let page = contact_page(&s.w, &tara, "home");
    assert_eq!((page.version, page.body.as_str()), (1, "Lives in Dubai Marina."), "nothing written");

    // Back on the open side, the same change is written on the yes.
    s.w.ok(s.w.member(), Command::ThreadMove(ThreadMove { thread: assistant.clone(), project: None }));
    let open = ask(&mut s.w, &assistant, rewrite_contact_page(&tara, "Lives in Al Barsha."));
    let yes = yes_to(&s.w, &open);
    let applied = s.w.ok(s.w.member(), yes);
    assert_eq!(events_of(&applied.events, EventKind::SettingChanged).len(), 1, "written on the yes");
    let page = contact_page(&s.w, &tara, "home");
    assert_eq!((page.version, page.body.as_str()), (2, "Lives in Al Barsha."));
}
