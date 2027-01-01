//! The hub's parity reads (`record.rows`, `entities.resolve`,
//! `lifecycle.preflight`, `channels.catalog`, `settings.list`) hold a
//! thread to the same walls the owner's assistant is held to
//! (`open_routine_on`, `open_contact_on`, `open_line_name_on`):
//!
//! - a contact kept for an open project and a sealed one is seen on neither
//!   side, and a contact that is seen is told only of the lines and places
//!   that reach the caller;
//! - a routine is held by the threads its last run went to and it was
//!   proposed in, by its line and contact when it is an assistant routine
//!   (none at all to the owner's assistant sealed in), and by the task and
//!   outcome its runs go to and the task its last run filed;
//! - a channel's or a place's reach names only what the caller sees;
//! - `channels.catalog` and `settings.list` name no line, nor the owner's
//!   assistant thread, the caller is not reached by.
//!
//! The member reads every row as the record keeps it.
//!
//! Rows the record's commands do not make in one step (a routine's last
//! run, a contact's handles on a sealed line) are written into the record's
//! file as an older hub or a later run would have left them.
//!
//! Run with `cargo test -p pill-hub --test walls sealed_reads_parity::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::registry::ReadWith;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::{ChannelAdd, PluginInstall, ThreadMove};
use pill_proto::{Actor, ChannelAddress, Command, Envelope, MemberId, PluginOffers, PluginPermissions, PluginSource, ProjectId, ThreadId, Workspace, WORKSPACE_KEY};
use pill_record::Stored;
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const SENDBLUE: &str = "dev.pill.sendblue";
const SIDE: &str = "dev.example.side";
/// The owner's line, reaching everywhere but a sealed compartment.
const LINE: &str = "imessage";
/// A line kept for the sealed project alone.
const SEALED_LINE: &str = "kestrel";
const MISSING_THREAD: &str = "thr_01M9A5T4XQ0S44Q5BAK8ENDVZC";
const MISSING_ITEM: &str = "itm_01M9A5T4XQ0S44Q5BAK8ENDVZC";
const MISSING_OUTCOME: &str = "out_01M9A5T4XQ0S44Q5BAK8ENDVZC";
const MISSING_CONTACT: &str = "ctc_01M9A5T4XQ0S44Q5BAK8ENDVZC";

/// An id of `prefix`'s kind, the `n`th made here.
fn id(prefix: &str, n: u32) -> String {
    format!("{prefix}01M9A5T4XQ0S44Q5BAK8E{n:05}")
}

fn plugin(id: &str, name: &str) -> PluginInstall {
    PluginInstall {
        id: id.into(),
        name: name.into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", id.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{id}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: pill_proto::Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    }
}

/// A sealed compartment's project beside an open one, with a thread of
/// each, a thread outside projects, and the owner's assistant on his line.
struct World {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    owner: MemberId,
    n: u32,
    /// An open project, and its thread.
    launch: String,
    eng: String,
    /// The sealed project, its compartment, and its thread.
    vault: String,
    sealed: String,
    audit: String,
    /// An open thread outside projects, and another routines turn in.
    home: String,
    errand: String,
    /// The owner's assistant thread.
    mine: String,
}

impl World {
    async fn new(name: &str) -> World {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
        member.harness("a-harness");
        let mut world = World {
            _scratch: scratch,
            hub,
            member,
            owner,
            n: 0,
            launch: String::new(),
            eng: String::new(),
            vault: String::new(),
            sealed: String::new(),
            audit: String::new(),
            home: String::new(),
            errand: String::new(),
            mine: String::new(),
        };
        world.apply(Actor::Hub, Command::HubPluginBuiltIn(plugin(SENDBLUE, "iMessage"))).await;
        world.apply(Actor::Hub, Command::HubPluginBuiltIn(plugin(SIDE, "Side"))).await;
        let me = world.me();
        let line = ChannelAdd { name: LINE.into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }), ..ChannelAdd::default() };
        world.apply(me.clone(), Command::ChannelAdd(line)).await;
        world.apply(me, Command::ChannelAdd(ChannelAdd { name: SEALED_LINE.into(), plugin: Some(SIDE.into()), ..ChannelAdd::default() })).await;
        world.mine = world.hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap().to_string();

        let m = &mut world.member;
        world.launch = m.created("project.create", json!({ "name": "Launch" }));
        world.vault = m.created("project.create", json!({ "name": "Vault" }));
        world.sealed = m.created("compartment.create", json!({ "name": "Sealed", "sealed": true }));
        m.done("project.set_compartment", json!({ "project": world.vault, "compartment": world.sealed }));
        world.eng = m.created("thread.create", json!({ "project": world.launch, "title": "Gateway work" }));
        world.audit = m.created("thread.create", json!({ "project": world.vault, "title": "Audit" }));
        world.home = m.created("thread.create", json!({ "title": "Morning things", "harness": "a-harness" }));
        world.errand = m.created("thread.create", json!({ "title": "Errands", "harness": "a-harness" }));
        let vault = world.vault.clone();
        world.change::<pill_proto::Channel>(SEALED_LINE, move |line| line.reach = only(&[vault.as_str()])).await;
        world
    }

    fn me(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    async fn apply(&mut self, actor: Actor, command: Command) -> pill_proto::Applied {
        self.n += 1;
        let at = format!("c{}", self.n);
        self.hub.record.apply(Envelope::new(at.clone(), actor, command)).await.unwrap_or_else(|why| panic!("{at} was refused: {why:?}"))
    }

    /// A row as the record keeps it.
    async fn get<T: Stored + Send + 'static>(&self, key: &str) -> T {
        let key = key.to_owned();
        let found = self.hub.record.read(move |store| store.find::<T>(&key)).await.unwrap();
        found.unwrap_or_else(|| panic!("no {} row", T::KIND.as_str()))
    }

    /// Writes a row into the record's file as it is given, there or not.
    fn put<T: Stored>(&self, row: &T) {
        let raw = rusqlite::Connection::open(self.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        let sql = format!(
            "INSERT INTO r_{} (id, rev, created_rev, gone, body) VALUES (?1, 1, 1, 0, ?2) ON CONFLICT(id) DO UPDATE SET body = excluded.body, gone = 0",
            T::KIND.as_str()
        );
        raw.execute(&sql, rusqlite::params![row.key(), serde_json::to_string(row).unwrap()]).unwrap();
    }

    /// A row changed in the record's file.
    async fn change<T: Stored + Send + 'static>(&self, key: &str, change: impl FnOnce(&mut T)) {
        let mut row = self.get::<T>(key).await;
        change(&mut row);
        self.put(&row);
    }

    async fn read(&self, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
        let with = ReadWith { now: T0 + 60_000, transcripts: Some(&self.hub.transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        pill_hub::reads::read(&self.hub.record, &with, actor, name, args).await
    }

    /// One row of a collection by its id (a channel by its name), as
    /// `actor` is given it: none when it is not seen.
    async fn row(&self, actor: &Actor, collection: &str, key: &str) -> Option<Value> {
        let answer = self.read(actor, "record.rows", json!({ "collection": collection, "id": key, "view": "full" })).await.unwrap_or_else(|why| panic!("{collection} {key}: {why}"));
        let rows = answer["rows"].as_array().unwrap_or_else(|| panic!("no rows: {answer}"));
        assert!(rows.len() <= 1, "{answer}");
        rows.first().cloned()
    }

    /// Whether `entities.resolve` gives `actor` the id.
    async fn resolves(&self, actor: &Actor, key: &str) -> bool {
        let answer = self.read(actor, "entities.resolve", json!({ "ids": [key] })).await.unwrap();
        answer["entities"].get(key).is_some()
    }

    /// The routines removing `thread` would stop, as `actor` is told them.
    async fn stops(&self, actor: &Actor, thread: &str) -> Vec<String> {
        let asked = json!({ "action": "remove", "target": { "kind": "thread", "thread": thread } });
        let stops = self.read(actor, "lifecycle.preflight", asked).await.unwrap_or_else(|why| panic!("preflight on {thread}: {why}"));
        stops["routines"].as_array().unwrap_or_else(|| panic!("{stops}")).iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect()
    }

    /// A routine like `template`, under a new id, changed by `change`.
    fn routine(&mut self, template: &pill_proto::Routine, name: &str, change: impl FnOnce(&mut pill_proto::Routine)) -> String {
        self.n += 1;
        let mut routine = template.clone();
        routine.id = id("rtn_", self.n).parse().unwrap();
        routine.name = name.into();
        routine.state = pill_proto::RoutineState::On;
        change(&mut routine);
        self.put(&routine);
        routine.id.to_string()
    }

    /// A routine of the workspace's that turns in nothing named, made by the
    /// member, to make others like it.
    async fn template(&mut self) -> pill_proto::Routine {
        let made = self.member.created(
            "routine.create",
            json!({ "scope": { "kind": "workspace" }, "name": "Template", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look around" } }),
        );
        self.get::<pill_proto::Routine>(&made).await
    }
}

fn thread(id: &str) -> Actor {
    Actor::Thread { thread: ThreadId::parse(id).unwrap() }
}

fn project(id: &str) -> ProjectId {
    ProjectId::parse(id).unwrap()
}

/// A reach of these projects alone.
fn only(projects: &[&str]) -> pill_proto::Reach {
    pill_proto::Reach { projects: pill_proto::ProjectReach::Only { projects: projects.iter().map(|p| project(p)).collect() }, ..pill_proto::Reach::nowhere() }
}

/// Where a routine's runs go, and the thread it always turns in.
fn turning(routine: &mut pill_proto::Routine, in_thread: Option<&str>, target: pill_proto::RoutineTarget) {
    match &mut routine.does {
        pill_proto::RoutineDoes::Turn { thread, to, .. } => {
            *thread = in_thread.map(|t| ThreadId::parse(t).unwrap());
            *to = target;
        }
        other => panic!("not a turn: {other:?}"),
    }
}

fn channels_of(row: &Value, key: &str) -> Vec<String> {
    row[key].as_array().into_iter().flatten().filter_map(|entry| entry["channel"].as_str().map(str::to_owned)).collect()
}

fn address(channel: &str, at: &str) -> pill_proto::Address {
    pill_proto::Address { channel: channel.into(), address: at.into(), kind: Some("phone".into()) }
}

/// A place reaching `reach`, as the record keeps one.
fn place(id: &str, name: &str, reach: &pill_proto::Reach) -> pill_proto::Place {
    serde_json::from_value(json!({
        "id": id,
        "name": name,
        "where": "away",
        "at_once": 1,
        "when_full": { "then": "queue" },
        "state": "on",
        "reach": reach,
        "rev": 1,
        "created_rev": 1,
    }))
    .unwrap()
}

/// A pre-approval on `line`, waiting.
fn preapproval(id: &str, line: &str, runs_at: &str) -> pill_proto::assistant::Preapproval {
    serde_json::from_value(json!({
        "id": id,
        "line": line,
        "tier": "trusted",
        "caps": pill_proto::assistant::Capabilities::default(),
        "runs_at": format!("place:{runs_at}"),
        "state": "waiting",
        "at": T0,
        "rev": 1,
        "created_rev": 1,
    }))
    .unwrap()
}

// --- R2: contacts ---------------------------------------------------------

/// A contact is seen only where every project it is kept for is: one kept
/// for an open project and a sealed one is seen on neither side, one kept
/// for no project only outside every sealed compartment. The member sees
/// every one, as the record keeps it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contact_is_seen_only_where_every_project_it_is_kept_for_is() {
    let mut w = World::new("sealed-reads-contacts").await;
    let m = &mut w.member;
    let open = m.created("contact.add", json!({ "name": "A supplier", "projects": [w.launch] }));
    let sealed = m.created("contact.add", json!({ "name": "Their buyer", "projects": [w.vault] }));
    let mixed = m.created("contact.add", json!({ "name": "Works both sides", "projects": [w.launch, w.vault] }));
    let personal = m.created("contact.add", json!({ "name": "A friend", "projects": [] }));
    let me = w.me();
    let (eng, home, audit) = (thread(&w.eng), thread(&w.home), thread(&w.audit));

    for caller in [&eng, &home] {
        assert!(w.row(caller, "contacts", &open).await.is_some(), "an open contact is seen from open work");
        assert!(w.row(caller, "contacts", &sealed).await.is_none(), "a sealed contact leaked");
    }
    // Mixed: neither side, and never trimmed to the side the caller sees.
    for caller in [&eng, &home, &audit] {
        assert!(w.row(caller, "contacts", &mixed).await.is_none(), "a contact kept for both sides of a wall was seen");
    }
    assert!(w.row(&audit, "contacts", &sealed).await.is_some(), "the sealed project's own contact");
    assert!(w.row(&audit, "contacts", &open).await.is_none());
    // Kept for no project: the workspace's, never a sealed thread's.
    assert!(w.row(&home, "contacts", &personal).await.is_some());
    assert!(w.row(&eng, "contacts", &personal).await.is_some());
    assert!(w.row(&audit, "contacts", &personal).await.is_none(), "a personal contact was seen from inside the compartment");

    // The member: every one, with every project it is kept for.
    let whole = w.row(&me, "contacts", &mixed).await.expect("the member sees the mixed contact");
    assert_eq!(whole["projects"], json!([w.launch, w.vault]), "{whole}");
    for contact in [&open, &sealed, &personal] {
        assert!(w.row(&me, "contacts", contact).await.is_some());
    }
}

/// A contact that is seen is told only of the handles, a group's people,
/// its own ways on a line and its linked agent's handles on lines that
/// reach the caller; of the place it is kept at and where its assistant
/// runs only where that place reaches it; and of the pre-approval it was
/// approved by only where that line does. An entry list left empty is not
/// named at all. The member sees the contact whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_seen_contact_names_no_sealed_line_or_place() {
    let mut w = World::new("sealed-reads-contact-scrub").await;
    let vault = w.vault.clone();
    let open_place = id("plc_", 900);
    let sealed_place = id("plc_", 901);
    w.put(&place(&open_place, "Shared box", &pill_proto::Reach::everywhere()));
    w.put(&place(&sealed_place, "Vault box", &only(&[vault.as_str()])));
    let sealed_pre = id("apv_", 902);
    let open_pre = id("apv_", 903);
    w.put(&preapproval(&sealed_pre, SEALED_LINE, &sealed_place));
    w.put(&preapproval(&open_pre, LINE, &open_place));

    let launch = w.launch.clone();
    let m = &mut w.member;
    let both = m.created("contact.add", json!({ "name": "On both lines", "projects": [launch] }));
    let only_sealed = m.created("contact.add", json!({ "name": "Groups on the side line", "projects": [launch] }));
    let kept = m.created("contact.add", json!({ "name": "All open", "projects": [launch] }));
    let (sp, op, spre, opre) = (sealed_place.clone(), open_place.clone(), sealed_pre.clone(), open_pre.clone());
    w.change::<pill_proto::Contact>(&both, move |c| {
        c.addresses = vec![address(LINE, "+15550111"), address(SEALED_LINE, "+15550112")];
        c.place = Some(sp.parse().unwrap());
        c.access = Some(pill_proto::assistant::ContactAccess {
            tier: pill_proto::assistant::Tier::Trusted,
            runs_at: Some(pill_proto::assistant::RunsAt::Place(sp.parse().unwrap())),
            agent: Some(pill_proto::assistant::LinkedAgent { addresses: vec![address(LINE, "+15550113"), address(SEALED_LINE, "+15550114")], note: None }),
            preapproval: Some(spre.parse().unwrap()),
            ..Default::default()
        });
        c.channels = vec![pill_proto::ContactChannel { channel: LINE.into(), style: None, voice: None, ..Default::default() }, pill_proto::ContactChannel { channel: SEALED_LINE.into(), style: None, voice: None, ..Default::default() }];
        c.members = vec![
            pill_proto::GroupMember { channel: LINE.into(), address: "+15550115".into(), kind: Some("phone".into()), name: None, seen_name: None },
            pill_proto::GroupMember { channel: SEALED_LINE.into(), address: "+15550116".into(), kind: Some("phone".into()), name: None, seen_name: None },
        ];
    })
    .await;
    // Its people and ways only on the sealed line: left out whole.
    w.change::<pill_proto::Contact>(&only_sealed, |c| {
        c.addresses = vec![address(LINE, "+15550121")];
        c.channels = vec![pill_proto::ContactChannel { channel: SEALED_LINE.into(), style: None, voice: None, ..Default::default() }];
        c.members = vec![pill_proto::GroupMember { channel: SEALED_LINE.into(), address: "+15550122".into(), kind: None, name: None, seen_name: None }];
    })
    .await;
    // Everything on open lines and places: told whole.
    w.change::<pill_proto::Contact>(&kept, move |c| {
        c.addresses = vec![address(LINE, "+15550131")];
        c.place = Some(op.parse().unwrap());
        c.access = Some(pill_proto::assistant::ContactAccess {
            tier: pill_proto::assistant::Tier::Trusted,
            runs_at: Some(pill_proto::assistant::RunsAt::Place(op.parse().unwrap())),
            preapproval: Some(opre.parse().unwrap()),
            ..Default::default()
        });
    })
    .await;

    let eng = thread(&w.eng);
    let told = w.row(&eng, "contacts", &both).await.expect("an open project's contact is seen from it");
    let said = told.to_string();
    for hidden in [SEALED_LINE, "+15550112", "+15550114", "+15550116", sealed_place.as_str(), sealed_pre.as_str()] {
        assert!(!said.contains(hidden), "{hidden} leaked: {told}");
    }
    assert_eq!(channels_of(&told, "addresses"), [LINE], "{told}");
    assert_eq!(channels_of(&told, "members"), [LINE], "{told}");
    assert_eq!(channels_of(&told, "channels"), [LINE], "{told}");
    assert!(told.get("place").is_none_or(Value::is_null), "{told}");
    assert!(told["access"].get("runs_at").is_none(), "{told}");
    assert!(told["access"].get("preapproval").is_none(), "{told}");
    assert_eq!(channels_of(&told["access"]["agent"], "addresses"), [LINE], "{told}");
    assert_eq!(told["access"]["tier"], "trusted", "{told}");

    let told = w.row(&eng, "contacts", &only_sealed).await.expect("seen");
    assert!(told.get("members").is_none() && told.get("channels").is_none(), "an emptied list is named: {told}");
    assert!(!told.to_string().contains(SEALED_LINE), "{told}");

    let told = w.row(&eng, "contacts", &kept).await.expect("seen");
    assert_eq!(told["place"], open_place.as_str(), "{told}");
    assert_eq!(told["access"]["runs_at"], format!("place:{open_place}"), "{told}");
    assert_eq!(told["access"]["preapproval"], open_pre.as_str(), "{told}");

    // The member: the contact whole.
    let me = w.me();
    let whole = w.row(&me, "contacts", &both).await.unwrap();
    assert_eq!(channels_of(&whole, "addresses"), [LINE, SEALED_LINE], "{whole}");
    assert_eq!(channels_of(&whole, "members"), [LINE, SEALED_LINE], "{whole}");
    assert_eq!(channels_of(&whole, "channels"), [LINE, SEALED_LINE], "{whole}");
    assert_eq!(whole["place"], sealed_place.as_str(), "{whole}");
    assert_eq!(whole["access"]["runs_at"], format!("place:{sealed_place}"), "{whole}");
    assert_eq!(whole["access"]["preapproval"], sealed_pre.as_str(), "{whole}");
    assert_eq!(channels_of(&whole["access"]["agent"], "addresses"), [LINE, SEALED_LINE], "{whole}");
}

// --- R1: routines -----------------------------------------------------------

/// A routine whose last run went to, or that was proposed in, a thread the
/// caller does not see is held from it, in its rows, its chips and what
/// removing a thread would stop; one whose thread is gone is not. And a
/// routine is held by the task its runs go to, the outcome they are filed
/// under and the task its last run filed, where each is there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routine_is_held_by_every_thread_and_task_it_names() {
    let mut w = World::new("sealed-reads-routines").await;
    let template = w.template().await;
    let (launch, vault, eng, audit, errand) = (w.launch.clone(), w.vault.clone(), w.eng.clone(), w.audit.clone(), w.errand.clone());
    let m = &mut w.member;
    let open_item = m.done("item.file", json!({ "project": launch, "title": "Open work" }))["output"]["item"].as_str().unwrap().to_owned();
    let sealed_item = m.done("item.file", json!({ "project": vault, "title": "Sealed work" }))["output"]["item"].as_str().unwrap().to_owned();
    // An open project's task owed by the sealed project's thread.
    let owed_item = m.done("item.file", json!({ "project": launch, "title": "Owed across the wall" }))["output"]["item"].as_str().unwrap().to_owned();
    let open_outcome = m.created("outcome.create", json!({ "project": launch, "title": "Quotes" }));
    let sealed_outcome = m.created("outcome.create", json!({ "project": vault, "title": "Numbers" }));
    let owner = audit.clone();
    w.change::<pill_proto::Item>(&owed_item, move |item| item.thread = Some(ThreadId::parse(&owner).unwrap())).await;

    let tid = |t: &str| Some(ThreadId::parse(t).unwrap());
    let iid = |i: &str| pill_proto::ItemId::parse(i).unwrap();
    let oid = |o: &str| Some(pill_proto::OutcomeId::parse(o).unwrap());
    use pill_proto::RoutineTarget as To;

    // Held: by a thread it names in passing, and by what its runs go to.
    let mut held = Vec::new();
    let mut seen = Vec::new();
    let mut stopped_held = Vec::new();
    let mut stopped_seen = Vec::new();
    let a = audit.clone();
    stopped_held.push(w.routine(&template, "Last ran in the vault", |r| {
        turning(r, Some(&errand), To::NewThread);
        r.last_thread = tid(&a);
    }));
    stopped_held.push(w.routine(&template, "Proposed in the vault", |r| {
        turning(r, Some(&errand), To::NewThread);
        r.proposed_in = tid(&a);
    }));
    stopped_seen.push(w.routine(&template, "Last ran in open work", |r| {
        turning(r, Some(&errand), To::NewThread);
        r.last_thread = tid(&eng);
        r.proposed_in = tid(&eng);
    }));
    stopped_seen.push(w.routine(&template, "Last ran in a thread that is gone", |r| {
        turning(r, Some(&errand), To::NewThread);
        r.last_thread = tid(MISSING_THREAD);
        r.proposed_in = tid(MISSING_THREAD);
    }));
    held.push(w.routine(&template, "Reopens the vault's task", |r| turning(r, None, To::Task { item: iid(&sealed_item) })));
    held.push(w.routine(&template, "Reopens a task owed by the vault", |r| turning(r, None, To::Task { item: iid(&owed_item) })));
    held.push(w.routine(&template, "Files under the vault", |r| turning(r, None, To::NewTask { outcome: oid(&sealed_outcome) })));
    held.push(w.routine(&template, "Files the same task under the vault", |r| turning(r, None, To::SameTask { outcome: oid(&sealed_outcome) })));
    held.push(w.routine(&template, "Last filed the vault's task", |r| r.last_item = Some(iid(&sealed_item))));
    held.push(w.routine(&template, "Last filed a task owed by the vault", |r| r.last_item = Some(iid(&owed_item))));
    seen.push(w.routine(&template, "Reopens open work", |r| turning(r, None, To::Task { item: iid(&open_item) })));
    seen.push(w.routine(&template, "Files under open work", |r| turning(r, None, To::NewTask { outcome: oid(&open_outcome) })));
    seen.push(w.routine(&template, "Files the same open task", |r| turning(r, None, To::SameTask { outcome: oid(&open_outcome) })));
    seen.push(w.routine(&template, "Last filed open work", |r| r.last_item = Some(iid(&open_item))));
    seen.push(w.routine(&template, "Reopens a task that is gone", |r| {
        turning(r, None, To::Task { item: iid(MISSING_ITEM) });
        r.last_item = Some(iid(MISSING_ITEM));
    }));
    seen.push(w.routine(&template, "Files under an outcome that is gone", |r| turning(r, None, To::NewTask { outcome: oid(MISSING_OUTCOME) })));

    let home = thread(&w.home);
    for routine in stopped_held.iter().chain(&held) {
        assert!(w.row(&home, "routines", routine).await.is_none(), "{routine} was seen in record.rows");
        assert!(!w.resolves(&home, routine).await, "{routine} was resolved");
    }
    for routine in stopped_seen.iter().chain(&seen) {
        assert!(w.row(&home, "routines", routine).await.is_some(), "{routine} was held in record.rows");
        assert!(w.resolves(&home, routine).await, "{routine} was held from entities.resolve");
    }
    let mut stops = w.stops(&home, &w.errand).await;
    stops.sort();
    let mut want = stopped_seen.clone();
    want.sort();
    assert_eq!(stops, want, "what removing the errand thread stops");

    // The member: every one.
    let me = w.me();
    for routine in stopped_held.iter().chain(&held).chain(&stopped_seen).chain(&seen) {
        assert!(w.row(&me, "routines", routine).await.is_some(), "{routine}");
        assert!(w.resolves(&me, routine).await, "{routine}");
    }
    assert_eq!(w.stops(&me, &w.errand).await.len(), stopped_held.len() + stopped_seen.len());
}

/// An assistant routine is read only by the owner's own, and only on a
/// line that reaches it and of a contact it reaches: one on a sealed line
/// or a line that is gone, or of a contact kept for the sealed project (or
/// for both sides), or one that is gone, is held from his assistant in
/// its rows, its chips and what removing a thread would stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_assistant_routine_is_held_by_its_line_and_contact() {
    let mut w = World::new("sealed-reads-assistant-routines").await;
    let template = w.template().await;
    let (launch, vault, errand) = (w.launch.clone(), w.vault.clone(), w.errand.clone());
    let m = &mut w.member;
    let open_contact = m.created("contact.add", json!({ "name": "A supplier", "projects": [launch] }));
    let sealed_contact = m.created("contact.add", json!({ "name": "Their buyer", "projects": [vault] }));
    let mixed_contact = m.created("contact.add", json!({ "name": "Works both sides", "projects": [launch, vault] }));
    let owned = |contact: Option<&str>, line: Option<&str>| pill_proto::assistant::RoutineOwner { contact: contact.map(|c| c.parse().unwrap()), line: line.map(str::to_owned) };

    let mut held = Vec::new();
    let mut seen = Vec::new();
    for (name, owner) in [
        ("On the sealed line", owned(None, Some(SEALED_LINE))),
        ("On a line that is gone", owned(None, Some("telegram"))),
        ("Of the vault's contact", owned(Some(sealed_contact.as_str()), Some(LINE))),
        ("Of a contact on both sides", owned(Some(mixed_contact.as_str()), None)),
        ("Of a contact that is gone", owned(Some(MISSING_CONTACT), None)),
    ] {
        held.push(w.routine(&template, name, |r| {
            turning(r, Some(&errand), pill_proto::RoutineTarget::NewThread);
            r.assistant = Some(owner);
        }));
    }
    // A line named with space around it is the line, as the record reads it.
    let spaced = format!(" {LINE} ");
    for (name, owner) in [("On his line", owned(None, Some(LINE))), ("Of an open contact", owned(Some(open_contact.as_str()), Some(spaced.as_str())))] {
        seen.push(w.routine(&template, name, |r| {
            turning(r, Some(&errand), pill_proto::RoutineTarget::NewThread);
            r.assistant = Some(owner);
        }));
    }

    let mine = thread(&w.mine);
    for routine in &held {
        assert!(w.row(&mine, "routines", routine).await.is_none(), "{routine} was seen in record.rows");
        assert!(!w.resolves(&mine, routine).await, "{routine} was resolved");
    }
    for routine in &seen {
        assert!(w.row(&mine, "routines", routine).await.is_some(), "{routine} was held in record.rows");
        assert!(w.resolves(&mine, routine).await, "{routine} was held from entities.resolve");
    }
    let mut stops = w.stops(&mine, &w.errand).await;
    stops.sort();
    let mut want = seen.clone();
    want.sort();
    assert_eq!(stops, want, "what removing the errand thread stops, to his assistant");

    // A thread of work reads no assistant routine at all.
    let home = thread(&w.home);
    for routine in held.iter().chain(&seen) {
        assert!(w.row(&home, "routines", routine).await.is_none(), "{routine}");
    }
    // The member: every one.
    let me = w.me();
    for routine in held.iter().chain(&seen) {
        assert!(w.row(&me, "routines", routine).await.is_some(), "{routine}");
        assert!(w.resolves(&me, routine).await, "{routine}");
    }
}

/// The owner's assistant thread moved into the sealed project reads none
/// of the assistant's routines, not even one of that project's, as
/// `Asker::SealedOwner` reads nothing; a routine of the project that is no
/// assistant's it still sees.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_assistant_sealed_in_reads_no_assistant_routine() {
    let mut w = World::new("sealed-reads-sealed-owner").await;
    let template = w.template().await;
    let (vault, audit) = (w.vault.clone(), w.audit.clone());
    let scoped = |r: &mut pill_proto::Routine| r.scope = pill_proto::Scope::Project { project: project(&vault) };
    let theirs = w.routine(&template, "The vault's own", |r| {
        scoped(r);
        turning(r, Some(&audit), pill_proto::RoutineTarget::NewThread);
    });
    let assistants = w.routine(&template, "His, in the vault", |r| {
        scoped(r);
        turning(r, Some(&audit), pill_proto::RoutineTarget::NewThread);
        r.assistant = Some(pill_proto::assistant::RoutineOwner::default());
    });
    let me = w.me();
    let mine = ThreadId::parse(&w.mine).unwrap();
    // Moved behind the wall as a record from before such a move was
    // refused (`#8067` P2-1) left it: the compartment opened in the file for
    // the move, then sealed again.
    let sealed = w.sealed.clone();
    w.change::<pill_proto::Compartment>(&sealed, |c| c.sealed = false).await;
    w.apply(me.clone(), Command::ThreadMove(ThreadMove { thread: mine.clone(), project: Some(project(&vault)) })).await;
    w.change::<pill_proto::Compartment>(&sealed, |c| c.sealed = true).await;

    let sealed_in = thread(&w.mine);
    assert!(w.row(&sealed_in, "routines", &theirs).await.is_some(), "the premise: it sees the vault's routines");
    assert!(w.row(&sealed_in, "routines", &assistants).await.is_none(), "his assistant sealed in read an assistant routine");
    assert!(!w.resolves(&sealed_in, &assistants).await, "his assistant sealed in resolved an assistant routine");
    assert_eq!(w.stops(&sealed_in, &audit).await, vec![theirs.clone()], "what removing the vault's thread stops");
    assert!(w.row(&me, "routines", &assistants).await.is_some());
    let mut both = w.stops(&me, &audit).await;
    both.sort();
    let mut want = vec![theirs, assistants];
    want.sort();
    assert_eq!(both, want);
}

// --- R3: channels, places, the catalog and the settings ---------------------

/// A line or a place shared across a wall is seen where it reaches the
/// caller, its reach naming none of the projects, compartments, threads or
/// lines past the wall, and a line the place that runs it only where that
/// place reaches the caller. The member reads them as the record keeps
/// them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_reach_names_nothing_past_the_wall() {
    let mut w = World::new("sealed-reads-reach").await;
    let (launch, vault, sealed, eng, audit) = (w.launch.clone(), w.vault.clone(), w.sealed.clone(), w.eng.clone(), w.audit.clone());
    let sealed_place = id("plc_", 910);
    w.put(&place(&sealed_place, "Vault box", &only(&[vault.as_str()])));
    let shared_place = id("plc_", 911);
    w.put(&place(&shared_place, "Shared box", &pill_proto::Reach { except: vec![project(&vault)], lines: vec![SEALED_LINE.into(), LINE.into()], ..only(&[launch.as_str(), vault.as_str()]) }));
    for name in ["shared-except", "shared-only", "shared-threads"] {
        w.member.done("channel.add", json!({ "name": name, "kind": "example" }));
    }
    let v = vault.clone();
    w.change::<pill_proto::Channel>("shared-except", move |c| c.reach = pill_proto::Reach { except: vec![project(&v)], ..pill_proto::Reach::everywhere() }).await;
    let (sp, l, v) = (sealed_place.clone(), launch.clone(), vault.clone());
    w.change::<pill_proto::Channel>("shared-only", move |c| {
        c.reach = pill_proto::Reach { lines: vec![SEALED_LINE.into(), LINE.into()], ..only(&[l.as_str(), v.as_str()]) };
        c.place = Some(sp.parse().unwrap());
    })
    .await;
    let (e, a, s) = (eng.clone(), audit.clone(), sealed.clone());
    w.change::<pill_proto::Channel>("shared-threads", move |c| {
        c.reach = pill_proto::Reach {
            projects: pill_proto::ProjectReach::Compartments { compartments: vec![s.parse().unwrap()] },
            threads: pill_proto::ThreadReach::Only { threads: vec![ThreadId::parse(&e).unwrap(), ThreadId::parse(&a).unwrap()] },
            ..pill_proto::Reach::nowhere()
        };
    })
    .await;

    let open = thread(&eng);
    let past_the_wall = [vault.as_str(), sealed.as_str(), audit.as_str(), SEALED_LINE, sealed_place.as_str()];
    for (collection, key) in [("channels", "shared-except"), ("channels", "shared-only"), ("channels", "shared-threads"), ("places", shared_place.as_str())] {
        let told = w.row(&open, collection, key).await.unwrap_or_else(|| panic!("{key} reaches the open thread"));
        let said = told.to_string();
        for hidden in past_the_wall {
            assert!(!said.contains(hidden), "{key} named {hidden}: {told}");
        }
    }
    let told = w.row(&open, "channels", "shared-only").await.unwrap();
    assert_eq!(told["reach"]["projects"]["projects"], json!([w.launch]), "{told}");
    assert_eq!(told["reach"]["lines"], json!([LINE]), "{told}");
    assert!(told.get("place").is_none(), "{told}");
    let told = w.row(&open, "channels", "shared-threads").await.unwrap();
    assert_eq!(told["reach"]["threads"]["threads"], json!([eng]), "{told}");
    assert_eq!(told["reach"]["projects"]["compartments"], json!([]), "{told}");
    assert!(w.row(&open, "places", &sealed_place).await.is_none(), "the vault's place was seen");

    // Inside: the sealed place, whole.
    let inside = thread(&audit);
    let told = w.row(&inside, "places", &sealed_place).await.expect("the vault's own place");
    assert_eq!(told["reach"]["projects"]["projects"], json!([vault]), "{told}");

    // The member: as the record keeps them.
    let me = w.me();
    let whole = w.row(&me, "channels", "shared-only").await.unwrap();
    assert_eq!(whole["reach"]["projects"]["projects"], json!([w.launch, vault]), "{whole}");
    assert_eq!(whole["reach"]["lines"], json!([SEALED_LINE, LINE]), "{whole}");
    assert_eq!(whole["place"], sealed_place.as_str(), "{whole}");
    let whole = w.row(&me, "channels", "shared-except").await.unwrap();
    assert_eq!(whole["reach"]["except"], json!([vault]), "{whole}");
    let whole = w.row(&me, "channels", "shared-threads").await.unwrap();
    assert_eq!(whole["reach"]["threads"]["threads"], json!([eng, audit]), "{whole}");
    let whole = w.row(&me, "places", &shared_place).await.unwrap();
    assert_eq!(whole["reach"]["except"], json!([vault]), "{whole}");
}

/// `channels.catalog` names a line only to a thread it reaches: never the
/// sealed compartment's line to open work, under its plugin or apart; its
/// own work and the member read it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_channel_catalog_names_only_lines_that_reach_the_caller() {
    let w = World::new("sealed-reads-catalog").await;
    let named = |catalog: &Value| -> (Vec<String>, Vec<String>) {
        let listed = catalog["channels"].as_array().unwrap_or_else(|| panic!("{catalog}")).iter().map(|c| c["channel"].as_str().unwrap().to_owned()).collect();
        let under = catalog["plugins"].as_array().unwrap_or_else(|| panic!("{catalog}")).iter().flat_map(|p| p["channels"].as_array().cloned().unwrap_or_default()).filter_map(|c| c.as_str().map(str::to_owned)).collect();
        (listed, under)
    };
    for caller in [&w.eng, &w.home] {
        let catalog = w.read(&thread(caller), "channels.catalog", json!({})).await.unwrap();
        let (listed, under) = named(&catalog);
        assert!(listed.contains(&LINE.to_owned()) && under.contains(&LINE.to_owned()), "{catalog}");
        assert!(!listed.contains(&SEALED_LINE.to_owned()) && !under.contains(&SEALED_LINE.to_owned()), "the sealed line was named: {catalog}");
    }
    let catalog = w.read(&thread(&w.audit), "channels.catalog", json!({})).await.unwrap();
    let (listed, under) = named(&catalog);
    assert!(listed.contains(&SEALED_LINE.to_owned()) && under.contains(&SEALED_LINE.to_owned()), "its own line: {catalog}");
    let catalog = w.read(&w.me(), "channels.catalog", json!({})).await.unwrap();
    let (listed, under) = named(&catalog);
    for line in [LINE, SEALED_LINE] {
        assert!(listed.contains(&line.to_owned()) && under.contains(&line.to_owned()), "{line}: {catalog}");
    }
}

/// A plugin installed by hand and folded into a newer one of the same name
/// names, under `folded_plugins`, only the lines that reach the caller: a
/// sealed compartment's line on it is not named to a thread outside.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_channel_catalog_names_only_folded_plugin_lines_that_reach_the_caller() {
    let mut w = World::new("sealed-reads-catalog-folded").await;
    let by_hand = |id: &str| PluginInstall { source: PluginSource::File { path: format!("/opt/{id}") }, ..plugin(id, "Kite") };
    let me = w.me();
    w.apply(me.clone(), Command::PluginInstall(by_hand("dev.example.kite.old"))).await;
    w.apply(me.clone(), Command::PluginInstall(by_hand("dev.example.kite"))).await;
    w.apply(me, Command::ChannelAdd(ChannelAdd { name: "kite-vault".into(), plugin: Some("dev.example.kite.old".into()), ..ChannelAdd::default() })).await;
    let vault = w.vault.clone();
    w.change::<pill_proto::Channel>("kite-vault", move |line| line.reach = only(&[vault.as_str()])).await;
    let folded = |catalog: &Value| -> Value {
        let kite = catalog["plugins"].as_array().unwrap_or_else(|| panic!("{catalog}")).iter().find(|p| p["id"] == "dev.example.kite").cloned().unwrap_or_else(|| panic!("the newer Kite is offered: {catalog}"));
        kite["folded_plugins"].clone()
    };
    for caller in [thread(&w.eng), thread(&w.home)] {
        let catalog = w.read(&caller, "channels.catalog", json!({})).await.unwrap();
        assert_eq!(folded(&catalog), json!([{ "id": "dev.example.kite.old", "name": "Kite", "version": "1.0.0", "channels": [] }]), "the sealed line was named: {catalog}");
        assert!(!catalog.to_string().contains("kite-vault"), "{catalog}");
    }
    for caller in [thread(&w.audit), w.me()] {
        let catalog = w.read(&caller, "channels.catalog", json!({})).await.unwrap();
        assert_eq!(folded(&catalog)[0]["channels"], json!(["kite-vault"]), "{catalog}");
    }
    // What pill.dev ships is never listed as folded.
    let catalog = w.read(&w.me(), "channels.catalog", json!({})).await.unwrap();
    for entry in catalog["plugins"].as_array().unwrap() {
        assert!(entry["folded_plugins"].as_array().is_some_and(|all| all.iter().all(|p| p["id"] != SENDBLUE && p["id"] != SIDE)), "{entry}");
    }
}

/// `settings.list` tells a thread the owner's line for escalations only
/// where that line reaches it, and names his assistant thread only where
/// it sees it; the member reads both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_name_no_unseen_owner_line_or_assistant_thread() {
    let w = World::new("sealed-reads-settings").await;
    w.change::<Workspace>(WORKSPACE_KEY, |ws| ws.assistant.unknown.owner_line = Some(SEALED_LINE.into())).await;
    for caller in [&w.eng, &w.home] {
        let listed = w.read(&thread(caller), "settings.list", json!({})).await.unwrap();
        let workspace = &listed["workspace"];
        assert!(workspace["assistant"]["unknown"].get("owner_line").is_none(), "the sealed owner line was named: {workspace}");
        assert!(workspace.get("assistant_thread").is_none(), "the owner's assistant thread was named: {workspace}");
        assert!(!workspace.to_string().contains(&w.mine), "{workspace}");
    }
    let inside = w.read(&thread(&w.audit), "settings.list", json!({})).await.unwrap();
    assert_eq!(inside["workspace"]["assistant"]["unknown"]["owner_line"], SEALED_LINE, "the line kept for its own project: {inside}");
    let own = w.read(&thread(&w.mine), "settings.list", json!({})).await.unwrap();
    assert_eq!(own["workspace"]["assistant_thread"], w.mine.as_str(), "his assistant sees itself: {own}");
    let whole = w.read(&w.me(), "settings.list", json!({})).await.unwrap();
    assert_eq!(whole["workspace"]["assistant"]["unknown"]["owner_line"], SEALED_LINE, "{whole}");
    assert_eq!(whole["workspace"]["assistant_thread"], w.mine.as_str(), "{whole}");
}

// --- Follow-up (#12403): preflight, node tools, makers, unnotified ----------

/// `lifecycle.preflight` holds a routine by the task its runs go to, the
/// outcome they are filed under and the task its last run filed, as
/// `record.rows` and `entities.resolve` do (`sees_routine_in`): removing
/// a thread a routine turns in, or archiving the project it is kept in,
/// never tells an open thread of one whose work sits past a wall. One
/// whose task or outcome is gone is still told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_preflight_holds_a_routine_by_what_its_runs_go_to() {
    let mut w = World::new("sealed-reads-preflight-targets").await;
    let template = w.template().await;
    let (launch, vault, audit, errand) = (w.launch.clone(), w.vault.clone(), w.audit.clone(), w.errand.clone());
    let m = &mut w.member;
    let open_item = m.done("item.file", json!({ "project": launch, "title": "Open work" }))["output"]["item"].as_str().unwrap().to_owned();
    let sealed_item = m.done("item.file", json!({ "project": vault, "title": "Sealed work" }))["output"]["item"].as_str().unwrap().to_owned();
    let owed_item = m.done("item.file", json!({ "project": launch, "title": "Owed across the wall" }))["output"]["item"].as_str().unwrap().to_owned();
    let open_outcome = m.created("outcome.create", json!({ "project": launch, "title": "Quotes" }));
    let sealed_outcome = m.created("outcome.create", json!({ "project": vault, "title": "Numbers" }));
    let owner = audit.clone();
    w.change::<pill_proto::Item>(&owed_item, move |item| item.thread = Some(ThreadId::parse(&owner).unwrap())).await;

    let iid = |i: &str| pill_proto::ItemId::parse(i).unwrap();
    let oid = |o: &str| Some(pill_proto::OutcomeId::parse(o).unwrap());
    use pill_proto::RoutineTarget as To;

    // Removing the errand thread: the routines turning in it, held by the
    // task their last run filed.
    let e = errand.clone();
    let in_errand = |r: &mut pill_proto::Routine, last: Option<&str>| {
        turning(r, Some(&e), To::NewThread);
        r.last_item = last.map(iid);
    };
    let errand_held = [
        w.routine(&template, "Last filed the vault's task", |r| in_errand(r, Some(sealed_item.as_str()))),
        w.routine(&template, "Last filed a task owed by the vault", |r| in_errand(r, Some(owed_item.as_str()))),
    ];
    let mut errand_seen = vec![
        w.routine(&template, "Plain", |r| in_errand(r, None)),
        w.routine(&template, "Last filed open work", |r| in_errand(r, Some(open_item.as_str()))),
        w.routine(&template, "Last filed a task that is gone", |r| in_errand(r, Some(MISSING_ITEM))),
    ];
    errand_seen.sort();

    // Archiving the open project: the routines kept in it, held by the
    // task or outcome their runs go to.
    let l = launch.clone();
    let in_launch = |r: &mut pill_proto::Routine, to: To| {
        r.scope = pill_proto::Scope::Project { project: project(&l) };
        turning(r, None, to);
    };
    let launch_held = [
        w.routine(&template, "Reopens the vault's task", |r| in_launch(r, To::Task { item: iid(&sealed_item) })),
        w.routine(&template, "Reopens a task owed by the vault", |r| in_launch(r, To::Task { item: iid(&owed_item) })),
        w.routine(&template, "Files under the vault", |r| in_launch(r, To::NewTask { outcome: oid(&sealed_outcome) })),
        w.routine(&template, "Files the same task under the vault", |r| in_launch(r, To::SameTask { outcome: oid(&sealed_outcome) })),
        w.routine(&template, "Last filed the vault's task, in launch", |r| {
            in_launch(r, To::NewThread);
            r.last_item = Some(iid(&sealed_item));
        }),
        w.routine(&template, "Last filed a task owed by the vault, in launch", |r| {
            in_launch(r, To::NewThread);
            r.last_item = Some(iid(&owed_item));
        }),
    ];
    let mut launch_seen = vec![
        w.routine(&template, "Plain, in launch", |r| in_launch(r, To::NewThread)),
        w.routine(&template, "Reopens open work", |r| in_launch(r, To::Task { item: iid(&open_item) })),
        w.routine(&template, "Files under open work", |r| in_launch(r, To::NewTask { outcome: oid(&open_outcome) })),
        w.routine(&template, "Files the same open task", |r| in_launch(r, To::SameTask { outcome: oid(&open_outcome) })),
        w.routine(&template, "Reopens a task that is gone", |r| in_launch(r, To::Task { item: iid(MISSING_ITEM) })),
        w.routine(&template, "Files under an outcome that is gone", |r| in_launch(r, To::NewTask { outcome: oid(MISSING_OUTCOME) })),
        w.routine(&template, "Last filed open work, in launch", |r| {
            in_launch(r, To::NewThread);
            r.last_item = Some(iid(&open_item));
        }),
    ];
    launch_seen.sort();

    let archiving = json!({ "action": "archive", "target": { "kind": "project", "project": launch } });
    let archive_stops = |listed: &Value| -> Vec<String> {
        let mut ids: Vec<String> = listed["routines"].as_array().unwrap_or_else(|| panic!("{listed}")).iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect();
        ids.sort();
        ids
    };
    for caller in [&w.eng, &w.home, &w.mine] {
        let open = thread(caller);
        let mut stops = w.stops(&open, &errand).await;
        stops.sort();
        let listed = w.read(&open, "lifecycle.preflight", archiving.clone()).await.unwrap_or_else(|why| panic!("{caller}: preflight on launch: {why}"));
        let archived = archive_stops(&listed);
        for routine in errand_held.iter().chain(&launch_held) {
            assert!(!stops.contains(routine) && !archived.contains(routine), "{caller}: the preflight told of {routine}: {stops:?} {archived:?}");
            assert!(w.row(&open, "routines", routine).await.is_none(), "{caller}: {routine} in record.rows");
            assert!(!w.resolves(&open, routine).await, "{caller}: {routine} resolved");
        }
        assert_eq!(stops, errand_seen, "{caller}: what removing the errand thread stops");
        assert_eq!(archived, launch_seen, "{caller}: what archiving the open project stops");
    }

    // The member: every one.
    let me = w.me();
    let mut all = w.stops(&me, &errand).await;
    all.sort();
    let mut want: Vec<String> = errand_held.iter().chain(&errand_seen).cloned().collect();
    want.sort();
    assert_eq!(all, want);
    let listed = w.read(&me, "lifecycle.preflight", archiving).await.unwrap();
    let mut want: Vec<String> = launch_held.iter().chain(&launch_seen).cloned().collect();
    want.sort();
    assert_eq!(archive_stops(&listed), want);
}

/// A skill or an MCP server, as the record keeps it on a node or a place.
fn tool(name: &str, projects: &[&str], mcp: bool) -> Value {
    if mcp {
        json!({ "name": name, "target": format!("https://example.com/{name}/mcp"), "projects": projects })
    } else {
        json!({ "name": name, "from": format!("https://example.com/{name}.git"), "projects": projects })
    }
}

/// The four kinds of tool: every thread's, one given to both sides of the
/// wall, the vault's alone and the open project's alone.
fn tools(launch: &str, vault: &str, mcp: bool) -> Value {
    let kind = if mcp { "mcp" } else { "skill" };
    json!([
        tool(&format!("global-{kind}"), &[], mcp),
        tool(&format!("shared-{kind}"), &[launch, vault], mcp),
        tool(&format!("vault-{kind}"), &[vault], mcp),
        tool(&format!("launch-{kind}"), &[launch], mcp),
    ])
}

fn tool_names(row: &Value, key: &str) -> Vec<String> {
    row[key].as_array().unwrap_or_else(|| panic!("no {key}: {row}")).iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect()
}

fn tool_entry<'a>(row: &'a Value, key: &str, name: &str) -> &'a Value {
    row[key].as_array().unwrap().iter().find(|t| t["name"] == name).unwrap_or_else(|| panic!("no {name}: {row}"))
}

/// A node's and a shared place's skills and MCP servers are told a thread
/// only as far as the projects they are given to are seen: one every
/// thread's whole, one given to both sides of a wall naming only the
/// caller's side, and one given only past the wall not at all (never told
/// as every thread's). The member reads them as the record keeps them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn node_and_place_tools_name_nothing_past_the_wall() {
    let w = World::new("sealed-reads-node-tools").await;
    let (launch, vault) = (w.launch.clone(), w.vault.clone());
    let shared_place = id("plc_", 920);
    // The machine it runs on: told to both sides, as its place reaches both.
    let node = id("nod_", 921);
    let mut shared = serde_json::to_value(place(&shared_place, "Shared box", &only(&[launch.as_str(), vault.as_str()]))).unwrap();
    shared["node"] = json!(node);
    shared["skills"] = tools(&launch, &vault, false);
    shared["mcp_servers"] = tools(&launch, &vault, true);
    w.put(&serde_json::from_value::<pill_proto::Place>(shared).unwrap());
    let row: pill_proto::Node = serde_json::from_value(json!({
        "id": node,
        "name": "A box",
        "public_key": "a-public-key",
        "skills": tools(&launch, &vault, false),
        "mcp_servers": tools(&launch, &vault, true),
        "rev": 1,
        "created_rev": 1,
    }))
    .unwrap();
    w.put(&row);

    let (eng, audit, me) = (thread(&w.eng), thread(&w.audit), w.me());
    for (collection, key) in [("places", shared_place.as_str()), ("nodes", node.as_str())] {
        // Open work: every thread's, the shared one with the open side
        // named, and the open project's own; nothing of the vault's.
        let told = w.row(&eng, collection, key).await.unwrap_or_else(|| panic!("{key} is seen from open work"));
        let said = told.to_string();
        for hidden in [vault.as_str(), "vault-skill", "vault-mcp"] {
            assert!(!said.contains(hidden), "{collection}: {hidden} leaked to open work: {told}");
        }
        assert_eq!(tool_names(&told, "skills"), ["global-skill", "shared-skill", "launch-skill"], "{told}");
        assert_eq!(tool_names(&told, "mcp_servers"), ["global-mcp", "shared-mcp", "launch-mcp"], "{told}");
        for (list, name) in [("skills", "shared-skill"), ("mcp_servers", "shared-mcp"), ("skills", "launch-skill"), ("mcp_servers", "launch-mcp")] {
            assert_eq!(tool_entry(&told, list, name)["projects"], json!([launch]), "{told}");
        }
        for (list, name) in [("skills", "global-skill"), ("mcp_servers", "global-mcp")] {
            assert!(tool_entry(&told, list, name).get("projects").is_none(), "{told}");
        }

        // Inside the wall: the same, mirrored.
        let told = w.row(&audit, collection, key).await.unwrap_or_else(|| panic!("{key} is seen from the vault"));
        let said = told.to_string();
        for hidden in [launch.as_str(), "launch-skill", "launch-mcp"] {
            assert!(!said.contains(hidden), "{collection}: {hidden} leaked into the vault: {told}");
        }
        assert_eq!(tool_names(&told, "skills"), ["global-skill", "shared-skill", "vault-skill"], "{told}");
        assert_eq!(tool_names(&told, "mcp_servers"), ["global-mcp", "shared-mcp", "vault-mcp"], "{told}");
        for (list, name) in [("skills", "shared-skill"), ("mcp_servers", "shared-mcp"), ("skills", "vault-skill"), ("mcp_servers", "vault-mcp")] {
            assert_eq!(tool_entry(&told, list, name)["projects"], json!([vault]), "{told}");
        }

        // The member: all four, as kept.
        let whole = w.row(&me, collection, key).await.unwrap();
        assert_eq!(tool_names(&whole, "skills"), ["global-skill", "shared-skill", "vault-skill", "launch-skill"], "{whole}");
        assert_eq!(tool_names(&whole, "mcp_servers"), ["global-mcp", "shared-mcp", "vault-mcp", "launch-mcp"], "{whole}");
        assert_eq!(tool_entry(&whole, "skills", "shared-skill")["projects"], json!([launch, vault]), "{whole}");
        assert_eq!(tool_entry(&whole, "mcp_servers", "vault-mcp")["projects"], json!([vault]), "{whole}");
    }
}

/// `places.list` (`upkeep::read`) tells a thread a shared place's skills and
/// MCP servers, where it lists the place, where it is the hub's machine
/// (`hub_node`), and a node no place runs on's, only as far as the projects
/// they are given to are seen, as `record.rows` does: nothing given only
/// past the wall is named anywhere in what it is told. A machine at no
/// place reaches open work alone: sealed work is not told of it. The member
/// reads them as the record keeps them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_places_list_names_no_tool_past_the_wall() {
    let w = World::new("sealed-reads-places-list-tools").await;
    let (launch, vault) = (w.launch.clone(), w.vault.clone());
    let shared_place = id("plc_", 960);
    // On the hub's own machine, so it is told as `hub_node` too.
    let mut shared = serde_json::to_value(place(&shared_place, "Shared box", &only(&[launch.as_str(), vault.as_str()]))).unwrap();
    shared["where"] = json!("here");
    shared["skills"] = tools(&launch, &vault, false);
    shared["mcp_servers"] = tools(&launch, &vault, true);
    w.put(&serde_json::from_value::<pill_proto::Place>(shared).unwrap());
    // Paired, and no place runs on it.
    let node = id("nod_", 961);
    let row: pill_proto::Node = serde_json::from_value(json!({
        "id": node,
        "name": "A free box",
        "public_key": "a-public-key",
        "skills": tools(&launch, &vault, false),
        "mcp_servers": tools(&launch, &vault, true),
        "rev": 1,
        "created_rev": 1,
    }))
    .unwrap();
    assert!(!row.revoked);
    w.put(&row);

    let with = ReadWith { now: T0 + 60_000, transcripts: Some(&w.hub.transcripts), past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    let list = |actor: Actor| {
        let with = &with;
        let record = &w.hub.record;
        async move { Box::pin(pill_hub::board::read(record, with, &actor, "places.list", json!({}))).await.unwrap_or_else(|why| panic!("places.list: {why}")) }
    };
    // The shared place in each spot it is told, and the free node, told to
    // all but sealed work.
    let rows = |told: &Value, reached: bool| -> Vec<(&'static str, Value)> {
        let listed = told["places"].as_array().unwrap_or_else(|| panic!("no places: {told}")).iter().find(|p| p["id"] == shared_place.as_str()).cloned();
        let free = told["nodes"].as_array().unwrap_or_else(|| panic!("no nodes: {told}")).iter().find(|n| n["id"] == node.as_str()).cloned();
        assert_eq!(told["hub_node"]["id"], shared_place.as_str(), "the shared place is the hub's machine: {told}");
        assert_eq!(free.is_some(), reached, "the free node: {told}");
        assert_eq!(told.to_string().contains("A free box"), reached, "nor named anywhere: {told}");
        let mut rows = vec![("places", listed.unwrap_or_else(|| panic!("the shared place is listed: {told}"))), ("hub_node", told["hub_node"].clone())];
        rows.extend(free.map(|free| ("nodes", free)));
        rows
    };

    // Open work: every thread's, the shared one with the open side named,
    // and the open project's own; nothing of the vault's anywhere.
    let told = list(thread(&w.eng)).await;
    let said = told.to_string();
    for hidden in [vault.as_str(), "vault-skill", "vault-mcp"] {
        assert!(!said.contains(hidden), "{hidden} leaked to open work: {told}");
    }
    for (spot, row) in rows(&told, true) {
        assert_eq!(tool_names(&row, "skills"), ["global-skill", "shared-skill", "launch-skill"], "{spot}: {row}");
        assert_eq!(tool_names(&row, "mcp_servers"), ["global-mcp", "shared-mcp", "launch-mcp"], "{spot}: {row}");
        for (key, name) in [("skills", "shared-skill"), ("mcp_servers", "shared-mcp"), ("skills", "launch-skill"), ("mcp_servers", "launch-mcp")] {
            assert_eq!(tool_entry(&row, key, name)["projects"], json!([launch]), "{spot}: {row}");
        }
        for (key, name) in [("skills", "global-skill"), ("mcp_servers", "global-mcp")] {
            assert!(tool_entry(&row, key, name).get("projects").is_none(), "{spot}: {row}");
        }
    }

    // Inside the wall: the same, mirrored.
    let told = list(thread(&w.audit)).await;
    let said = told.to_string();
    for hidden in [launch.as_str(), "launch-skill", "launch-mcp"] {
        assert!(!said.contains(hidden), "{hidden} leaked into the vault: {told}");
    }
    for (spot, row) in rows(&told, false) {
        assert_eq!(tool_names(&row, "skills"), ["global-skill", "shared-skill", "vault-skill"], "{spot}: {row}");
        assert_eq!(tool_names(&row, "mcp_servers"), ["global-mcp", "shared-mcp", "vault-mcp"], "{spot}: {row}");
        for (key, name) in [("skills", "shared-skill"), ("mcp_servers", "shared-mcp"), ("skills", "vault-skill"), ("mcp_servers", "vault-mcp")] {
            assert_eq!(tool_entry(&row, key, name)["projects"], json!([vault]), "{spot}: {row}");
        }
        for (key, name) in [("skills", "global-skill"), ("mcp_servers", "global-mcp")] {
            assert!(tool_entry(&row, key, name).get("projects").is_none(), "{spot}: {row}");
        }
    }

    // The member: all four everywhere, as kept.
    let told = list(w.me()).await;
    for (spot, row) in rows(&told, true) {
        assert_eq!(tool_names(&row, "skills"), ["global-skill", "shared-skill", "vault-skill", "launch-skill"], "{spot}: {row}");
        assert_eq!(tool_names(&row, "mcp_servers"), ["global-mcp", "shared-mcp", "vault-mcp", "launch-mcp"], "{spot}: {row}");
        for key in ["skills", "mcp_servers"] {
            let kind = if key == "skills" { "skill" } else { "mcp" };
            assert_eq!(tool_entry(&row, key, &format!("shared-{kind}"))["projects"], json!([launch, vault]), "{spot}: {row}");
            assert_eq!(tool_entry(&row, key, &format!("vault-{kind}"))["projects"], json!([vault]), "{spot}: {row}");
            assert_eq!(tool_entry(&row, key, &format!("launch-{kind}"))["projects"], json!([launch]), "{spot}: {row}");
            assert!(tool_entry(&row, key, &format!("global-{kind}")).get("projects").is_none(), "{spot}: {row}");
        }
    }
}

/// A connection shared across a wall names the threads that made it, and
/// that wrote each version of its reader, only to a caller that sees them:
/// one sealed away, the owner's assistant (held from every other thread,
/// a thread it was granted to included), one across the wall the other way
/// or one that is gone is not named at all, its versions told only as a
/// thread's. A seen one is named, the caller's own or another's. The member
/// reads every one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connection_names_its_makers_only_where_they_are_seen() {
    let mut w = World::new("sealed-reads-connection-maker").await;
    let (launch, vault, eng, audit, home, mine) = (w.launch.clone(), w.vault.clone(), w.eng.clone(), w.audit.clone(), w.home.clone(), w.mine.clone());
    // The member lets the Home thread read his assistant's conversation.
    let granted = ThreadId::parse(&mine).unwrap();
    w.change::<pill_proto::Thread>(&home, move |t| t.granted_threads = vec![granted]).await;
    assert!(w.row(&thread(&home), "threads", &mine).await.is_some(), "the premise: the Home thread reads his assistant's conversation");

    // Each made by a thread itself (an MCP server, made with no ask): its
    // maker is named as `made_by` and as the first version's author. Then
    // the member shares it across the wall, and a second thread writes a
    // second version.
    let mut made = Vec::new();
    for (name, maker, second) in [("By the vault", &audit, &mine), ("By his assistant", &mine, &audit), ("By open work", &eng, &audit), ("By home", &home, &eng)] {
        let make: pill_proto::command::ConnectionMake =
            serde_json::from_value(json!({ "name": name, "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "mcp", "server": format!("server-{}", made.len()) } })).unwrap();
        w.apply(thread(maker), Command::ConnectionMake(make)).await;
        let named = name.to_owned();
        let row = w.hub.record.read(move |store| Ok(store.all::<pill_proto::Connection>()?.into_iter().find(|c| c.name == named))).await.unwrap().unwrap_or_else(|| panic!("{name} was not made"));
        assert_eq!(row.made_by.as_ref().map(ThreadId::to_string).as_deref(), Some(maker.as_str()), "the premise: made by {maker}");
        assert_eq!(row.reader.versions[0].by, thread(maker), "the premise: its first version by {maker}");
        let (l, v, by) = (launch.clone(), vault.clone(), second.clone());
        w.change::<pill_proto::Connection>(row.id.as_str(), move |c| {
            c.reach = pill_proto::Reach { threads: pill_proto::ThreadReach::AllOutside, ..only(&[l.as_str(), v.as_str()]) };
            let mut next = c.reader.versions[0].clone();
            next.number = 2;
            next.by = thread(&by);
            c.reader.versions.push(next);
        })
        .await;
        made.push((row.id.to_string(), vec![maker.clone(), second.clone()]));
    }
    // One whose maker is gone.
    let gone = made[2].0.clone();
    w.change::<pill_proto::Connection>(&gone, |c| {
        c.made_by = Some(ThreadId::parse(MISSING_THREAD).unwrap());
        for version in &mut c.reader.versions {
            version.by = thread(MISSING_THREAD);
        }
    })
    .await;
    made[2].1 = vec![MISSING_THREAD.to_owned(), MISSING_THREAD.to_owned()];

    // Who sees whom: open work and the Home thread each other, the vault
    // only itself; his assistant no one but itself.
    let open = [eng.clone(), home.clone()];
    let sees = |caller: &str, maker: &str| caller == maker || (open.iter().any(|o| o == caller) && open.iter().any(|o| o == maker));
    for caller in [&eng, &audit, &home] {
        for (connection, authors) in &made {
            let told = w.row(&thread(caller), "connections", connection).await.unwrap_or_else(|| panic!("{connection} reaches {caller}"));
            let said = told.to_string();
            let maker = &authors[0];
            if sees(caller, maker) {
                assert_eq!(told["made_by"], maker.as_str(), "{caller}: {told}");
            } else {
                assert!(told.get("made_by").is_none(), "{caller} was told {maker} made it: {told}");
            }
            let versions = told["reader"]["versions"].as_array().unwrap_or_else(|| panic!("{told}"));
            assert_eq!(versions.len(), 2, "{told}");
            for (version, author) in versions.iter().zip(authors) {
                if sees(caller, author) {
                    assert_eq!(version["by"], json!({ "kind": "thread", "thread": author }), "{caller}: {told}");
                } else {
                    assert_eq!(version["by"], json!({ "kind": "thread" }), "{caller} was told {author} wrote it: {told}");
                }
            }
            for author in authors {
                if !sees(caller, author) {
                    assert!(!said.contains(author.as_str()), "{caller}: {author} leaked: {told}");
                }
            }
        }
    }
    let me = w.me();
    for (connection, authors) in &made {
        let whole = w.row(&me, "connections", connection).await.unwrap();
        assert_eq!(whole["made_by"], authors[0].as_str(), "{whole}");
        for (version, author) in whole["reader"]["versions"].as_array().unwrap().iter().zip(authors) {
            assert_eq!(version["by"]["thread"], author.as_str(), "{whole}");
        }
    }
}

/// A request the assistant holds, as the record keeps it.
fn request(id: &str, line: &str, from: &str) -> pill_proto::AssistantRequest {
    serde_json::from_value(json!({
        "id": id,
        "line": line,
        "conversation": { "kind": "direct" },
        "from": { "kind": "phone", "address": from },
        "state": "waiting",
        "first_seen": T0,
        "last_seen": T0,
        "rev": 1,
        "created_rev": 1,
    }))
    .unwrap()
}

/// `settings.list` tells the owner's own assistant only the unnotified
/// requests still there on a line that is there and reaches it, and no
/// other thread any at all (an emptied list is not named), nor when the
/// owner was last told of new senders; the member reads them whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_tell_unnotified_requests_only_to_his_assistant() {
    let w = World::new("sealed-reads-unnotified").await;
    let open = id("arq_", 930);
    let sealed = id("arq_", 931);
    let gone = id("arq_", 932);
    let lineless = id("arq_", 933);
    w.put(&request(&open, LINE, "+15550201"));
    w.put(&request(&sealed, SEALED_LINE, "+15550202"));
    // A request on a line that was deleted since.
    w.put(&request(&lineless, "a-deleted-line", "+15550203"));
    let all = [open.clone(), sealed.clone(), gone.clone(), lineless.clone()];
    let ids = all.clone();
    w.change::<Workspace>(WORKSPACE_KEY, move |ws| {
        ws.assistant.unnotified = ids.iter().map(|i| i.parse().unwrap()).collect();
        ws.assistant.notified_at = Some(T0);
    })
    .await;

    let unnotified = |listed: &Value| listed["workspace"]["assistant"].get("unnotified").cloned();
    let notified_at = |listed: &Value| listed["workspace"]["assistant"].get("notified_at").cloned();
    let own = w.read(&thread(&w.mine), "settings.list", json!({})).await.unwrap();
    assert_eq!(unnotified(&own), Some(json!([open])), "his assistant: {own}");
    assert_eq!(notified_at(&own), Some(json!(T0)), "his assistant: {own}");
    for caller in [&w.eng, &w.home, &w.audit] {
        let listed = w.read(&thread(caller), "settings.list", json!({})).await.unwrap();
        assert!(unnotified(&listed).is_none(), "{caller} was told the unnotified requests: {listed}");
        assert!(notified_at(&listed).is_none(), "{caller} was told when the owner was last told: {listed}");
        let said = listed.to_string();
        for id in &all {
            assert!(!said.contains(id.as_str()), "{caller}: {id}: {listed}");
        }
    }
    let whole = w.read(&w.me(), "settings.list", json!({})).await.unwrap();
    assert_eq!(unnotified(&whole), Some(json!(all)), "{whole}");
    assert_eq!(notified_at(&whole), Some(json!(T0)), "{whole}");

    // Only the sealed line's and one that is gone: none named at all.
    let ids = [sealed.clone(), gone.clone()];
    w.change::<Workspace>(WORKSPACE_KEY, move |ws| ws.assistant.unnotified = ids.iter().map(|i| i.parse().unwrap()).collect()).await;
    let own = w.read(&thread(&w.mine), "settings.list", json!({})).await.unwrap();
    assert!(unnotified(&own).is_none(), "an emptied list is named: {own}");
    assert!(!own.to_string().contains(&sealed), "{own}");
    let whole = w.read(&w.me(), "settings.list", json!({})).await.unwrap();
    assert_eq!(unnotified(&whole), Some(json!([sealed, gone])), "{whole}");
}

/// Pinned (LD3, #12403 N1): a line kept for some projects and no threads
/// reaches no thread outside them, the owner's own assistant included, so
/// an assistant routine on it is held from him in its rows, its chips and
/// what removing a thread would stop; the member sees it. And a sealed
/// thread sees no routine of its own project whose last run went to a
/// thread it does not see, nor the owner's assistant thread in the
/// settings; his assistant is not told a sealed owner line.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_project_line_and_an_unseen_last_run_hold_a_routine() {
    let mut w = World::new("sealed-reads-project-line").await;
    let template = w.template().await;
    let (launch, vault, audit, errand) = (w.launch.clone(), w.vault.clone(), w.audit.clone(), w.errand.clone());
    w.member.done("channel.add", json!({ "name": "launch-line", "kind": "example" }));
    let l = launch.clone();
    w.change::<pill_proto::Channel>("launch-line", move |c| c.reach = only(&[l.as_str()])).await;
    let e = errand.clone();
    let on_line = w.routine(&template, "On the launch line", |r| {
        turning(r, Some(&e), pill_proto::RoutineTarget::NewThread);
        r.assistant = Some(pill_proto::assistant::RoutineOwner { contact: None, line: Some("launch-line".into()) });
    });
    let mine = thread(&w.mine);
    assert!(w.row(&mine, "routines", &on_line).await.is_none(), "a project line's routine was seen by his assistant");
    assert!(!w.resolves(&mine, &on_line).await);
    assert!(!w.stops(&mine, &errand).await.contains(&on_line));
    let me = w.me();
    assert!(w.row(&me, "routines", &on_line).await.is_some());
    assert!(w.resolves(&me, &on_line).await);
    assert!(w.stops(&me, &errand).await.contains(&on_line));

    // The vault's routine, last run in open work: held from the vault.
    let (v, a) = (vault.clone(), audit.clone());
    let scoped = move |r: &mut pill_proto::Routine| {
        r.scope = pill_proto::Scope::Project { project: project(&v) };
        turning(r, Some(&a), pill_proto::RoutineTarget::NewThread);
    };
    let own = w.routine(&template, "The vault's own", scoped.clone());
    let ran_out = w.routine(&template, "Last ran in open work", |r| {
        scoped(r);
        r.last_thread = Some(ThreadId::parse(&errand).unwrap());
    });
    let inside = thread(&audit);
    assert!(w.row(&inside, "routines", &own).await.is_some(), "the premise: the vault's own routine");
    assert!(w.row(&inside, "routines", &ran_out).await.is_none(), "a routine last run past the wall was seen");
    assert!(!w.resolves(&inside, &ran_out).await);
    assert_eq!(w.stops(&inside, &audit).await, vec![own.clone()]);
    let mut both = w.stops(&me, &audit).await;
    both.sort();
    let mut want = vec![own, ran_out];
    want.sort();
    assert_eq!(both, want);

    // The settings: no assistant thread inside the wall, no sealed owner
    // line to his assistant.
    w.change::<Workspace>(WORKSPACE_KEY, |ws| ws.assistant.unknown.owner_line = Some(SEALED_LINE.into())).await;
    let listed = w.read(&inside, "settings.list", json!({})).await.unwrap();
    assert!(listed["workspace"].get("assistant_thread").is_none(), "{listed}");
    assert!(!listed.to_string().contains(&w.mine), "{listed}");
    let told = w.read(&mine, "settings.list", json!({})).await.unwrap();
    assert!(told["workspace"]["assistant"]["unknown"].get("owner_line").is_none(), "the sealed owner line was told his assistant: {told}");
}

/// A node tells a thread whether it can run an Isolated VM and use its
/// desktop, but never the VMs it runs now (which name other threads, their
/// compartments and their titles) nor which threads hold or wait for its
/// desktop, as `places.list` tells it (`upkeep::vm_seen`, `cua_seen`). The
/// member reads them whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_names_no_vm_or_desktop_holder_to_a_thread() {
    let w = World::new("sealed-reads-node-vms").await;
    let node = id("nod_", 940);
    // At a place that reaches both sides, so both are told of it.
    let mut at = serde_json::to_value(place(&id("plc_", 941), "The box's", &only(&[w.launch.as_str(), w.vault.as_str()]))).unwrap();
    at["node"] = json!(node);
    w.put(&serde_json::from_value::<pill_proto::Place>(at).unwrap());
    let row: pill_proto::Node = serde_json::from_value(json!({
        "id": node,
        "name": "A box",
        "public_key": "a-public-key",
        "microvm": {
            "available": true,
            "active_vms": [
                { "id": "vm-sealed", "compartment": w.sealed, "thread_id": w.audit, "label": "Audit secret", "started_at": T0, "state": "running" },
                { "id": "vm-open", "thread_id": w.eng, "label": "Eng task", "started_at": T0, "state": "running" },
            ],
        },
        "computer_use": { "available": true, "lease": { "holder": w.audit, "since": T0, "queued": [w.mine] } },
        "rev": 1,
        "created_rev": 1,
    }))
    .unwrap();
    w.put(&row);

    let foreign = [w.audit.as_str(), w.eng.as_str(), w.mine.as_str(), w.sealed.as_str(), "Audit secret", "Eng task", "vm-sealed", "vm-open"];
    for caller in [&w.eng, &w.audit] {
        let told = w.row(&thread(caller), "nodes", &node).await.expect("a node is the workspace's");
        assert!(told["microvm"].get("active_vms").is_none(), "{caller}: {told}");
        assert_eq!(told["microvm"]["available"], true, "{caller}: whether it can run one is told: {told}");
        assert_eq!(told["computer_use"]["lease"], json!({}), "{caller}: {told}");
        assert_eq!(told["computer_use"]["available"], true, "{caller}: {told}");
        let said = told.to_string();
        for hidden in foreign {
            assert!(!said.contains(hidden), "{caller}: {hidden} leaked: {told}");
        }
    }
    let whole = w.row(&w.me(), "nodes", &node).await.unwrap();
    let vms = whole["microvm"]["active_vms"].as_array().unwrap_or_else(|| panic!("{whole}"));
    assert_eq!(vms.len(), 2, "{whole}");
    assert_eq!(vms[0]["compartment"], w.sealed.as_str(), "{whole}");
    assert_eq!(vms[0]["thread_id"], w.audit.as_str(), "{whole}");
    assert_eq!(vms[0]["label"], "Audit secret", "{whole}");
    assert_eq!(vms[1]["thread_id"], w.eng.as_str(), "{whole}");
    assert_eq!(whole["computer_use"]["lease"], json!({ "holder": w.audit, "since": T0, "queued": [w.mine] }), "{whole}");
}

/// `settings.list` names in each harness's route only the API providers
/// whose accounts reach the caller, as `accounts.list` does
/// (`upkeep::routing_seen`): open work never the vault's, the vault never
/// open work's. The member reads every one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_name_only_the_providers_that_reach_the_caller() {
    let w = World::new("sealed-reads-routing").await;
    let vault = w.vault.clone();
    for (name, reach) in [("OpenProv", pill_proto::Reach::everywhere()), ("VaultProv", only(&[vault.as_str()]))] {
        let account: pill_proto::Account = serde_json::from_value(json!({
            "name": name,
            "provider": "an-api",
            "kind": "key",
            "format": "openai",
            "address": "https://api.example.com/v1",
            "state": "ok",
            "reach": reach,
            "rev": 1,
            "created_rev": 1,
        }))
        .unwrap();
        w.put(&account);
    }
    let routing: pill_proto::Routing = serde_json::from_value(json!({
        "harnesses": {
            "claude-code": { "mode": "api", "provider": "OpenProv" },
            "codex": { "mode": "api", "provider": "VaultProv" },
        },
        // Each harness's own model toggles, keyed by the source they run on
        // (`api:<provider>`): a toggle on a provider out of the caller's
        // reach would name it, so it goes with the provider.
        "harness_models": {
            "claude-code": { "api:OpenProv": { "open-model": false } },
            "codex": { "api:VaultProv": { "vault-model": false } },
        }
    }))
    .unwrap();
    w.change::<Workspace>(WORKSPACE_KEY, move |ws| ws.routing = routing).await;

    let routes = |listed: &Value| listed["workspace"]["routing"]["harnesses"].clone();
    let toggles = |listed: &Value| listed["workspace"]["routing"]["harness_models"].clone();
    let open = w.read(&thread(&w.eng), "settings.list", json!({})).await.unwrap();
    assert_eq!(routes(&open)["claude-code"]["provider"], "OpenProv", "{open}");
    assert!(routes(&open)["codex"].get("provider").is_none(), "{open}");
    assert_eq!(toggles(&open), json!({ "claude-code": { "api:OpenProv": { "open-model": false } } }), "open work keeps only its own provider's toggles: {open}");
    assert!(!open["workspace"].to_string().contains("VaultProv"), "the vault's provider was named to open work: {open}");
    let inside = w.read(&thread(&w.audit), "settings.list", json!({})).await.unwrap();
    assert_eq!(routes(&inside)["codex"]["provider"], "VaultProv", "{inside}");
    assert!(routes(&inside)["claude-code"].get("provider").is_none(), "{inside}");
    assert_eq!(toggles(&inside), json!({ "codex": { "api:VaultProv": { "vault-model": false } } }), "the vault keeps only its own provider's toggles: {inside}");
    assert!(!inside["workspace"].to_string().contains("OpenProv"), "open work's provider was named in the vault: {inside}");
    let whole = w.read(&w.me(), "settings.list", json!({})).await.unwrap();
    assert_eq!(routes(&whole)["claude-code"]["provider"], "OpenProv", "{whole}");
    assert_eq!(routes(&whole)["codex"]["provider"], "VaultProv", "{whole}");
    assert_eq!(toggles(&whole)["codex"]["api:VaultProv"]["vault-model"], false, "{whole}");
    assert_eq!(toggles(&whole)["claude-code"]["api:OpenProv"]["open-model"], false, "{whole}");
}

/// Settings' Naming and Memory Auto (`settings.defaults`) is what the hub
/// runs (`asker::choice_for`): a small model a harness turned off for
/// itself (`routing.harness_models`) is passed over for the next harness's,
/// in what Auto would pick and in what runs now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_auto_passes_over_a_small_model_its_harness_turned_off() {
    let w = World::new("sealed-reads-auto-toggles").await;
    for (name, rev) in [("claude-code", 1), ("codex", 2)] {
        let harness: pill_proto::Harness = serde_json::from_value(json!({ "name": name, "version": "1", "rev": rev, "created_rev": rev })).unwrap();
        w.put(&harness);
    }
    let picked = |defaults: &Value, job: &str, what: &str| (defaults[job][what]["model"].as_str().map(str::to_owned), defaults[job][what]["harness"].as_str().map(str::to_owned));
    let haiku = (Some(pill_proto::catalog::CLAUDE_SMALL_MODEL.to_owned()), Some("claude-code".to_owned()));
    let luna = (Some(pill_proto::catalog::CODEX_SMALL_MODEL.to_owned()), Some("codex".to_owned()));
    let before = w.read(&w.me(), "settings.defaults", json!({})).await.unwrap();
    for job in ["naming_model", "memory_model"] {
        assert_eq!(picked(&before, job, "auto"), haiku, "the earliest added harness's small model: {before}");
        assert_eq!(picked(&before, job, "in_use"), haiku, "{before}");
    }
    // Claude Code turns its small model off for itself, on its own sign-in.
    let routing: pill_proto::Routing = serde_json::from_value(json!({
        "harness_models": { "claude-code": { "account": { (pill_proto::catalog::CLAUDE_SMALL_MODEL): false } } }
    }))
    .unwrap();
    w.change::<Workspace>(WORKSPACE_KEY, move |ws| ws.routing = routing).await;
    let after = w.read(&w.me(), "settings.defaults", json!({})).await.unwrap();
    for job in ["naming_model", "memory_model"] {
        assert_eq!(picked(&after, job, "auto"), luna, "Auto takes the next harness's small model: {after}");
        assert_eq!(picked(&after, job, "in_use"), luna, "{after}");
    }
}

/// What Settings says Naming and Memory run on (`settings.defaults`
/// `in_use`), and what the hub runs them on: its harness and model
/// (`asker::choice_for`), and the model it asks an API provider's key for
/// (`decisions::job_accounts`, as `key` serves it). Each read as the hub
/// reads it (`JobSetting::read`), with the default as the record keeps it
/// (`RoleModel::workspace_default`) and as it runs now
/// (`SqliteStore::workspace_default`), which must differ for the case to
/// pin anything.
async fn system_jobs_run_what_settings_shows(w: &World, key: &pill_proto::Account, case: &str) {
    let (setting, kept, runs) = w
        .hub
        .record
        .read(|store| {
            let setting = pill_hub::decisions::JobSetting::read(store)?;
            let kept = pill_proto::command::RoleModel::workspace_default(setting.workspace.as_ref(), &setting.harnesses, &setting.models);
            Ok((setting, kept, store.workspace_default()?))
        })
        .await
        .unwrap();
    let named = |d: &Option<pill_proto::command::RoleModel>| d.as_ref().map(|d| (d.model.clone(), d.harness.clone()));
    assert_ne!(named(&kept), named(&runs), "{case}: the default as kept and as it runs must differ");
    let defaults = w.read(&w.me(), "settings.defaults", json!({})).await.unwrap();
    for (job, field) in [(pill_proto::SystemJob::Titles, "naming_model"), (pill_proto::SystemJob::Recall, "memory_model")] {
        let shown = &defaults[field]["in_use"];
        let model = shown["model"].as_str().unwrap_or_else(|| panic!("{case}: Settings names no model for {field}: {defaults}"));
        let choice = pill_hub::asker::choice_for(job, &setting).unwrap_or_else(|why| panic!("{case}: {field} does not run what Settings shows ({shown}): {why}"));
        assert_eq!(choice.model, model, "{case}: {field}: {defaults}");
        if let Some(harness) = shown["harness"].as_str() {
            assert_eq!(choice.harness, harness, "{case}: {field}: {defaults}");
        }
        let open = [pill_proto::Reaching::work(Default::default())];
        let asked = pill_hub::decisions::job_accounts(job, std::slice::from_ref(key), &setting, &open);
        let first = asked.first().unwrap_or_else(|| panic!("{case}: {field}: no account is asked"));
        assert_eq!(first.model, format!("{model}-there"), "{case}: {field}: {asked:?} vs {defaults}");
    }
}

/// An API provider's key that serves each of `models` (as `<model>-there`).
fn key_serving(models: &[&str]) -> pill_proto::Account {
    serde_json::from_value(json!({
        "name": "keys",
        "kind": "key",
        "format": "chat",
        "address": "https://models.example",
        "credential": "key:keys",
        "models": models.iter().map(|m| (m.to_string(), format!("{m}-there"))).collect::<std::collections::BTreeMap<_, _>>(),
        "state": "ok",
        "rev": 1,
        "created_rev": 1,
    }))
    .unwrap()
}

/// A model row that is up, named only by `harness`.
fn model_in(name: &str, harness: &str, created_rev: u64) -> pill_proto::Model {
    serde_json::from_value(json!({
        "name": name,
        "names": { "harnesses": [{ "harness": harness, "name": name }] },
        "state": { "state": "up" },
        "rev": created_rev,
        "created_rev": created_rev,
    }))
    .unwrap()
}

/// With no small-model harness added (no Claude Code, Codex or
/// Antigravity; OpenCode is), Naming and Memory's Auto falls back on the workspace's
/// default: the hub runs the default of what runs now, as Settings shows
/// it, never an older model no added harness runs (the record's own pick
/// would take it).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_system_jobs_fall_back_on_the_default_that_runs_as_settings_shows() {
    let w = World::new("sealed-reads-jobs-runnable-default").await;
    // OpenCode is added: it runs system jobs, and has no small model.
    let opencode: pill_proto::Harness = serde_json::from_value(json!({ "name": "opencode", "version": "1", "rev": 1, "created_rev": 1 })).unwrap();
    w.put(&opencode);
    // The oldest model is up but only Antigravity, not added, runs it.
    w.put(&model_in("gem-old", "antigravity", 0));
    // A newer one runs in OpenCode.
    w.put(&model_in("glm-5", "opencode", 1));
    system_jobs_run_what_settings_shows(&w, &key_serving(&["gem-old", "glm-5"]), "no small-model harness added").await;
    let defaults = w.read(&w.me(), "settings.defaults", json!({})).await.unwrap();
    for field in ["naming_model", "memory_model"] {
        assert_eq!(defaults[field]["in_use"]["model"], "glm-5", "{defaults}");
        assert_eq!(defaults[field]["in_use"]["harness"], "opencode", "{defaults}");
    }
}

/// The member's default sits in Codex, which no longer runs it, and Claude
/// Code was added before Codex: Auto's small model is tried in the order
/// harnesses were added (Claude Code's), as Settings shows it, never first
/// in the harness of a default that does not run (Codex's).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_system_jobs_small_model_follows_the_default_that_runs_as_settings_shows() {
    let w = World::new("sealed-reads-jobs-runnable-small").await;
    for (name, rev) in [("claude-code", 1), ("codex", 2)] {
        let harness: pill_proto::Harness = serde_json::from_value(json!({ "name": name, "version": "1", "rev": rev, "created_rev": rev })).unwrap();
        w.put(&harness);
    }
    // The member's default, in Codex; only a harness not added names it.
    w.put(&model_in("gpt-own", "a-harness", 1));
    let chosen: pill_proto::DefaultModel = serde_json::from_value(json!({ "model": "gpt-own", "harness": "codex" })).unwrap();
    w.change::<Workspace>(WORKSPACE_KEY, move |ws| ws.default_model = Some(chosen)).await;
    let haiku = pill_proto::catalog::CLAUDE_SMALL_MODEL;
    let luna = pill_proto::catalog::CODEX_SMALL_MODEL;
    system_jobs_run_what_settings_shows(&w, &key_serving(&[haiku, luna]), "the member's default stopped running in Codex").await;
    let defaults = w.read(&w.me(), "settings.defaults", json!({})).await.unwrap();
    for field in ["naming_model", "memory_model"] {
        assert_eq!(defaults[field]["in_use"]["model"], haiku, "the earliest added harness's small model: {defaults}");
        assert_eq!(defaults[field]["in_use"]["harness"], "claude-code", "{defaults}");
    }
}

/// A key that serves no small model is asked for the workspace's default,
/// the last model `decisions::job_accounts` tries: the default of what runs
/// now, never the older model no added harness runs (the record's own
/// pick), though the key serves that one too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_without_the_small_model_is_asked_for_the_default_that_runs() {
    let w = World::new("sealed-reads-jobs-runnable-trailing").await;
    for (name, rev) in [("claude-code", 1), ("opencode", 2)] {
        let harness: pill_proto::Harness = serde_json::from_value(json!({ "name": name, "version": "1", "rev": rev, "created_rev": rev })).unwrap();
        w.put(&harness);
    }
    // The oldest model is up but only Antigravity, not added, runs it; a
    // newer one runs in OpenCode.
    w.put(&model_in("gem-old", "antigravity", 0));
    w.put(&model_in("glm-5", "opencode", 1));
    let (setting, kept) = w
        .hub
        .record
        .read(|store| {
            let setting = pill_hub::decisions::JobSetting::read(store)?;
            let kept = pill_proto::command::RoleModel::workspace_default(setting.workspace.as_ref(), &setting.harnesses, &setting.models);
            Ok((setting, kept))
        })
        .await
        .unwrap();
    assert_eq!(kept.map(|d| d.model).as_deref(), Some("gem-old"), "the default as kept is the one that does not run");
    let open = [pill_proto::Reaching::work(Default::default())];
    for job in [pill_proto::SystemJob::Titles, pill_proto::SystemJob::Recall] {
        // The job's own pick is Claude Code's small model, which neither key
        // serves: only the trailing default can answer.
        assert_eq!(pill_hub::asker::choice_for(job, &setting).unwrap().model, pill_proto::catalog::CLAUDE_SMALL_MODEL, "{job:?}");
        for serves in [&["glm-5"][..], &["gem-old", "glm-5"][..]] {
            let asked = pill_hub::decisions::job_accounts(job, &[key_serving(serves)], &setting, &open);
            assert_eq!(asked.iter().map(|a| a.model.as_str()).collect::<Vec<_>>(), ["glm-5-there"], "{job:?}, a key serving {serves:?}");
        }
        let asked = pill_hub::decisions::job_accounts(job, &[key_serving(&["gem-old"])], &setting, &open);
        assert!(asked.is_empty(), "{job:?}: a default that does not run was asked for: {asked:?}");
    }
}

/// An old record's personal channel names the owner's thread on it:
/// `settings.list` tells it a thread only where that thread is seen. (The
/// hub moves such a channel off the workspace on its tick, so what the
/// owner's side reads is checked only while it is still there.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_name_no_unseen_personal_channel() {
    let w = World::new("sealed-reads-personal-channel").await;
    let personal: pill_proto::PersonalChannel =
        serde_json::from_value(json!({ "provider": "sendblue", "key_ref": "sendblue-key", "address": "+15550100", "member": w.owner, "thread": w.mine })).unwrap();
    w.change::<Workspace>(WORKSPACE_KEY, move |ws| ws.personal_channel = Some(personal)).await;
    let told: Vec<Value> = {
        let mut told = Vec::new();
        for caller in [&w.eng, &w.audit] {
            told.push(w.read(&thread(caller), "settings.list", json!({})).await.unwrap());
        }
        told
    };
    let own = w.read(&thread(&w.mine), "settings.list", json!({})).await.unwrap();
    let whole = w.read(&w.me(), "settings.list", json!({})).await.unwrap();
    for listed in &told {
        assert!(listed["workspace"].get("personal_channel").is_none(), "{listed}");
        assert!(!listed["workspace"].to_string().contains(&w.mine), "{listed}");
    }
    if whole["workspace"].get("personal_channel").is_some() {
        assert_eq!(own["workspace"]["personal_channel"]["thread"], w.mine.as_str(), "his assistant sees its own: {own}");
        assert_eq!(whole["workspace"]["personal_channel"]["thread"], w.mine.as_str(), "{whole}");
    }
}
