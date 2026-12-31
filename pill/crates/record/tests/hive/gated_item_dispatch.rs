//! A gated item, once its gated ask is approved, is ungated and started
//! (`itm_01MA5J65NH3SQXZE5CGYGD9JPF`): an approval (`yes`, or `always`)
//! by who decides the gate, on an ask for that gate about that item, takes
//! the gate off and the hub starts its worker at once; a standing approval
//! that answers the ask does the same. Nothing else does: a no, words, a
//! choice, another gate's ask, a partial approval, or a yes given by Hive
//! on a gate the member decides. An item approved before this (its gate
//! still on, its ask answered) is ungated as it is dispatched or handed on.
//! A standing approval there before the item lifts its gates as it is
//! claimed or started, all of them or none, and answers its gate ask as it
//! is raised (`itm_01MAF312SRG9YJGYZZJE4E6DQZ`). A part that is the
//! member's alone (an outward draft, a pre-flight, a secret's lease, a vault
//! item's unlock) lifts one only on his own yes.
//!
//! And a task Hive said must run at a machine's place runs on that machine
//! (`node:<node>`), never in the project's cloud sandbox; a thread inside an
//! Isolated VM never gets out of it by naming such a place.
//!
//! Run with `cargo nextest run -p pill-record --test hive gated_item_dispatch::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::targets::VM_CONFINED;
use pill_proto::vm::*;
use pill_proto::*;
use pill_record::RecordStore;

const DISPATCHED: &str = "dispatch:";
const DEPLOY: &str = "deploy";

// ------------------------------------------------------------ the world

fn digest(n: u8) -> String {
    format!("sha256:{}", format!("{n:02x}").repeat(32))
}

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: digest(n) })))
}

fn vm_ready(w: &mut World, node: &NodeId) {
    let report = VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).unwrap();
}

fn place_of(w: &World, node: &NodeId) -> PlaceId {
    w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("the machine's place").id
}

fn provider(w: &mut World, name: &str) -> SandboxProviderId {
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: format!("/opt/{name}"),
            name: Some(name.into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == name).expect("the provider added").id
}

/// A project whose threads run in `sandbox:auto` (a Home Sandbox provider
/// that runs threads), a paired Mac with its place, and gates: the four
/// built in, `deploy` decided by `deploy`, and `review` by Hive.
struct Lab {
    w: World,
    project: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
    mac: NodeId,
    plc_mac: PlaceId,
    /// The folder of a store on disk ([`disk_lab`]), removed as the lab is
    /// dropped: after `w`, so the store is closed first.
    _disk: Option<TempDir>,
}

/// A folder removed when dropped, however the test ends.
struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn lab(deploy: impl FnOnce(&World) -> Decides) -> Lab {
    lab_in(World::new(), deploy)
}

fn lab_in(mut w: World, deploy: impl FnOnce(&World) -> Decides) -> Lab {
    provider(&mut w, "Home Sandbox");
    let mac = pair(&mut w, "MacBook Pro", 1);
    let plc_mac = place_of(&w, &mac);
    let project = w.project("Lab");
    w.ok(w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: project.clone(), target: Some(ExecTarget::SandboxAuto) }));
    let mut gates = default_gates();
    gates.push(Gate { name: DEPLOY.into(), decides: deploy(&w) });
    gates.push(Gate { name: "review".into(), decides: Decides::Hive });
    w.ok(w.member(), Command::ProjectSetGates(ProjectSetGates { project: project.clone(), gates }));
    let outcome = w.outcome(&project, "Release");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    Lab { w, project, outcome, workhorse, mac, plc_mac, _disk: None }
}

fn any_member(_: &World) -> Decides {
    Decides::Ask { member: None }
}

/// A lab on a store on disk, at the path given back, so a test can write a
/// row as an older hub left it ([`regate`], [`legacy`], [`lapse`]). Its
/// folder is the lab's, removed as the lab is dropped (a failed assertion
/// too).
fn disk_lab(tag: &str) -> (Lab, std::path::PathBuf) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pill-gated-item-dispatch-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let guard = TempDir(dir.clone());
    let path = dir.join("record.db");
    let w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let mut lab = lab_in(w, any_member);
    lab._disk = Some(guard);
    (lab, path)
}

/// Puts `gates` back on `item`, as a row approved before the hub cleared
/// gates on an answer reads.
fn regate(path: &std::path::Path, item: &ItemId, gates: &[&str]) {
    let gates = serde_json::to_string(gates).unwrap();
    rusqlite::Connection::open(path)
        .unwrap()
        .execute("UPDATE r_item SET body = json_set(body, '$.gate', json(?1)) WHERE id = ?2", rusqlite::params![gates, item.as_str()])
        .unwrap();
}

/// Puts `gates` back on `item` and clears the used mark on every answer of
/// the asks about it: a row approved before the hub cleared gates on an
/// answer (and marked the approval that lifted one used) reads so.
fn legacy(path: &std::path::Path, item: &ItemId, gates: &[&str]) {
    regate(path, item, gates);
    let used: Vec<String> = (0..8).map(|n| format!("$.parts[{n}].answer.used")).collect();
    let sql = format!("UPDATE r_ask SET body = json_remove(body, {}) WHERE item = ?1", used.iter().map(|p| format!("'{p}'")).collect::<Vec<_>>().join(", "));
    rusqlite::Connection::open(path).unwrap().execute(&sql, [item.as_str()]).unwrap();
}

/// Marks the answer on the first part of `ask` lapsed: a yes that could
/// not be made as asked.
fn lapse(path: &std::path::Path, ask: &AskId) {
    rusqlite::Connection::open(path)
        .unwrap()
        .execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].answer.lapsed', 'what it was about changed') WHERE id = ?1", [ask.as_str()])
        .unwrap();
}

impl Lab {
    /// Files a task held for the workhorse, gated, started by the hub
    /// unless `auto` is false, as the member.
    fn gated(&mut self, title: &str, gates: &[&str], auto: bool, place: Option<&PlaceId>) -> ItemId {
        let mut file = item_under(&self.outcome, title);
        file.holder = Some(Holder::Agent { role: Some(self.workhorse.clone()) });
        file.auto_dispatch = Some(auto);
        file.gate = gates.iter().map(|g| (*g).to_owned()).collect();
        file.place = place.cloned();
        let member = self.w.member();
        let (item, how) = self.w.file(member, file);
        let _ = how;
        assert!(self.w.item(&item).claim.is_none(), "{title}: never started while gated");
        item
    }

    fn hive(&mut self) -> ThreadId {
        let project = self.project.clone();
        self.w.hive(&project)
    }

    /// `by` raises an ask about `item`, for `gate`, with `parts`.
    fn raise(&mut self, by: &ThreadId, item: &ItemId, gate: Option<&str>, parts: Vec<NewPart>) -> AskId {
        made(&self.w.ok(
            World::agent(by),
            Command::AskRaise(AskRaise {
                deliverables: Vec::new(),
                retention_sources: Default::default(),
                kept_media: Vec::new(),
                project: None,
                id: None,
                item: Some(item.clone()),
                thread: None,
                to: None,
                title: "Deploy the build to the Mac?".into(),
                attachments: Vec::new(),
                blocking: false,
                gate: gate.map(str::to_owned),
                gates: Vec::new(),
                parts,
                together: false,
                brief: Brief { context: "The release goes out once it is approved: a test fixture.".into(), ..Default::default() },
                blocks: Vec::new(),
            }),
        ))
    }

    fn thread_row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
    }

    fn claimer(&self, item: &ItemId) -> Option<ThreadId> {
        self.w.item(item).claim.map(|c| c.thread)
    }

    fn gate(&self, item: &ItemId) -> Vec<String> {
        self.w.item(item).gate
    }
}

fn approve(id: &str, action: &str) -> NewPart {
    NewPart {
        id: Some(id.into()),
        spec: PartSpec::Approve { action: action.into(), does: "Ships the signed build".into(), place: "The MacBook Pro".into(), undo: "Roll back to the last build".into() },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn choice(id: &str) -> NewPart {
    let option = |id: &str, label: &str| ChoiceOption { id: id.into(), label: label.into(), consequence: format!("{label} it"), blocks: Vec::new() };
    NewPart {
        id: Some(id.into()),
        spec: PartSpec::Choice { question: "Which build?".into(), options: vec![option("a", "Ship"), option("b", "Hold")], several: false },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn answer(ask: &AskId, part: &str, value: AnswerValue, note: &str) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: part.into(),
        value,
        through: "the app".into(),
        note: note.into(),
        expect_rev: None,
    })
}

fn dispatched(applied: &Applied, item: &ItemId) -> Option<ThreadId> {
    events_of(&applied.events, EventKind::ItemDispatched)
        .into_iter()
        .find(|e| e.row.id == item.as_str())
        .map(|e| e.detail["thread"].as_str().unwrap().parse().unwrap())
}

fn handoff(lab: &Lab, thread: &ThreadId) -> String {
    let row = lab.thread_row(thread);
    row.queued.iter().find(|m| m.id.starts_with(DISPATCHED)).map(|m| m.text.clone()).unwrap_or_else(|| panic!("no hand-off queued for {thread}: {:?}", row.queued))
}

fn batch(project: &ProjectId, action: BatchAction, items: Vec<ItemId>) -> Command {
    Command::ItemBatch(ItemBatch {
        retention_sources: Default::default(),
        project: Some(project.clone()),
        action,
        items,
        role: None,
        lease_ms: None,
        reason: None,
        recheck_condition: None,
        auto_dispatch: None,
        note: None,
        prompt: None,
        target: None,
    })
}

fn results(applied: &Applied) -> Vec<BatchResult> {
    match &applied.output {
        Output::Batched { results, .. } => results.clone(),
        other => panic!("a batch gave {other:?}"),
    }
}

fn hold(item: &ItemId, role: &RoleId, auto: Option<bool>) -> Command {
    Command::ItemHold(ItemHold { retention_sources: Default::default(), item: item.clone(), holder: Holder::Agent { role: Some(role.clone()) }, note: None, epoch: None, auto_dispatch: auto, target: None, clear_target: false, handoff: None, handoff_post: None })
}

fn set_thread(thread: &ThreadId, to: Option<ExecTarget>) -> Command {
    Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: to, continue_with: None })
}

/// Refused as work that would leave an Isolated VM: the whole command, or
/// the one item in a batch.
fn vm_confined(outcome: Result<Applied, Rejected>) {
    match outcome {
        Err(rejected) => assert!(rejected.to_string().contains(VM_CONFINED), "{rejected}"),
        Ok(applied) => {
            let results = results(&applied);
            assert_eq!(results.len(), 1, "{results:?}");
            assert!(!results[0].ok, "{results:?}");
            assert!(results[0].error.as_deref().is_some_and(|e| e.contains(VM_CONFINED)), "{results:?}");
        }
    }
}

// ------------------------------------------------- 1. the deadlock, end to end

/// The live deadlock: a gated, Mac-placed task in a `sandbox:auto` project
/// waits for its approval; the member's yes ungates it and the hub starts
/// its worker in that same change, pinned to the Mac and run on it (never
/// in a cloud sandbox), told of the approval and its note.
#[test]
fn an_approved_gated_mac_task_is_started_at_once_on_the_mac() {
    let mut lab = lab(any_member);
    let plc_mac = lab.plc_mac.clone();
    let item = lab.gated("Deploy to the Mac", &[DEPLOY], true, Some(&plc_mac));
    let hive = lab.hive();
    let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    assert_eq!(lab.w.ask(&ask).for_hive, None, "the member's to answer");
    assert!(lab.claimer(&item).is_none(), "still gated while asked");

    let member = lab.w.member();
    let answered = lab.w.ok(member, answer(&ask, "p1", AnswerValue::Yes, "Only after 6pm"));
    assert!(lab.gate(&item).is_empty(), "ungated by the yes");
    let worker = dispatched(&answered, &item).expect("the hub starts it in the same change");
    assert_eq!(lab.claimer(&item), Some(worker.clone()));
    let row = lab.thread_row(&worker);
    assert_eq!(row.role.as_ref(), Some(&lab.workhorse));
    assert_eq!(row.pinned_place, Some(plc_mac.clone()));
    assert_eq!(row.place, Some(plc_mac.clone()));
    assert_eq!(row.target, Some(ExecTarget::Node { node: lab.mac.clone() }), "on the Mac, not the project's sandbox");
    let told = handoff(&lab, &worker);
    assert!(told.contains(ask.as_str()) && told.contains("Only after 6pm"), "{told}");

    // Its turn starts at the Mac's place, in no sandbox.
    let started = lab.w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    let row = lab.thread_row(&worker);
    assert_eq!(row.place, Some(plc_mac));
    assert!(!row.turn_in_sandbox, "{row:?}");
}

/// A worker's opening quotes the ask that approved its task, and its name is
/// for every thread to read: it is named by its task, given, never to be
/// bettered from that opening. One an older build named from it takes its
/// task's title back as the record opens, wherever that name went, once: a
/// title the task takes later is not the worker's. A worker told of no ask
/// keeps the name it was given.
#[test]
fn a_worker_is_named_by_its_task_never_from_the_ask_that_approved_it() {
    let (mut lab, path) = disk_lab("worker-name");
    let plc_mac = lab.plc_mac.clone();
    let item = lab.gated("Print the flyers", &[DEPLOY], true, Some(&plc_mac));
    let hive = lab.hive();
    let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let member = lab.w.member();
    let answered = lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, "Only by the quokka express"));
    let worker = dispatched(&answered, &item).expect("started");
    assert!(handoff(&lab, &worker).contains("quokka"), "the premise: its opening quotes the ask");
    let row = lab.thread_row(&worker);
    assert_eq!((row.title.as_str(), row.named_by), ("Print the flyers", NamedBy::Hive));

    // One whose ask is open again since: the choice beside its approval, which
    // started it and so stays, taken back.
    let undone = lab.gated("Post the flyers", &[DEPLOY], true, Some(&plc_mac));
    let reopened = lab.raise(&hive, &undone, Some(DEPLOY), vec![choice("p1"), approve("p2", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&reopened, "p1", pick("a"), ""));
    let answered = lab.w.ok(member.clone(), answer(&reopened, "p2", AnswerValue::Yes, "Only by the quokka post"));
    let poster = dispatched(&answered, &undone).expect("started");
    assert!(handoff(&lab, &poster).contains("quokka"), "the premise: its opening quotes the ask");

    // One with nothing to approve.
    let mut file = item_under(&lab.outcome, "Fold the flyers");
    file.holder = Some(Holder::Agent { role: Some(lab.workhorse.clone()) });
    file.auto_dispatch = Some(true);
    file.place = Some(plc_mac);
    let (plain, _) = lab.w.file(member.clone(), file);
    let other = lab.claimer(&plain).expect("started");

    // As an older build left both: named from their words, then by the model.
    let started = lab.w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for (thread, name) in [(&worker, "Quokka express flyers"), (&poster, "Quokka post flyers"), (&other, "Flyer folding")] {
        rusqlite::Connection::open(&path).unwrap().execute("UPDATE r_thread SET body = json_set(body, '$.named_by', 'auto') WHERE id = ?1", [thread.as_str()]).unwrap();
        let rename = Command::ThreadRename(ThreadRename { thread: thread.clone(), title: name.into() });
        lab.w.store.apply(&Envelope::new(format!("title-model:{thread}"), Actor::Hub, rename), lab.w.now).unwrap();
    }
    assert_eq!(lab.w.store.registration(&worker).unwrap().expect("registered").current_title, "Quokka express flyers", "the premise: its registration took it");
    lab.w.ok(member.clone(), take_back(&reopened, "p1"));
    assert_eq!(lab.w.store.find::<Ask>(reopened.as_str()).unwrap().unwrap().state, AskState::Open, "the premise: open again");
    for open in ["first", "again"] {
        lab.w.store = pill_record::SqliteStore::open(&path).unwrap();
        for (thread, name) in [(&worker, "Print the flyers"), (&poster, "Post the flyers"), (&other, "Flyer folding")] {
            assert_eq!(lab.thread_row(thread).title, name, "{open}");
        }
        assert_eq!(lab.w.store.registration(&worker).unwrap().unwrap().current_title, "Print the flyers", "{open}");
        let told: Vec<Event> = lab.w.store.events_since(Revision::ZERO).unwrap().into_iter().filter(|e| e.row.id == worker.as_str() && matches!(e.kind, EventKind::ThreadRegistered | EventKind::ThreadRenamed)).collect();
        let kept = format!("{told:?} {:?}", lab.w.store.registration_history(&worker).unwrap());
        assert!(!kept.to_lowercase().contains("quokka"), "{open}: {kept}");
        // The task is named otherwise after: its worker is not.
        rusqlite::Connection::open(&path).unwrap().execute("UPDATE r_item SET body = json_set(body, '$.title', 'Print the posters') WHERE id = ?1", [item.as_str()]).unwrap();
    }
}

// ------------------------------------------- 2. batch dispatch, legacy items

/// `item.batch dispatch` refuses a gated task until its ask is approved,
/// then starts it; one approved before gates were cleared on an answer
/// (its gate still on) is ungated as it is dispatched, or handed on.
#[test]
fn a_batch_dispatch_starts_an_approved_task_and_recovers_one_approved_before() {
    let (mut lab, path) = disk_lab("batch");
    let project = lab.project.clone();
    let hive = lab.hive();
    let member = lab.w.member();

    // Refused while gated, started once approved.
    let item = lab.gated("Deploy", &[DEPLOY], false, None);
    let refused = lab.w.ok(member.clone(), batch(&project, BatchAction::Dispatch, vec![item.clone()]));
    assert_eq!(results(&refused)[0].code.as_deref(), Some("gated"), "{:?}", results(&refused));
    let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let answered = lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&item).is_empty());
    assert_eq!(dispatched(&answered, &item), None, "off: Hive's to place");
    let went = lab.w.ok(member.clone(), batch(&project, BatchAction::Dispatch, vec![item.clone()]));
    assert!(results(&went)[0].ok, "{:?}", results(&went));
    assert!(lab.claimer(&item).is_some());

    // Approved before gates were cleared on an answer: its gate put back,
    // as such a row reads.
    let legacy = lab.gated("Deploy again", &[DEPLOY], false, None);
    let ask = lab.raise(&hive, &legacy, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
    self::legacy(&path, &legacy, &[DEPLOY]);
    assert_eq!(lab.gate(&legacy), vec![DEPLOY.to_owned()], "the premise: a legacy row");
    let went = lab.w.ok(member.clone(), batch(&project, BatchAction::Dispatch, vec![legacy.clone()]));
    assert!(results(&went)[0].ok, "{:?}", results(&went));
    assert!(lab.gate(&legacy).is_empty() && lab.claimer(&legacy).is_some());

    // And by a hand-on that lets the hub start it.
    let handed = lab.gated("Deploy once more", &[DEPLOY], false, None);
    let ask = lab.raise(&hive, &handed, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
    self::legacy(&path, &handed, &[DEPLOY]);
    let workhorse = lab.workhorse.clone();
    let held = lab.w.ok(member, hold(&handed, &workhorse, Some(true)));
    assert!(lab.gate(&handed).is_empty());
    assert!(dispatched(&held, &handed).is_some(), "started as it was handed on");
}

// --------------------------------------------------- 3. what never ungates

/// Only an approval of that gate, by who decides it, ungates: a no, words,
/// a choice, another gate's ask, one gate of two, or Hive's yes on a gate
/// the member decides leave the gate on and start nothing.
#[test]
fn nothing_but_the_deciders_approval_of_that_gate_ungates() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let member = lab.w.member();

    let no = lab.gated("Declined", &[DEPLOY], true, None);
    let ask = lab.raise(&hive, &no, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let applied = lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::No, ""));
    assert_eq!(lab.gate(&no), vec![DEPLOY.to_owned()], "a no");
    assert_eq!(dispatched(&applied, &no), None);

    let words = lab.gated("In words", &[DEPLOY], true, None);
    let ask = lab.raise(&hive, &words, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let applied = lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Text { text: "Maybe next week".into() }, ""));
    assert_eq!(lab.gate(&words), vec![DEPLOY.to_owned()], "words");
    assert_eq!(dispatched(&applied, &words), None);

    // An ask for the gate that no answer could lift it by is never raised.
    let chosen = lab.gated("A choice", &[DEPLOY], true, None);
    let text = || part("p1", serde_json::json!({ "kind": "text", "question": "When should it go out?" }));
    let optional = || NewPart { required: false, ..approve("p2", DEPLOY) };
    for (what, parts) in [
        ("a choice alone", vec![choice("p1")]),
        ("words alone", vec![text()]),
        ("a choice and words", vec![choice("p1"), NewPart { id: Some("p2".into()), ..text() }]),
        ("a choice and an approval that may be skipped", vec![choice("p1"), optional()]),
        ("a choice and one asked later that may be skipped", vec![choice("p1"), on_a(optional())]),
        // Answered by the first one's yes, with the other never answered.
        ("an approval and another that may be skipped", vec![approve("p1", DEPLOY), optional()]),
        ("an approval and another its yes asks that may be skipped", vec![approve("p1", DEPLOY), once_yes(optional())]),
    ] {
        raise_refused(&mut lab, &hive, &chosen, parts, what);
    }
    // A plain question about the item, for no gate, is; its answer lifts none.
    let ask = lab.raise(&hive, &chosen, None, vec![choice("p1")]);
    let applied = lab.w.ok(member.clone(), answer(&ask, "p1", pick("a"), ""));
    assert_eq!(lab.w.ask(&ask).state, AskState::Answered);
    assert_eq!(lab.gate(&chosen), vec![DEPLOY.to_owned()], "a choice alone");
    assert_eq!(dispatched(&applied, &chosen), None);

    let other = lab.gated("Another gate's ask", &[DEPLOY], true, None);
    let ask = lab.raise(&hive, &other, Some("spends"), vec![approve("p1", DEPLOY)]);
    let applied = lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert_eq!(lab.gate(&other), vec![DEPLOY.to_owned()], "an ask for another gate");
    assert_eq!(dispatched(&applied, &other), None);

    let both = lab.gated("Two gates", &[DEPLOY, "spends"], true, None);
    let ask = lab.raise(&hive, &both, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let applied = lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert_eq!(lab.gate(&both), vec!["spends".to_owned()], "one gate of two");
    assert_eq!(dispatched(&applied, &both), None);
    let ask = lab.raise(&hive, &both, Some("spends"), vec![approve("p1", "spends")]);
    let applied = lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&both).is_empty(), "and then the other");
    assert!(dispatched(&applied, &both).is_some());

    // A worker's approval with no gate named goes to Hive; Hive's yes never
    // ungates a gate the member decides.
    let project = lab.project.clone();
    let worker = lab.w.thread(Some(&project), "Getting it ready");
    let by_hive = lab.gated("Hive said yes", &[DEPLOY], true, None);
    let ask = lab.raise(&worker, &by_hive, None, vec![approve("p1", DEPLOY)]);
    let answerer = lab.w.ask(&ask).for_hive.expect("the premise: Hive's to answer");
    let applied = lab.w.ok(World::agent(&answerer), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert_eq!(lab.w.ask(&ask).state, AskState::Answered);
    assert_eq!(lab.gate(&by_hive), vec![DEPLOY.to_owned()], "Hive's yes on the member's gate");
    assert_eq!(dispatched(&applied, &by_hive), None);

    // A gate Hive decides: its yes ungates, and what it leaves the hub
    // starts as its turn ends.
    let reviewed = lab.gated("Hive decides", &["review"], true, None);
    let ask = lab.raise(&worker, &reviewed, Some("review"), vec![approve("p1", "review")]);
    let answerer = lab.w.ask(&ask).for_hive.expect("the premise: Hive's to answer");
    lab.w.ok(member, Command::ThreadSend(ThreadText { thread: answerer.clone(), text: "Answer the review".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let started = lab.w.hub(Command::HubTurnWanted(TurnWanted { thread: answerer.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    let applied = lab.w.ok(World::agent(&answerer), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&reviewed).is_empty(), "Hive decides it");
    assert_eq!(dispatched(&applied, &reviewed), None, "Hive places it mid-turn");
    let turn = lab.thread_row(&answerer).turn;
    let ended = lab.w.hub(Command::HubTurnEnd(TurnEnd { thread: answerer, turn, how: HowEnded::Completed, reason: None })).unwrap();
    assert!(dispatched(&ended, &reviewed).is_some() || lab.claimer(&reviewed).is_some(), "the hub starts what it left");
}

/// `part`, asked only once `p1` chose `a`.
fn on_a(mut part: NewPart) -> NewPart {
    part.when = Some(pill_proto::when::When::Selected { part: "p1".into(), option: "a".into() });
    part
}

fn pick(option: &str) -> AnswerValue {
    AnswerValue::Chosen { options: vec![option.into()] }
}

/// `by`'s ask for `item`'s `deploy` gate is refused as one that could never
/// lift it, and nothing is written. What it said.
fn raise_refused(lab: &mut Lab, by: &ThreadId, item: &ItemId, parts: Vec<NewPart>, what: &str) -> String {
    let said = raise_invalid(lab, by, item, parts, what);
    assert!(said.contains("`deploy` gate needs at least one required approval") && said.contains("no optional ones") && said.contains("omit `gate`"), "{what}: {said}");
    said
}

/// `by`'s ask for `item`'s `deploy` gate is refused as invalid, and nothing
/// is written: no ask, the item and the record's revision as they were.
/// What it said.
fn raise_invalid(lab: &mut Lab, by: &ThreadId, item: &ItemId, parts: Vec<NewPart>, what: &str) -> String {
    let (before, asks, rev) = (snapshot(&lab.w.item(item)), lab.w.store.all::<Ask>().unwrap().len(), lab.w.store.revision());
    let refused = lab.w.refused(World::agent(by), gate_ask(None, None, item, parts, Vec::new()));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{what}: {refused:?}");
    assert_eq!(lab.w.store.all::<Ask>().unwrap().len(), asks, "{what}: no ask made");
    assert_eq!(snapshot(&lab.w.item(item)), before, "{what}: the item is as it was");
    assert_eq!(lab.w.store.revision(), rev, "{what}: nothing was written");
    refused.to_string()
}

/// `part`, asked only once `of` chose `option`.
fn on_selected(of: &str, option: &str, mut part: NewPart) -> NewPart {
    part.when = Some(pill_proto::when::When::Selected { part: of.into(), option: option.into() });
    part
}

/// An approval asked only once an option is chosen that its choice or pick
/// does not have, or that a part of another kind could never choose, would
/// never be asked: the ask would be answered and the gate stay on. Refused
/// as it is raised, with nothing written; one naming an option that is
/// there lifts the gate.
#[test]
fn an_approval_waiting_on_an_option_that_is_not_there_is_never_raised() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let item = lab.gated("Roll it out", &[DEPLOY], true, None);
    let picks = || part("p1", serde_json::json!({ "kind": "pick", "question": "Which regions?", "from": ["Europe", "Asia"] }));
    let text = part("p1", serde_json::json!({ "kind": "text", "question": "When should it go out?" }));
    let go = || approve("p2", DEPLOY);
    for (what, parts, named) in [
        ("an option the choice does not have", vec![choice("p1"), on_selected("p1", "ship", go())], ["`p2`", "`p1`", "`ship`"]),
        ("an option's label", vec![choice("p1"), on_selected("p1", "Ship", go())], ["`p2`", "`p1`", "`Ship`"]),
        ("an entry the pick does not have", vec![picks(), on_selected("p1", "Africa", go())], ["`p2`", "`p1`", "`Africa`"]),
        ("a text part", vec![text, on_selected("p1", "a", go())], ["`p2`", "`p1`", "`text`"]),
        ("an approval", vec![approve("p1", DEPLOY), on_selected("p1", "yes", go())], ["`p2`", "`p1`", "`approve`"]),
    ] {
        let said = raise_invalid(&mut lab, &hive, &item, parts, what);
        assert!(named.iter().all(|name| said.contains(name)), "{what}: {said}");
    }
    // Inside a join too, beside a condition that is sound.
    let mut nested = go();
    nested.when = Some(
        serde_json::from_value(serde_json::json!({ "any": [{ "selected": { "part": "p1", "option": "a" } }, { "not": { "selected": { "part": "p1", "option": "ship" } } }] })).unwrap(),
    );
    let said = raise_invalid(&mut lab, &hive, &item, vec![choice("p1"), nested], "nested");
    assert!(said.contains("`ship`"), "{said}");

    let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![picks(), on_selected("p1", "Europe", go())]);
    let member = lab.w.member();
    lab.w.ok(member.clone(), answer(&ask, "p1", pick("Europe"), ""));
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "picked, not approved");
    lab.w.ok(member, answer(&ask, "p2", AnswerValue::Yes, ""));
    assert!(lab.gate(&item).is_empty(), "the pick asked the approval, whose yes lifted the gate");
}

/// An open ask is never changed so that a part waits on an option no longer
/// there: refused, the ask is as it was. The part that waits on it changed
/// in the same update, it goes through.
#[test]
fn an_update_never_drops_an_option_a_part_still_waits_on() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let item = lab.gated("Roll it out", &[DEPLOY], true, None);
    let ask = lab.raise(&hive, &item, None, vec![choice("p1"), on_a(part("p2", serde_json::json!({ "kind": "text", "question": "Which hour?" })))]);
    let update = |parts: Vec<NewPart>| -> Command {
        Command::AskUpdate(serde_json::from_value(serde_json::json!({ "ask": ask, "reason": "The first build was dropped", "replace_parts": parts })).expect("an update"))
    };
    // Its options are `b` and `c` now: `a` is gone.
    let mut without_a = choice("p1");
    if let PartSpec::Choice { options, .. } = &mut without_a.spec {
        options[0].id = "c".into();
    }
    let (before, rev) = (lab.w.ask(&ask), lab.w.store.revision());
    let refused = lab.w.refused(World::agent(&hive), update(vec![without_a.clone()]));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    let said = refused.to_string();
    assert!(said.contains("`p2`") && said.contains("`p1`") && said.contains("`a`"), "{said}");
    assert_eq!(lab.w.ask(&ask), before, "the ask is as it was");
    assert_eq!(lab.w.store.revision(), rev, "nothing was written");

    let follow = on_selected("p1", "c", part("p2", serde_json::json!({ "kind": "text", "question": "Which hour?" })));
    lab.w.ok(World::agent(&hive), update(vec![without_a, follow]));
    assert_ne!(lab.w.ask(&ask), before, "both changed together");
}

/// Refused for a part that acts and may be skipped, whatever its kind: the
/// refusal names that part and its kind, never the required one, and says
/// every kind that acts.
#[test]
fn a_gates_refusal_names_the_optional_part_that_acts() {
    let mut lab = lab(any_member);
    // One whose role drafts outward: any other's draft is refused for that.
    let press = lab.w.role("press", |role| role.drafts_outward = true);
    let project = lab.project.clone();
    let asker = lab.w.thread_in(&project, &press, "The release");
    let item = lab.gated("Roll it out", &[DEPLOY], true, None);
    let mut acting = 0;
    for kind in PartKind::ALL {
        let mut optional = part("p2", kind.example());
        if !optional.spec.acts() {
            continue;
        }
        acting += 1;
        optional.required = false;
        let kind = kind.as_str();
        let said = raise_refused(&mut lab, &asker, &item, vec![approve("p1", DEPLOY), optional], kind);
        assert!(said.contains(&format!("part `p2` (`{kind}`)")), "{kind}: {said}");
        assert!(!said.contains("part `p1`"), "{kind}: {said}");
        // With none that acts at all, no part is named, but every kind is.
        let said = raise_refused(&mut lab, &asker, &item, vec![choice("p1")], "a choice alone");
        assert!(said.contains(&format!("`{kind}`")) && !said.contains("optional here"), "{kind}: {said}");
    }
    assert_eq!(acting, 8, "each kind that acts was tried");
}

/// A choice with an approval asked only once it picks going ahead: putting
/// it off ends the ask and leaves the item gated, never claimed or started;
/// going ahead asks the approval, whose yes lifts the gate. The hub then
/// starts the item, or leaves it to whoever claims it.
#[test]
fn a_choice_then_the_approval_it_asks_for_ungates_only_on_the_yes() {
    for auto in [true, false] {
        let mut lab = lab(any_member);
        let project = lab.project.clone();
        let workhorse = lab.workhorse.clone();
        let hive = lab.hive();
        let worker = lab.worker("Getting it ready");
        let member = lab.w.member();
        let item = lab.gated("Roll it out", &[DEPLOY], auto, None);
        let parts = || vec![choice("p1"), on_a(approve("p2", DEPLOY))];

        let put_off = lab.raise(&hive, &item, Some(DEPLOY), parts());
        let applied = lab.w.ok(member.clone(), answer(&put_off, "p1", pick("b"), ""));
        assert_eq!(lab.w.ask(&put_off).state, AskState::Answered, "put off: nothing more is asked");
        assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "put off");
        assert_eq!(dispatched(&applied, &item), None, "put off");
        refused_cleanly(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, GATED, "a claim once put off");
        refused_cleanly(&mut lab, World::agent(&hive), start_on(&project, &workhorse, &item, "Roll it out"), &item, GATED, "a start once put off");

        let ahead = lab.raise(&hive, &item, Some(DEPLOY), parts());
        let applied = lab.w.ok(member.clone(), answer(&ahead, "p1", pick("a"), ""));
        assert_eq!(lab.w.ask(&ahead).state, AskState::Open, "the approval is asked now");
        assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "chosen, not approved");
        assert_eq!(dispatched(&applied, &item), None, "chosen, not approved");
        let applied = lab.w.ok(member, answer(&ahead, "p2", AnswerValue::Yes, ""));
        let ask = lab.w.ask(&ahead);
        assert_eq!(ask.state, AskState::Answered);
        assert!(used(&ask, "p2").is_some(), "the yes lifted the gate");
        assert!(lab.gate(&item).is_empty(), "approved");
        if auto {
            let started = dispatched(&applied, &item).expect("the hub starts it in the same change");
            assert_eq!(lab.claimer(&item), Some(started));
        } else {
            assert_eq!(dispatched(&applied, &item), None, "off: left to be claimed");
            lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
            assert_eq!(lab.claimer(&item), Some(worker));
        }
    }
}

/// A choice and an approval asked side by side: the approval alone decides
/// the gate, whatever was chosen.
#[test]
fn a_choice_beside_an_approval_ungates_on_the_approvals_yes_alone() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let member = lab.w.member();
    for (value, lifts) in [(AnswerValue::Yes, true), (AnswerValue::No, false)] {
        let item = lab.gated("Which build, and may it go", &[DEPLOY], true, None);
        let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![choice("p1"), approve("p2", DEPLOY)]);
        let applied = lab.w.ok(member.clone(), answer(&ask, "p1", pick("a"), ""));
        assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "chosen, not approved");
        assert_eq!(dispatched(&applied, &item), None, "chosen, not approved");
        let applied = lab.w.ok(member.clone(), answer(&ask, "p2", value, ""));
        assert_eq!(lab.w.ask(&ask).state, AskState::Answered);
        assert_eq!(lab.gate(&item).is_empty(), lifts, "lifted only by a yes");
        assert_eq!(dispatched(&applied, &item).is_some(), lifts, "started only by a yes");
    }
}

/// Across a sealed wall, an ask for a gated item's gate that could never
/// lift it reads as one on no item at all: the refusal never says the item
/// is there, or gated.
#[test]
fn a_sealed_items_gate_is_never_told_by_a_refused_ask() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let member = lab.w.member();
    let vault: CompartmentId = made(&lab.w.ok(member.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    lab.w.ok(member, Command::ProjectSetCompartment(ProjectSetCompartment { project, compartment: Some(vault) }));
    let sealed = lab.gated("Deploy the client's build", &[DEPLOY], false, None);
    let ghost: ItemId = GHOST_ITEM.parse().unwrap();
    let home = lab.w.thread(None, "Setting up");
    let (asks, rev) = (lab.w.store.all::<Ask>().unwrap().len(), lab.w.store.revision());
    let kept = lab.w.refused(World::agent(&home), gate_ask(None, None, &sealed, vec![choice("p1")], Vec::new()));
    let missing = lab.w.refused(World::agent(&home), gate_ask(None, None, &ghost, vec![choice("p1")], Vec::new()));
    assert!(matches!(&kept, Rejected::NotFound { row } if row.id == sealed.as_str()), "{kept:?}");
    assert_eq!(
        format!("{kept} | {kept:?}").replace(sealed.as_str(), "<id>"),
        format!("{missing} | {missing:?}").replace(GHOST_ITEM, "<id>"),
        "an ask on a sealed gated item and on a missing one read apart"
    );
    assert_eq!((lab.w.store.all::<Ask>().unwrap().len(), lab.w.store.revision()), (asks, rev), "nothing was written");
}

/// A gate one member decides is ungated only by that member's yes: never
/// by Hive's.
#[test]
fn a_gate_one_member_decides_is_ungated_only_by_their_yes() {
    let mut lab = lab(|w| Decides::Ask { member: Some(w.owner.clone()) });
    let project = lab.project.clone();
    let worker = lab.w.thread(Some(&project), "Getting it ready");
    let by_hive = lab.gated("Hive said yes", &[DEPLOY], true, None);
    let ask = lab.raise(&worker, &by_hive, None, vec![approve("p1", DEPLOY)]);
    let answerer = lab.w.ask(&ask).for_hive.expect("the premise: a worker's ask naming no gate is Hive's to answer");
    lab.w.ok(World::agent(&answerer), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert_eq!(lab.w.ask(&ask).state, AskState::Answered);
    assert_eq!(lab.gate(&by_hive), vec![DEPLOY.to_owned()], "Hive's yes");
    assert!(lab.claimer(&by_hive).is_none());
    let hive = lab.hive();
    let theirs = lab.gated("Their yes", &[DEPLOY], true, None);
    let ask = lab.raise(&hive, &theirs, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let member = lab.w.member();
    let applied = lab.w.ok(member, answer(&ask, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&theirs).is_empty(), "the named member's yes");
    assert!(dispatched(&applied, &theirs).is_some());
}

// ------------------------------------- 4. standing approvals, a combined wait

/// `always` ungates and starts it, as a yes does; so does a standing
/// approval added for the gate, which answers the open ask; and a task
/// that both is gated and waits on the ask's answer goes in one step.
#[test]
fn always_a_standing_approval_and_a_wait_on_the_ask_each_start_it() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let member = lab.w.member();
    let project = lab.project.clone();

    let always = lab.gated("Always", &[DEPLOY], true, None);
    let ask = lab.raise(&hive, &always, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let applied = lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Always { limits: Limits::default() }, ""));
    assert!(lab.gate(&always).is_empty());
    assert!(dispatched(&applied, &always).is_some());

    // A fresh lab: no standing approval for `deploy` there yet.
    let mut lab = self::lab(any_member);
    let hive = lab.hive();
    let project_b = lab.project.clone();
    let ruled = lab.gated("By a rule", &[DEPLOY], true, None);
    let ask = lab.raise(&hive, &ruled, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let owner = lab.w.owner.clone();
    let now = lab.w.now;
    let added = lab.w.ok(
        lab.w.member(),
        Command::RuleAdd(RuleAdd {
            id: None,
            scope: Scope::Project { project: project_b.clone() },
            role: None,
            text: "Deploys need no ask".into(),
            origin: Some(Origin { member: owner, words: "Deploys need no ask.".into(), at: now, said_in: None, thread: None }),
            kind: RuleKind::Standing { standing: Standing { gate: DEPLOY.into(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false } },
            private: false,
            answers: Vec::new(),
            replaces: Vec::new(),
        }),
    );
    assert_eq!(lab.w.ask(&ask).state, AskState::Withdrawn, "the rule answers it");
    assert!(lab.gate(&ruled).is_empty());
    assert!(dispatched(&added, &ruled).is_some());
    let _ = project;

    // Gated and waiting on the ask's answer: both lift in one step.
    let waits = lab.gated("Gated and waiting", &["spends"], true, None);
    let ask = lab.raise(&hive, &waits, Some("spends"), vec![approve("p1", "spends")]);
    lab.w.ok(
        lab.w.member(),
        Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: waits.clone() }, on: WaitOn::Event { pattern: format!("ask.answered:{ask}") }, why: "Goes on once approved.".into(), stuck_after: None }),
    );
    assert!(lab.w.item(&waits).open_waits().next().is_some(), "the premise: it waits");
    let applied = lab.w.ok(lab.w.member(), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&waits).is_empty());
    assert!(lab.w.item(&waits).open_waits().next().is_none());
    assert!(dispatched(&applied, &waits).is_some(), "started in the same change");
}

// ------------------------------------------------- 5. where it runs, held

/// A Hive in the project's cloud sandbox starts a worker on a Mac-placed
/// task on the Mac; a thread inside an Isolated VM never names the Mac's
/// place to get out of it, nor dispatches or hands on such a task; a
/// project whose threads run in an Isolated VM keeps its workers there.
#[test]
fn a_mac_placed_task_runs_on_the_mac_and_never_takes_a_thread_out_of_its_vm() {
    let mut lab = lab(any_member);
    vm_ready(&mut lab.w, &lab.mac.clone());
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let plc_mac = lab.plc_mac.clone();
    let on_mac = ExecTarget::Node { node: lab.mac.clone() };
    let mac_vm = ExecTarget::Vm { node: lab.mac.clone() };
    let hive = lab.hive();

    // Hive, in the project's sandbox, starts it on the Mac.
    let task = lab.gated("Sign on the Mac", &[], false, Some(&plc_mac));
    let mut create = new_thread(Some(&project), "Sign on the Mac");
    create.role = Some(workhorse.clone());
    create.place = Some(plc_mac.clone());
    create.claim_item = Some(task.clone());
    let worker: ThreadId = made(&lab.w.ok(World::agent(&hive), Command::ThreadCreate(create)));
    let row = lab.thread_row(&worker);
    assert_eq!((row.target.clone(), row.pinned_place.clone()), (Some(on_mac.clone()), Some(plc_mac.clone())));

    // A thread inside an Isolated VM.
    let boxed = lab.w.thread(Some(&project), "Boxed");
    lab.w.ok(lab.w.member(), set_thread(&boxed, Some(mac_vm.clone())));
    let mut create = new_thread(Some(&project), "Out through the place");
    create.place = Some(plc_mac.clone());
    let refused = lab.w.refused(World::agent(&boxed), Command::ThreadCreate(create));
    assert!(refused.to_string().contains(VM_CONFINED), "{refused}");

    // A Hive inside an Isolated VM: neither dispatched nor handed on.
    let boxed_hive = lab.w.discussion(&project, "Hive in a VM");
    lab.w.ok(lab.w.member(), set_thread(&boxed_hive, Some(mac_vm.clone())));
    let placed = lab.gated("Placed on the Mac", &[], false, Some(&plc_mac));
    vm_confined(lab.w.send(World::agent(&boxed_hive), batch(&project, BatchAction::Dispatch, vec![placed.clone()])));
    assert!(lab.claimer(&placed).is_none());
    vm_confined(lab.w.send(World::agent(&boxed_hive), hold(&placed, &workhorse, None)));

    // A project whose threads run in the Mac's Isolated VM keeps its
    // workers there, place or no place.
    let mut lab = self::lab(any_member);
    vm_ready(&mut lab.w, &lab.mac.clone());
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let plc_mac = lab.plc_mac.clone();
    let mac_vm = ExecTarget::Vm { node: lab.mac.clone() };
    lab.w.ok(lab.w.member(), Command::ProjectSetTarget(ProjectSetTarget { project: project.clone(), target: Some(mac_vm) }));
    let mut file = item_under(&lab.outcome, "In the VM");
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.auto_dispatch = Some(true);
    file.place = Some(plc_mac.clone());
    let member = lab.w.member();
    let (in_vm, filed) = lab.w.file(member, file);
    let _ = filed;
    let worker = lab.claimer(&in_vm).expect("started");
    assert_eq!(lab.thread_row(&worker).target, None, "runs where the project's threads run: its VM");
}

/// A contact's conversation, pinned to an isolated sandbox, never starts a
/// thread on a machine by naming its place.
#[test]
fn a_contacts_conversation_never_names_a_machines_place_to_start_one_there() {
    const SENDBLUE: &str = "dev.pill.sendblue";
    let mut lab = lab(any_member);
    lab.w.ok(lab.w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some(ExecTarget::SandboxAuto) }));
    let home = lab.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let at = |kind: &str, address: &str| ChannelAddress { kind: kind.into(), address: address.into() };
    lab.w
        .hub(Command::HubPluginBuiltIn(PluginInstall {
            id: SENDBLUE.into(),
            name: "iMessage".into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: format!("sha256:{}", SENDBLUE.len()),
            source: PluginSource::BuiltIn,
            package: format!("/hub/plugins/{SENDBLUE}"),
            permissions: PluginPermissions::default(),
            offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
        }))
        .unwrap();
    lab.w.ok(
        lab.w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", "+15550100")), ..ChannelAdd::default() }),
    );
    let phone = "+15550111";
    lab.w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", phone), "hi it's Maya", 1)));
    let request = lab.w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == phone).expect("their request").id;
    let contact: ContactId = made(&lab.w.ok(
        lab.w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::ReadOnly),
            runs_at: Some(RunsAt::Sandbox(home)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    let maya = lab.w.store.all::<Thread>().unwrap().into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).expect("their conversation").id;
    let before = lab.w.store.all::<Thread>().unwrap().len();
    let mut create = new_thread(None, "On the Mac");
    create.place = Some(lab.plc_mac.clone());
    lab.w.refused(World::agent(&maya), Command::ThreadCreate(create));
    assert_eq!(lab.w.store.all::<Thread>().unwrap().len(), before, "no thread made");
}

// ------------------------------------- 6. an approval that lifted a gate, used

fn part(id: &str, spec: serde_json::Value) -> NewPart {
    NewPart { id: Some(id.into()), spec: serde_json::from_value(spec).unwrap(), required: true, recommended: None, on: None, blocks: Vec::new(), when: None }
}

fn used(ask: &Ask, part: &str) -> Option<Millis> {
    ask.parts.iter().find(|p| p.id == part).and_then(|p| p.answer.as_ref()).and_then(|given| given.used)
}

fn take_back(ask: &AskId, part: &str) -> Command {
    Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: part.into() })
}

/// The approval that lifted a gate is used: never taken back with the gate
/// off and its worker started. A draft's or a spend's answer on the same
/// ask is used only as it is sent or paid, so it is left unused.
#[test]
fn an_approval_that_lifted_a_gate_is_used_and_never_taken_back() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    // A role that may draft what goes outside raises it.
    let press = lab.w.role("press", |role| role.drafts_outward = true);
    let announcer = lab.w.thread_in(&project, &press, "Announcing the build");
    let member = lab.w.member();
    let item = lab.gated("Deploy and announce", &[DEPLOY], true, None);
    let parts = vec![
        approve("p1", DEPLOY),
        part("p2", serde_json::json!({ "kind": "draft", "recipient": "Dana Reyes", "text": "The build is out." })),
        part("p3", serde_json::json!({ "kind": "spend", "vendor": "Example Shop", "item": "Signing certificate", "amount": 2500, "currency": "USD", "how_often": "once" })),
    ];
    let ask = lab.raise(&announcer, &item, Some(DEPLOY), parts);
    lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
    lab.w.ok(member.clone(), answer(&ask, "p2", AnswerValue::Yes, ""));
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "the premise: not every part is answered yet");
    let applied = lab.w.ok(member.clone(), answer(&ask, "p3", AnswerValue::Yes, ""));
    assert!(lab.gate(&item).is_empty());
    assert!(dispatched(&applied, &item).is_some());

    let row = lab.w.ask(&ask);
    assert_eq!(used(&row, "p1"), Some(lab.w.now), "the approval lifted the gate");
    assert_eq!(used(&row, "p2"), None, "a draft is used as it is sent");
    assert_eq!(used(&row, "p3"), None, "a spend is used as it is paid");
    let refused = lab.w.refused(member, take_back(&ask, "p1"));
    assert!(refused.to_string().contains("used"), "{refused}");
    assert!(lab.gate(&item).is_empty() && lab.claimer(&item).is_some(), "the gate stays off");
}

// ------------------------------------------ 7. the newest answer decides

/// An older yes never outweighs a newer no on the same item and gate: not
/// as it is answered, dispatched or handed on.
#[test]
fn an_older_yes_never_outweighs_a_newer_no() {
    let (mut lab, path) = disk_lab("newest");
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let member = lab.w.member();

    let item = lab.gated("Deploy", &[DEPLOY], false, None);
    let yes = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&yes, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&item).is_empty(), "the premise: the yes lifted it");
    regate(&path, &item, &[DEPLOY]);

    // Asked again, the member says no: the gate stays on.
    lab.w.pass(60_000);
    let no = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&no, "p1", AnswerValue::No, "Not this week"));
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "the newer no");

    let refused = lab.w.ok(member.clone(), batch(&project, BatchAction::Dispatch, vec![item.clone()]));
    assert_eq!(results(&refused)[0].code.as_deref(), Some("gated"), "{:?}", results(&refused));
    let held = lab.w.ok(member.clone(), hold(&item, &workhorse, Some(true)));
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "handed on");
    assert_eq!(dispatched(&held, &item), None);

    // Asked once more, a yes newer than the no lifts it.
    lab.w.pass(60_000);
    let again = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member, answer(&again, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&item).is_empty(), "the newest yes");
}

// ------------------------------- 8. a standing approval's lift, a use of it

fn standing_rule(lab: &Lab, scope: Scope, role: Option<RoleId>, limits: Limits, never: Vec<ThingId>) -> Command {
    standing_rule_with(lab, scope, role, limits, never, false, false)
}

fn standing_rule_with(lab: &Lab, scope: Scope, role: Option<RoleId>, limits: Limits, never: Vec<ThingId>, per_thing: bool, notice_after_use: bool) -> Command {
    let owner = lab.w.owner.clone();
    Command::RuleAdd(RuleAdd {
        id: None,
        scope,
        role,
        text: "Deploys need no ask".into(),
        origin: Some(Origin { member: owner, words: "Deploys need no ask.".into(), at: lab.w.now, said_in: None, thread: None }),
        kind: RuleKind::Standing { standing: Standing { gate: DEPLOY.into(), limits, per_thing, never, notice_after_use } },
        private: false,
        answers: Vec::new(),
        replaces: Vec::new(),
    })
}

fn deploy_rule(lab: &Lab) -> Rule {
    lab.w.store.all::<Rule>().unwrap().into_iter().find(|r| r.state == RuleState::Active && r.standing().is_some_and(|s| s.gate == DEPLOY)).expect("the standing approval")
}

/// An `always` that lifts another item's gate (through the open ask it
/// answers) uses the rule it made again: the rule's uses count it, and the
/// `always` is never taken back while the gate it lifted stays off.
#[test]
fn a_standing_approval_that_lifts_a_gate_is_used_and_its_always_stays() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let member = lab.w.member();
    let other = lab.gated("Deploy the other build", &[DEPLOY], true, None);
    let open = lab.raise(&hive, &other, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    // An ask about an item with no gate: its own `always` lifts none, and
    // so is not used as it is answered.
    let ungated = lab.gated("Nothing gated", &[], false, None);
    let general = lab.raise(&hive, &ungated, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let applied = lab.w.ok(member.clone(), answer(&general, "p1", AnswerValue::Always { limits: Limits::default() }, ""));
    assert_eq!(lab.w.ask(&open).state, AskState::Withdrawn, "the rule answers it");
    assert!(lab.gate(&other).is_empty());
    assert!(dispatched(&applied, &other).is_some());
    assert_eq!(used(&lab.w.ask(&general), "p1"), None, "the premise: its own answer was not used");

    let rule = deploy_rule(&lab);
    assert_eq!(rule.uses, 2, "its first use, and the gate it lifted");
    let uses = lab.w.store.rule_uses(&rule.id).unwrap();
    assert!(uses.iter().any(|u| u.item.as_ref() == Some(&other)), "{uses:?}");
    let refused = lab.w.refused(member, take_back(&general, "p1"));
    assert!(refused.to_string().contains("used again"), "{refused}");
    assert_eq!(deploy_rule(&lab).state, RuleState::Active);
}

/// A standing approval lifts a gate only where it holds: never for an item
/// held for a role it is not for, after it has ended, beyond how often it
/// may be used, on a thing it never covers, or in a project it is not for.
#[test]
fn a_standing_approval_lifts_no_gate_where_it_does_not_hold() {
    // For another role.
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let project = lab.project.clone();
    let hive_role = lab.w.project_role(&project, ProjectRole::Hive);
    let item = lab.gated("For the workhorse", &[DEPLOY], true, None);
    lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let add = standing_rule(&lab, Scope::Project { project: project.clone() }, Some(hive_role), Limits::default(), Vec::new());
    lab.w.ok(lab.w.member(), add);
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "a rule for Hive's role, an item for the workhorse");
    assert!(lab.claimer(&item).is_none());
    assert_eq!(deploy_rule(&lab).uses, 0);

    // Ended.
    let mut lab = self::lab(any_member);
    let hive = lab.hive();
    let project = lab.project.clone();
    let item = lab.gated("After it ended", &[DEPLOY], true, None);
    lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let ended = Limits { ends_at: Some(lab.w.now - 1), ..Limits::default() };
    let add = standing_rule(&lab, Scope::Project { project: project.clone() }, None, ended, Vec::new());
    lab.w.ok(lab.w.member(), add);
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "an ended approval");
    assert!(lab.claimer(&item).is_none());

    // At most once a day: one of two lifts.
    let mut lab = self::lab(any_member);
    let hive = lab.hive();
    let project = lab.project.clone();
    let first = lab.gated("First", &[DEPLOY], false, None);
    let second = lab.gated("Second", &[DEPLOY], false, None);
    lab.raise(&hive, &first, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.raise(&hive, &second, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let once = Limits { at_most: Some(AtMost { count: 1, period: 24 * 60 * 60_000 }), ..Limits::default() };
    let add = standing_rule(&lab, Scope::Project { project: project.clone() }, None, once, Vec::new());
    lab.w.ok(lab.w.member(), add);
    let lifted = [&first, &second].iter().filter(|item| lab.gate(item).is_empty()).count();
    assert_eq!(lifted, 1, "at most once: {:?} / {:?}", lab.gate(&first), lab.gate(&second));
    assert_eq!(deploy_rule(&lab).uses, 1);

    // A thing it never covers.
    let mut lab = self::lab(any_member);
    let hive = lab.hive();
    let project = lab.project.clone();
    let mut file = item_under(&lab.outcome, "On the vault's pull request");
    file.holder = Some(Holder::Agent { role: Some(lab.workhorse.clone()) });
    file.auto_dispatch = Some(true);
    file.gate = vec![DEPLOY.to_owned()];
    file.things = vec![about("git.example/vault/pull/7")];
    let member = lab.w.member();
    let (item, _) = lab.w.file(member, file);
    let thing = lab.w.store.all::<ItemThing>().unwrap().into_iter().find(|l| l.item == item).expect("its thing").thing;
    lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let add = standing_rule(&lab, Scope::Project { project: project.clone() }, None, Limits::default(), vec![thing]);
    lab.w.ok(lab.w.member(), add);
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "a thing it never covers");
    assert!(lab.claimer(&item).is_none());

    // Another project's.
    let mut lab = self::lab(any_member);
    let hive = lab.hive();
    let elsewhere = lab.w.project("Elsewhere");
    let item = lab.gated("In the lab", &[DEPLOY], true, None);
    let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let add = standing_rule(&lab, Scope::Project { project: elsewhere }, None, Limits::default(), Vec::new());
    lab.w.ok(lab.w.member(), add);
    assert_eq!(lab.w.ask(&ask).state, AskState::Open, "not its project's ask");
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "another project's approval");
}

// ------------------------------------ 9. legacy gates, read with a new answer

/// A gate approved before the hub cleared gates on an answer lifts with a
/// sibling gate approved now, in the one answer that starts it; and a
/// batch hand-on that turns the hub's starting on recovers one too.
#[test]
fn legacy_gates_lift_with_a_fresh_answer_and_a_batch_hand_on() {
    let (mut lab, path) = disk_lab("legacy");
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let member = lab.w.member();

    let item = lab.gated("Deploy and pay", &[DEPLOY, "spends"], true, None);
    let first = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&first, "p1", AnswerValue::Yes, ""));
    assert_eq!(lab.gate(&item), vec!["spends".to_owned()]);
    legacy(&path, &item, &[DEPLOY, "spends"]);
    let then = lab.raise(&hive, &item, Some("spends"), vec![approve("p1", "spends")]);
    let applied = lab.w.ok(member.clone(), answer(&then, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&item).is_empty(), "both lift: {:?}", lab.gate(&item));
    assert!(dispatched(&applied, &item).is_some(), "started in the same change");

    let held = lab.gated("Held back", &[DEPLOY], false, None);
    let ask = lab.raise(&hive, &held, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
    legacy(&path, &held, &[DEPLOY]);
    let mut hand_on = batch(&project, BatchAction::Hold, vec![held.clone()]);
    if let Command::ItemBatch(b) = &mut hand_on {
        b.role = Some(workhorse);
        b.auto_dispatch = Some(true);
    }
    let applied = lab.w.ok(member, hand_on);
    assert!(results(&applied)[0].ok, "{:?}", results(&applied));
    assert!(lab.gate(&held).is_empty(), "handed on in a batch");
    assert!(dispatched(&applied, &held).is_some(), "and started");
}

// ------------------------------------------------- 10. more never ungates

/// An approval of another item, a yes that lapsed, and a gate a role
/// decides answered by a thread in another role lift nothing; that role's
/// yes, or a member's, does.
#[test]
fn another_items_yes_a_lapsed_yes_and_another_roles_yes_never_ungate() {
    let (mut lab, path) = disk_lab("never");
    let project = lab.project.clone();
    let hive = lab.hive();
    let member = lab.w.member();

    // Another item's approval.
    let approved = lab.gated("Approved", &[DEPLOY], false, None);
    let waiting = lab.gated("Waiting", &[DEPLOY], false, None);
    let ask = lab.raise(&hive, &approved, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&approved).is_empty());
    assert_eq!(lab.gate(&waiting), vec![DEPLOY.to_owned()], "another item's yes");
    let refused = lab.w.ok(member.clone(), batch(&project, BatchAction::Dispatch, vec![waiting.clone()]));
    assert_eq!(results(&refused)[0].code.as_deref(), Some("gated"), "{:?}", results(&refused));

    // A yes that lapsed.
    let lapsed = lab.gated("Lapsed", &[DEPLOY], false, None);
    let ask = lab.raise(&hive, &lapsed, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
    legacy(&path, &lapsed, &[DEPLOY]);
    lapse(&path, &ask);
    let refused = lab.w.ok(member.clone(), batch(&project, BatchAction::Dispatch, vec![lapsed.clone()]));
    assert_eq!(results(&refused)[0].code.as_deref(), Some("gated"), "a lapsed yes: {:?}", results(&refused));

    // A gate the release role decides: Hive's yes is another role's.
    let release = lab.w.role("release", |role| role.may_decide = vec![DEPLOY.into()]);
    let hive_role = lab.w.project_role(&project, ProjectRole::Hive);
    let mut gates = default_gates();
    gates.push(Gate { name: DEPLOY.into(), decides: Decides::Role { role: release } });
    lab.w.ok(member.clone(), Command::ProjectSetGates(ProjectSetGates { project: project.clone(), gates }));
    let worker = lab.w.thread(Some(&project), "Getting it ready");
    let by_role = lab.gated("The release role decides", &[DEPLOY], false, None);
    let ask = lab.raise(&worker, &by_role, None, vec![approve("p1", DEPLOY)]);
    let answerer = lab.w.ask(&ask).for_hive.expect("the premise: Hive's to answer");
    assert_eq!(lab.thread_row(&answerer).role.as_ref(), Some(&hive_role), "the premise: Hive's role");
    lab.w.ok(World::agent(&answerer), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert_eq!(lab.w.ask(&ask).state, AskState::Answered);
    assert_eq!(lab.gate(&by_role), vec![DEPLOY.to_owned()], "another role's yes");

    // Handed to Hive's role, which may decide it: Hive's yes lifts it.
    lab.w.ok(
        member.clone(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: hive_role.clone(),
            name: None,
            model: None,
            harness: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: Some(vec![DEPLOY.into()]),
            may_use: None,
            drafts_outward: None,
            asks_first: None,
            at_once: None,
            compact: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    );
    let mut gates = default_gates();
    gates.push(Gate { name: DEPLOY.into(), decides: Decides::Role { role: hive_role } });
    lab.w.ok(member.clone(), Command::ProjectSetGates(ProjectSetGates { project: project.clone(), gates }));
    let by_hive = lab.gated("Hive's role decides", &[DEPLOY], false, None);
    let ask = lab.raise(&worker, &by_hive, None, vec![approve("p1", DEPLOY)]);
    let answerer = lab.w.ask(&ask).for_hive.expect("the premise: Hive's to answer");
    lab.w.ok(World::agent(&answerer), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&by_hive).is_empty(), "the deciding role's yes");

    // A member's yes decides a role's gate too.
    let theirs = lab.gated("The member says yes", &[DEPLOY], false, None);
    let ask = lab.raise(&hive, &theirs, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member, answer(&ask, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&theirs).is_empty(), "the member's yes");
}

// ---------------------------------------- 11. one place, never two

/// A thread named to run at one machine's place never claims a task that
/// must run at another's.
#[test]
fn a_thread_at_one_place_never_claims_a_task_pinned_to_another() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let plc_mac = lab.plc_mac.clone();
    let mini = pair(&mut lab.w, "Mac mini", 2);
    let plc_mini = place_of(&lab.w, &mini);
    let hive = lab.hive();
    let task = lab.gated("Sign on the MacBook", &[], false, Some(&plc_mac));
    let before = lab.w.store.all::<Thread>().unwrap().len();
    let mut create = new_thread(Some(&project), "Sign on the mini");
    create.role = Some(workhorse.clone());
    create.place = Some(plc_mini);
    create.claim_item = Some(task.clone());
    let refused = lab.w.refused(World::agent(&hive), Command::ThreadCreate(create));
    assert!(refused.to_string().contains("must run at place"), "{refused}");
    assert_eq!(lab.w.store.all::<Thread>().unwrap().len(), before, "no thread made");
    assert!(lab.claimer(&task).is_none());

    // At its own place, it is.
    let mut create = new_thread(Some(&project), "Sign on the MacBook");
    create.role = Some(workhorse);
    create.place = Some(plc_mac);
    create.claim_item = Some(task.clone());
    let worker: ThreadId = made(&lab.w.ok(World::agent(&hive), Command::ThreadCreate(create)));
    assert_eq!(lab.claimer(&task), Some(worker));
}

// ------------------------------- 12. a standing approval's lift, judged first

const DAY: Millis = 24 * 60 * 60_000;
const GO_ON: &str = "It covers this approval: go on";

/// What `thread` has been told, in order.
fn told(lab: &Lab, thread: &ThreadId) -> Vec<String> {
    lab.thread_row(thread).queued.iter().map(|m| m.text.clone()).collect()
}

/// A gated item for the workhorse, its ask raised by its own thread.
struct Asked {
    item: ItemId,
    ask: AskId,
    by: ThreadId,
}

fn asked(lab: &mut Lab, title: &str, things: &[&str]) -> Asked {
    let project = lab.project.clone();
    let by = lab.w.thread(Some(&project), &format!("Asking for {title}"));
    asked_by(lab, by, title, things)
}

/// As [`asked`], its ask raised by `by`.
fn asked_by(lab: &mut Lab, by: ThreadId, title: &str, things: &[&str]) -> Asked {
    let mut file = item_under(&lab.outcome, title);
    file.holder = Some(Holder::Agent { role: Some(lab.workhorse.clone()) });
    file.auto_dispatch = Some(false);
    file.gate = vec![DEPLOY.to_owned()];
    file.things = things.iter().map(|key| about(key)).collect();
    let member = lab.w.member();
    let (item, _) = lab.w.file(member, file);
    let ask = lab.raise(&by, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    Asked { item, ask, by }
}

/// The rule lifted `a`: its gate is off, its ask withdrawn by the rule, and
/// its thread told to go on.
fn lifted(lab: &Lab, a: &Asked) {
    assert!(lab.gate(&a.item).is_empty(), "lifted: {:?}", lab.gate(&a.item));
    assert_eq!(lab.w.ask(&a.ask).state, AskState::Withdrawn);
    assert!(told(lab, &a.by).iter().any(|t| t.contains(GO_ON)), "told to go on: {:?}", told(lab, &a.by));
}

/// The rule did not lift `a`: its gate stays, its ask stays open for the
/// member (never withdrawn), and its thread is never told to go on.
fn kept(lab: &Lab, a: &Asked) {
    assert_eq!(lab.gate(&a.item), vec![DEPLOY.to_owned()], "kept");
    let ask = lab.w.ask(&a.ask);
    assert_eq!(ask.state, AskState::Open, "the ask stays open");
    assert!(ask.withdrawn.is_none(), "{:?}", ask.withdrawn);
    assert!(!told(lab, &a.by).iter().any(|t| t.contains(GO_ON)), "never told to go on: {:?}", told(lab, &a.by));
    assert!(lab.claimer(&a.item).is_none());
}

/// Of two asks a rule answers in one step, which it lifted: exactly one.
fn one_of<'a>(lab: &Lab, a: &'a Asked, b: &'a Asked) -> (&'a Asked, &'a Asked) {
    match (lab.gate(&a.item).is_empty(), lab.gate(&b.item).is_empty()) {
        (true, false) => (a, b),
        (false, true) => (b, a),
        other => panic!("exactly one lifted: {other:?}"),
    }
}

/// A standing approval that does not hold for an ask's gated item (spent
/// beyond how often it may be used, or for another role) leaves the ask
/// open and tells its thread nothing to go on; where it does hold, the ask
/// is withdrawn and its thread goes on.
#[test]
fn a_standing_approval_that_cannot_lift_the_gate_leaves_its_ask_open() {
    // At most once a day: the second is beyond it.
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let first = asked(&mut lab, "First", &[]);
    let second = asked(&mut lab, "Second", &[]);
    let once = Limits { at_most: Some(AtMost { count: 1, period: DAY }), ..Limits::default() };
    let add = standing_rule(&lab, Scope::Project { project: project.clone() }, None, once, Vec::new());
    lab.w.ok(lab.w.member(), add);
    let (went, stayed) = one_of(&lab, &first, &second);
    lifted(&lab, went);
    kept(&lab, stayed);
    assert_eq!(deploy_rule(&lab).uses, 1);

    // For another role: Hive's rule, Hive's ask (so the ask is in the
    // rule's scope, and the lift itself is judged), about an item held for
    // the workhorse.
    let mut lab = self::lab(any_member);
    let project = lab.project.clone();
    let hive_role = lab.w.project_role(&project, ProjectRole::Hive);
    let hive = lab.hive();
    assert_eq!(lab.thread_row(&hive).role.as_ref(), Some(&hive_role), "the premise: the ask is in the rule's scope");
    let other_role = asked_by(&mut lab, hive, "For the workhorse", &[]);
    let add = standing_rule(&lab, Scope::Project { project: project.clone() }, Some(hive_role), Limits::default(), Vec::new());
    lab.w.ok(lab.w.member(), add);
    kept(&lab, &other_role);
    assert_eq!(deploy_rule(&lab).uses, 0);
}

/// A standing approval added by a member other than the one who decides
/// the gate lifts nothing: the ask stays open for the one who decides it.
#[test]
fn a_standing_approval_by_another_member_than_the_decider_leaves_its_ask_open() {
    let (mut lab, path) = disk_lab("decider");
    let other = MemberId::parse("mem_00000000000000000000000001").unwrap();
    {
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute(
            "INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) SELECT ?1, rev, created_rev, 0, json_set(body, '$.id', ?1, '$.role', 'member', '$.name', 'Sam'), 0 FROM r_member WHERE id = ?2",
            rusqlite::params![other.as_str(), lab.w.owner.as_str()],
        )
        .unwrap();
    }
    let project = lab.project.clone();
    let mut gates = default_gates();
    gates.push(Gate { name: DEPLOY.into(), decides: Decides::Ask { member: Some(other.clone()) } });
    gates.push(Gate { name: "review".into(), decides: Decides::Hive });
    lab.w.ok(lab.w.member(), Command::ProjectSetGates(ProjectSetGates { project: project.clone(), gates }));
    let a = asked(&mut lab, "Sam decides", &[]);
    // The owner's rule: not the member who decides the gate.
    let add = standing_rule(&lab, Scope::Project { project }, None, Limits::default(), Vec::new());
    lab.w.ok(lab.w.member(), add);
    assert_ne!(deploy_rule(&lab).origin.member, other, "the premise: another member's rule");
    kept(&lab, &a);
    assert_eq!(deploy_rule(&lab).uses, 0);
}

/// Parks the item of `a` on its ask's answer, as its worker would.
fn park_on_answer(lab: &mut Lab, a: &Asked) {
    let event = format!("ask.answered:{}", a.ask);
    lab.w.ok(lab.w.member(), Command::ItemPark(ItemPark { item: a.item.clone(), until: None, event: Some(event), epoch: None }));
    assert_eq!(lab.w.item(&a.item).state, ItemState::Later, "the premise: parked");
}

/// An item parked on its ask's answer is judged as an open one is, before
/// the ask is withdrawn (which brings it back open): where the rule is
/// spent, the ask stays open, the item stays parked and gated, and its
/// thread is never told to go on; where it holds, the ask is withdrawn and
/// the item comes back open, ungated, with one use logged.
#[test]
fn a_standing_approval_judges_an_item_parked_on_its_ask_before_withdrawing_it() {
    // Spent: at most once a day, two parked items, one lifted.
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let first = asked(&mut lab, "First parked", &[]);
    let second = asked(&mut lab, "Second parked", &[]);
    park_on_answer(&mut lab, &first);
    park_on_answer(&mut lab, &second);
    let once = Limits { at_most: Some(AtMost { count: 1, period: DAY }), ..Limits::default() };
    let add = standing_rule(&lab, Scope::Project { project: project.clone() }, None, once, Vec::new());
    lab.w.ok(lab.w.member(), add);
    let (went, stayed) = one_of(&lab, &first, &second);
    lifted(&lab, went);
    assert_eq!(lab.w.item(&went.item).state, ItemState::Open, "back open as its ask is withdrawn");
    kept(&lab, stayed);
    assert_eq!(lab.w.item(&stayed.item).state, ItemState::Later, "still parked on its ask's answer");
    assert_eq!(deploy_rule(&lab).uses, 1);

    // Holds: the ask withdrawn, the item open and ungated, one use.
    let mut lab = self::lab(any_member);
    let project = lab.project.clone();
    let a = asked(&mut lab, "Parked", &[]);
    park_on_answer(&mut lab, &a);
    let add = standing_rule(&lab, Scope::Project { project }, None, Limits::default(), Vec::new());
    lab.w.ok(lab.w.member(), add);
    lifted(&lab, &a);
    assert_eq!(lab.w.item(&a.item).state, ItemState::Open, "back open as its ask is withdrawn");
    let rule = deploy_rule(&lab);
    assert_eq!(rule.uses, 1);
    let uses = lab.w.store.rule_uses(&rule.id).unwrap();
    assert_eq!(uses.len(), 1, "{uses:?}");
    assert_eq!(uses[0].item.as_ref(), Some(&a.item));
}

/// An item put off until a time is judged too: where the rule does not
/// hold, its ask stays open and it stays gated; where it does, its gate is
/// lifted and its ask withdrawn, and it stays put off until its time.
#[test]
fn a_standing_approval_judges_an_item_put_off_until_a_time() {
    let snooze = |lab: &mut Lab, a: &Asked| {
        let until = lab.w.now + DAY;
        lab.w.ok(lab.w.member(), Command::ItemPark(ItemPark { item: a.item.clone(), until: Some(until), event: None, epoch: None }));
        assert_eq!(lab.w.item(&a.item).state, ItemState::Later, "the premise: put off");
    };
    const ALL: [Weekday; 7] = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun];
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let today = Weekday::of(lab.w.now);
    let a = asked(&mut lab, "Put off, not today", &[]);
    snooze(&mut lab, &a);
    let other_days = Limits { days: ALL.iter().copied().filter(|d| *d != today).collect(), ..Limits::default() };
    let add = standing_rule(&lab, Scope::Project { project }, None, other_days, Vec::new());
    lab.w.ok(lab.w.member(), add);
    kept(&lab, &a);
    assert_eq!(lab.w.item(&a.item).state, ItemState::Later);
    assert_eq!(deploy_rule(&lab).uses, 0);

    let mut lab = self::lab(any_member);
    let project = lab.project.clone();
    let a = asked(&mut lab, "Put off", &[]);
    snooze(&mut lab, &a);
    let add = standing_rule(&lab, Scope::Project { project }, None, Limits::default(), Vec::new());
    lab.w.ok(lab.w.member(), add);
    lifted(&lab, &a);
    assert_eq!(lab.w.item(&a.item).state, ItemState::Later, "still put off until its time");
    assert!(lab.claimer(&a.item).is_none());
    assert_eq!(deploy_rule(&lab).uses, 1);
}

/// Inside its minimum gap a lift needs a reason it has none of: of two
/// asks, the second stays open.
#[test]
fn a_standing_approval_inside_its_minimum_gap_lifts_one_gate() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let first = asked(&mut lab, "First", &[]);
    let second = asked(&mut lab, "Second", &[]);
    let gap = Limits { min_gap: Some(60 * 60_000), ..Limits::default() };
    let add = standing_rule(&lab, Scope::Project { project }, None, gap, Vec::new());
    lab.w.ok(lab.w.member(), add);
    let (went, stayed) = one_of(&lab, &first, &second);
    lifted(&lab, went);
    kept(&lab, stayed);
    assert_eq!(deploy_rule(&lab).uses, 1);
}

/// A standing approval for other days lifts nothing today; one for today
/// does.
#[test]
fn a_standing_approval_lifts_a_gate_only_on_its_days() {
    const ALL: [Weekday; 7] = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun];
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    // The workspace reads its days in UTC, as a fresh one is set.
    let today = Weekday::of(lab.w.now);
    let a = asked(&mut lab, "Not today", &[]);
    let other_days = Limits { days: ALL.iter().copied().filter(|d| *d != today).collect(), ..Limits::default() };
    let add = standing_rule(&lab, Scope::Project { project: project.clone() }, None, other_days, Vec::new());
    lab.w.ok(lab.w.member(), add);
    kept(&lab, &a);
    assert_eq!(deploy_rule(&lab).uses, 0);

    let mut lab = self::lab(any_member);
    let project = lab.project.clone();
    let a = asked(&mut lab, "Today", &[]);
    let on_today = Limits { days: vec![today], ..Limits::default() };
    let add = standing_rule(&lab, Scope::Project { project }, None, on_today, Vec::new());
    lab.w.ok(lab.w.member(), add);
    lifted(&lab, &a);
    assert_eq!(deploy_rule(&lab).uses, 1);
}

/// A rule counted per thing is judged for, and used once on, each thing an
/// item acts on, each use naming its thing; an item one of whose things is
/// spent is refused whole, with no use logged for its other things.
#[test]
fn a_per_thing_standing_approval_is_used_once_for_each_thing() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let both = asked(&mut lab, "Both pull requests", &["git.example/app/pull/1", "git.example/app/pull/2"]);
    let first_again = asked(&mut lab, "The first pull request again", &["git.example/app/pull/1"]);
    let third = asked(&mut lab, "The third pull request", &["git.example/app/pull/3"]);
    let thing_of = |lab: &Lab, item: &ItemId| -> Vec<ThingId> {
        let mut things: Vec<ThingId> = lab.w.store.all::<ItemThing>().unwrap().into_iter().filter(|l| l.item == *item).map(|l| l.thing).collect();
        things.sort();
        things
    };
    let both_things = thing_of(&lab, &both.item);
    assert_eq!(both_things.len(), 2, "the premise: two things");
    let one = thing_of(&lab, &first_again.item);
    assert_eq!(one.len(), 1);
    assert!(both_things.contains(&one[0]), "the premise: the first pull request is one thing");
    let three = thing_of(&lab, &third.item);

    let once = Limits { at_most: Some(AtMost { count: 1, period: DAY }), ..Limits::default() };
    let add = standing_rule_with(&lab, Scope::Project { project }, None, once, Vec::new(), true, false);
    lab.w.ok(lab.w.member(), add);

    // Pull request 1 is in both: the one judged first takes its one use.
    let (went, stayed) = one_of(&lab, &both, &first_again);
    lifted(&lab, went);
    kept(&lab, stayed);
    // Pull request 3 is its own count: it lifts, its use naming it.
    lifted(&lab, &third);

    let rule = deploy_rule(&lab);
    let uses = lab.w.store.rule_uses(&rule.id).unwrap();
    assert!(uses.iter().all(|u| u.thing.is_some()), "each use names its thing: {uses:?}");
    let of = |item: &ItemId| -> Vec<ThingId> {
        let mut things: Vec<ThingId> = uses.iter().filter(|u| u.item.as_ref() == Some(item)).filter_map(|u| u.thing.clone()).collect();
        things.sort();
        things
    };
    if went.item == both.item {
        assert_eq!(of(&both.item), both_things, "one use for each of its things");
        assert!(of(&first_again.item).is_empty());
        assert_eq!(uses.len(), 3, "{uses:?}");
    } else {
        assert_eq!(of(&first_again.item), one, "its one thing");
        assert!(of(&both.item).is_empty(), "refused whole: no use for its other thing either");
        assert_eq!(uses.len(), 2, "{uses:?}");
    }
    assert_eq!(of(&third.item), three, "a single thing's use names it");
    assert_eq!(rule.uses as usize, uses.len());
    for thing in &both_things {
        assert!(uses.iter().filter(|u| u.thing.as_ref() == Some(thing)).count() <= 1, "never beyond once a day for {thing}: {uses:?}");
    }
}

/// A standing approval that asks for a notice after each use posts one as
/// it lifts a gate, in its project.
#[test]
fn a_standing_approvals_lift_posts_its_notice() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let a = asked(&mut lab, "Noticed", &[]);
    let add = standing_rule_with(&lab, Scope::Project { project: project.clone() }, None, Limits::default(), Vec::new(), false, true);
    lab.w.ok(lab.w.member(), add);
    lifted(&lab, &a);
    let rule = deploy_rule(&lab);
    let uses = lab.w.store.rule_uses(&rule.id).unwrap();
    assert_eq!(uses.len(), 1);
    let key = format!("rule-use:{}:{}", rule.id, uses[0].seq);
    let notices: Vec<Notice> = lab.w.store.all::<Notice>().unwrap().into_iter().filter(|n| n.key.as_deref() == Some(key.as_str())).collect();
    assert_eq!(notices.len(), 1, "{:?}", lab.w.store.all::<Notice>().unwrap());
    assert_eq!(notices[0].project.as_ref(), Some(&project));
    assert!(notices[0].text.contains(&rule.text), "{}", notices[0].text);

    // Without it, none.
    let mut lab = self::lab(any_member);
    let project = lab.project.clone();
    let a = asked(&mut lab, "Quiet", &[]);
    let add = standing_rule(&lab, Scope::Project { project }, None, Limits::default(), Vec::new());
    lab.w.ok(lab.w.member(), add);
    lifted(&lab, &a);
    assert!(!lab.w.store.all::<Notice>().unwrap().iter().any(|n| n.key.as_deref().is_some_and(|k| k.starts_with("rule-use:"))));
}

// ------------------------------------- 13. the approvals a worker is told

/// A yes, then a no, then a yes on one item's gate: the worker is told only
/// the newest yes and its note, never the one the no overrode.
#[test]
fn a_worker_is_told_only_the_newest_approval_of_each_gate() {
    let (mut lab, path) = disk_lab("told");
    let project = lab.project.clone();
    let hive = lab.hive();
    let member = lab.w.member();

    let item = lab.gated("Deploy", &[DEPLOY], false, None);
    let first = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&first, "p1", AnswerValue::Yes, "Use the old signing key"));
    assert!(lab.gate(&item).is_empty(), "the premise: the first yes lifted it");
    regate(&path, &item, &[DEPLOY]);
    lab.w.pass(60_000);
    let no = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&no, "p1", AnswerValue::No, "Not with that key"));
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()]);
    lab.w.pass(60_000);
    let last = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&last, "p1", AnswerValue::Yes, "Only with the new key"));
    assert!(lab.gate(&item).is_empty(), "the newest yes");

    let went = lab.w.ok(member, batch(&project, BatchAction::Dispatch, vec![item.clone()]));
    assert!(results(&went)[0].ok, "{:?}", results(&went));
    let worker = lab.claimer(&item).expect("started");
    let told = handoff(&lab, &worker);
    assert!(told.contains(last.as_str()) && told.contains("Only with the new key"), "{told}");
    assert!(!told.contains(first.as_str()) && !told.contains("Use the old signing key"), "the overridden yes: {told}");
    assert!(!told.contains(no.as_str()), "{told}");
    assert_eq!(told.matches(last.as_str()).count(), 1, "cited once: {told}");
}

// ------------------------------- 14. a used approval, a gate put back

/// An approval that lifted a gate is spent: a gate put back on the item is
/// never lifted by it again, as it is dispatched or handed on. A row
/// approved before the hub cleared gates on an answer (nothing marked
/// used) still is.
#[test]
fn a_used_approval_never_lifts_a_gate_put_back() {
    let (mut lab, path) = disk_lab("spent");
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let member = lab.w.member();

    let item = lab.gated("Deploy", &[DEPLOY], false, None);
    let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&item).is_empty());
    assert!(used(&lab.w.ask(&ask), "p1").is_some(), "the premise: used as it lifted the gate");
    regate(&path, &item, &[DEPLOY]);

    let refused = lab.w.ok(member.clone(), batch(&project, BatchAction::Dispatch, vec![item.clone()]));
    assert_eq!(results(&refused)[0].code.as_deref(), Some("gated"), "{:?}", results(&refused));
    let held = lab.w.ok(member.clone(), hold(&item, &workhorse, Some(true)));
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "handed on");
    assert_eq!(dispatched(&held, &item), None);

    // As an older hub left it: nothing used, so it is recovered.
    legacy(&path, &item, &[DEPLOY]);
    let went = lab.w.ok(member, batch(&project, BatchAction::Dispatch, vec![item.clone()]));
    assert!(results(&went)[0].ok, "{:?}", results(&went));
    assert!(lab.gate(&item).is_empty() && lab.claimer(&item).is_some());
}

// ------------------------------- 15. a task that names two places, claimed

/// A thread made to claim a task that names two places (one it waits on,
/// another Hive said) is refused, as the hub's own start refuses it: never
/// started at neither.
#[test]
fn a_thread_claiming_a_task_that_names_two_places_is_refused() {
    let (mut lab, path) = disk_lab("two-places");
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let plc_mac = lab.plc_mac.clone();
    let mini = pair(&mut lab.w, "Mac mini", 2);
    let plc_mini = place_of(&lab.w, &mini);
    let hive = lab.hive();

    let mut file = item_under(&lab.outcome, "Sign somewhere");
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.auto_dispatch = Some(false);
    file.waits_on = vec![NewWait { on: WaitOn::Needs { of: Needs::Place { place: plc_mini } }, stuck_after: None, when: None, on_skip: Default::default() }];
    let member = lab.w.member();
    let (task, _) = lab.w.file(member, file);
    // Hive said the MacBook too, as a row can read.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE r_item SET body = json_set(body, '$.place', ?1) WHERE id = ?2", rusqlite::params![plc_mac.as_str(), task.as_str()])
        .unwrap();
    assert_eq!(lab.w.item(&task).place.as_ref(), Some(&plc_mac), "the premise: two places");

    let before = lab.w.store.all::<Thread>().unwrap().len();
    let mut create = new_thread(Some(&project), "Sign it");
    create.role = Some(workhorse);
    create.claim_item = Some(task.clone());
    let refused = lab.w.refused(World::agent(&hive), Command::ThreadCreate(create));
    assert!(refused.to_string().contains("more than one place"), "{refused}");
    assert_eq!(lab.w.store.all::<Thread>().unwrap().len(), before, "no thread made");
    assert!(lab.claimer(&task).is_none());
}

// --------------------------- 16. a gated item, claimed or started by hand

/// What a claim on a gated item is refused with, by every path.
const GATED: &str = "the item takes a gated action: its ask goes first";
const GHOST_ITEM: &str = "itm_01JD0000000000000000000000";
/// What a gated item filed with a claim is told to do instead.
const FILE_UNCLAIMED: &str = "file it without `claim`, raise its gate ask naming the new item, and claim it once approved";

fn snapshot<T: serde::Serialize>(row: &T) -> serde_json::Value {
    serde_json::to_value(row).unwrap()
}

fn thread_count(lab: &Lab) -> usize {
    lab.w.store.all::<Thread>().unwrap().len()
}

fn claim_cmd(item: &ItemId, thread: Option<&ThreadId>) -> Command {
    Command::ItemClaim(ItemClaim { item: item.clone(), thread: thread.cloned(), lease: HOUR })
}

fn start_on(project: &ProjectId, role: &RoleId, item: &ItemId, title: &str) -> Command {
    let mut create = new_thread(Some(project), title);
    create.role = Some(role.clone());
    create.claim_item = Some(item.clone());
    Command::ThreadCreate(create)
}

fn conflict_says(refused: &Rejected, words: &str, what: &str) {
    assert!(matches!(refused, Rejected::Conflict { .. }), "{what}: refused as {refused:?}, not as a conflict");
    assert!(refused.to_string().contains(words), "{what}: {refused} does not say `{words}`");
}

/// Sends a command that must be refused as a conflict saying `words`, and
/// checks it changed nothing: the item, its asks, the threads and the
/// revision.
fn refused_cleanly(lab: &mut Lab, actor: Actor, command: Command, item: &ItemId, words: &str, what: &str) {
    let asks_of = |lab: &Lab| snapshot(&lab.w.store.all::<Ask>().unwrap().into_iter().filter(|a| a.item.as_ref() == Some(item)).collect::<Vec<_>>());
    let (before, asks, threads, rev) = (snapshot(&lab.w.item(item)), asks_of(lab), thread_count(lab), lab.w.store.revision());
    let refused = lab.w.refused(actor, command);
    conflict_says(&refused, words, what);
    assert_eq!(snapshot(&lab.w.item(item)), before, "{what}: the item is as it was");
    assert_eq!(asks_of(lab), asks, "{what}: its asks are as they were");
    assert_eq!(thread_count(lab), threads, "{what}: no thread was made");
    assert_eq!(lab.w.store.revision(), rev, "{what}: nothing was written");
}

impl Lab {
    /// A gated task the hub leaves alone, held for `holder`.
    fn gated_for(&mut self, title: &str, gates: &[&str], holder: Holder) -> ItemId {
        let mut file = item_under(&self.outcome, title);
        file.holder = Some(holder);
        file.auto_dispatch = Some(false);
        file.gate = gates.iter().map(|g| (*g).to_owned()).collect();
        let member = self.w.member();
        let (item, _) = self.w.file(member, file);
        assert!(self.w.item(&item).claim.is_none(), "{title}: never started while gated");
        item
    }

    fn worker(&mut self, title: &str) -> ThreadId {
        let project = self.project.clone();
        self.w.thread(Some(&project), title)
    }

    /// The member approves `gate` on `item`, asked by `by`.
    fn approved(&mut self, by: &ThreadId, item: &ItemId, gate: &str) -> AskId {
        let ask = self.raise(by, item, Some(gate), vec![approve("p1", gate)]);
        let member = self.w.member();
        self.w.ok(member, answer(&ask, "p1", AnswerValue::Yes, ""));
        ask
    }
}

/// `thread.create {claim_item}` on a gated task is refused, by Hive, a
/// worker and a member alike, and makes no thread; once its gate is
/// approved (a yes, or a standing approval) the same start goes through.
/// A member names no role: the thread he starts in a project is a
/// discussion in its Hive's role, so his start claims a task held for
/// agents of any role.
#[test]
fn a_thread_is_never_started_on_a_gated_task_until_it_is_approved() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    let member = lab.w.member();
    let holder = Holder::Agent { role: Some(workhorse.clone()) };

    for (what, actor) in [("Hive", World::agent(&hive)), ("a worker", World::agent(&worker))] {
        let item = lab.gated_for(&format!("Deploy, started by {what}"), &[DEPLOY], holder.clone());
        refused_cleanly(&mut lab, actor.clone(), start_on(&project, &workhorse, &item, "Deploy"), &item, GATED, what);
        lab.approved(&hive, &item, DEPLOY);
        assert!(lab.gate(&item).is_empty(), "{what}: the premise: approved");
        let started: ThreadId = made(&lab.w.ok(actor, start_on(&project, &workhorse, &item, "Deploy")));
        assert_eq!(lab.claimer(&item), Some(started), "{what}: started once approved");
    }

    // A member, naming no role.
    let by_member = |item: &ItemId| {
        let mut create = new_thread(Some(&project), "Deploy, with Hive");
        create.claim_item = Some(item.clone());
        Command::ThreadCreate(create)
    };
    let item = lab.gated_for("Deploy, started by a member", &[DEPLOY], Holder::Agent { role: None });
    refused_cleanly(&mut lab, member.clone(), by_member(&item), &item, GATED, "a member");
    lab.approved(&hive, &item, DEPLOY);
    assert!(lab.gate(&item).is_empty(), "a member: the premise: approved");
    let started: ThreadId = made(&lab.w.ok(member.clone(), by_member(&item)));
    assert_eq!(lab.claimer(&item), Some(started), "a member: started once approved");

    // A standing approval for the gate that answers its ask.
    let item = lab.gated_for("Deploy by a rule", &[DEPLOY], holder);
    refused_cleanly(&mut lab, World::agent(&hive), start_on(&project, &workhorse, &item, "Deploy"), &item, GATED, "before the rule");
    let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let add = standing_rule(&lab, Scope::Project { project: project.clone() }, None, Limits::default(), Vec::new());
    lab.w.ok(member, add);
    assert_eq!(lab.w.ask(&ask).state, AskState::Withdrawn, "the rule answers it");
    assert!(lab.gate(&item).is_empty(), "the premise: lifted by the rule");
    let started: ThreadId = made(&lab.w.ok(World::agent(&hive), start_on(&project, &workhorse, &item, "Deploy")));
    assert_eq!(lab.claimer(&item), Some(started));
}

/// `item.claim` on a gated task is refused, a worker's for itself, Hive's
/// for itself and a member's naming a thread alike; once its gate is
/// approved (a yes, or a standing approval) the same claim goes through.
#[test]
fn a_gated_task_is_never_claimed_until_it_is_approved() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    let member = lab.w.member();
    let any = Holder::Agent { role: None };

    for (what, actor, thread) in [
        ("a worker for itself", World::agent(&worker), worker.clone()),
        ("Hive for itself", World::agent(&hive), hive.clone()),
        ("a member naming a thread", member.clone(), worker.clone()),
    ] {
        let item = lab.gated_for(&format!("Deploy, claimed by {what}"), &[DEPLOY], any.clone());
        refused_cleanly(&mut lab, actor.clone(), claim_cmd(&item, Some(&thread)), &item, GATED, what);
        lab.approved(&hive, &item, DEPLOY);
        lab.w.ok(actor, claim_cmd(&item, Some(&thread)));
        assert_eq!(lab.claimer(&item), Some(thread), "{what}: claimed once approved");
    }

    let item = lab.gated_for("Deploy by a rule", &[DEPLOY], any);
    refused_cleanly(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, GATED, "before the rule");
    let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    let add = standing_rule(&lab, Scope::Project { project }, None, Limits::default(), Vec::new());
    lab.w.ok(member, add);
    assert_eq!(lab.w.ask(&ask).state, AskState::Withdrawn, "the rule answers it");
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
    assert_eq!(lab.claimer(&item), Some(worker));
}

/// `item.file` with a gate and a claim is refused whole: nothing filed, no
/// thing made, nothing written. With a gate and no claim it files as ever,
/// unclaimed; with a claim and no gate it files claimed.
#[test]
fn a_gated_task_is_never_filed_claimed() {
    let mut lab = lab(any_member);
    let worker = lab.worker("Getting it ready");
    let member = lab.w.member();
    let file = |lab: &Lab, title: &str, gates: &[&str], claim: Option<&ThreadId>| {
        let mut file = item_under(&lab.outcome, title);
        file.holder = Some(Holder::Agent { role: Some(lab.workhorse.clone()) });
        file.auto_dispatch = Some(false);
        file.gate = gates.iter().map(|g| (*g).to_owned()).collect();
        file.things = vec![about(&format!("git.example/lab/pull/{}", title.len()))];
        file.claim = claim.map(|thread| NewClaim { thread: Some(thread.clone()), lease: HOUR });
        file
    };

    for (what, actor) in [("a worker for itself", World::agent(&worker)), ("a member for a worker", member.clone())] {
        let (items, things, links, rev) = (
            lab.w.store.all::<Item>().unwrap().len(),
            lab.w.store.all::<Thing>().unwrap().len(),
            lab.w.store.all::<ItemThing>().unwrap().len(),
            lab.w.store.revision(),
        );
        let refused = lab.w.refused(actor, Command::ItemFile(file(&lab, "Deploy, filed claimed", &[DEPLOY], Some(&worker))));
        conflict_says(&refused, GATED, what);
        assert!(refused.to_string().contains(FILE_UNCLAIMED), "{what}: told how to go on: {refused}");
        assert_eq!(lab.w.store.all::<Item>().unwrap().len(), items, "{what}: nothing filed");
        assert_eq!(lab.w.store.all::<Thing>().unwrap().len(), things, "{what}: no thing made");
        assert_eq!(lab.w.store.all::<ItemThing>().unwrap().len(), links, "{what}: no thing linked");
        assert_eq!(lab.w.store.revision(), rev, "{what}: nothing was written");
    }

    let unclaimed = file(&lab, "Deploy, filed unclaimed", &[DEPLOY], None);
    let (filed, _) = lab.w.file(World::agent(&worker), unclaimed);
    assert_eq!(lab.gate(&filed), vec![DEPLOY.to_owned()]);
    assert!(lab.claimer(&filed).is_none());
    let claimed = file(&lab, "Tidy, filed claimed", &[], Some(&worker));
    let (filed, _) = lab.w.file(World::agent(&worker), claimed);
    assert_eq!(lab.claimer(&filed), Some(worker));
}

/// A task approved before the hub cleared gates on an answer (its gate
/// still on, its approval unused) is ungated as it is claimed or started,
/// and the claim goes through. One of two gates approved so is not
/// enough: refused, and nothing is written (the gate it could lift, and
/// its approval's use, rolled back with the rest).
#[test]
fn a_legacy_gated_task_is_recovered_as_it_is_claimed_and_never_half_lifted() {
    let (mut lab, path) = disk_lab("claimed");
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    let holder = Holder::Agent { role: Some(workhorse.clone()) };

    for (what, by_start) in [("item.claim", false), ("thread.create {claim_item}", true)] {
        let command = |item: &ItemId| if by_start { start_on(&project, &workhorse, item, "Deploy") } else { claim_cmd(item, Some(&worker)) };
        let actor = if by_start { World::agent(&hive) } else { World::agent(&worker) };

        // One gate, approved before: recovered and claimed.
        let item = lab.gated_for(&format!("Deploy, {what}"), &[DEPLOY], holder.clone());
        let ask = lab.approved(&hive, &item, DEPLOY);
        legacy(&path, &item, &[DEPLOY]);
        assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "{what}: the premise: a legacy row");
        assert_eq!(used(&lab.w.ask(&ask), "p1"), None, "{what}: the premise: unused");
        lab.w.ok(actor.clone(), command(&item));
        assert!(lab.gate(&item).is_empty(), "{what}: ungated as it is claimed");
        assert!(lab.claimer(&item).is_some(), "{what}: claimed");
        assert!(used(&lab.w.ask(&ask), "p1").is_some(), "{what}: the approval that lifted it is used");

        // Two gates, one approved before: refused, nothing lifted or used.
        let item = lab.gated_for(&format!("Deploy and pay, {what}"), &[DEPLOY, "spends"], holder.clone());
        let ask = lab.approved(&hive, &item, DEPLOY);
        legacy(&path, &item, &[DEPLOY, "spends"]);
        assert_eq!(used(&lab.w.ask(&ask), "p1"), None, "{what}: the premise: unused");
        refused_cleanly(&mut lab, actor.clone(), command(&item), &item, GATED, what);
        assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned(), "spends".to_owned()], "{what}: neither gate lifted");
        assert_eq!(used(&lab.w.ask(&ask), "p1"), None, "{what}: its approval not used");
        // The other approved, the claim goes through.
        lab.approved(&hive, &item, "spends");
        assert!(lab.gate(&item).is_empty(), "{what}: both lift");
        lab.w.ok(actor, command(&item));
        assert!(lab.claimer(&item).is_some(), "{what}: claimed");
    }
}

/// A gate put back on a task already claimed holds back no live holder:
/// its claim again, a member's claim for it and its renewal go through. A
/// new thread taking the task over once that lease lapses is refused.
#[test]
fn a_live_holder_of_a_task_gated_since_goes_on() {
    let (mut lab, path) = disk_lab("live");
    let workhorse = lab.workhorse.clone();
    let worker = lab.worker("Getting it ready");
    let other = lab.worker("Taking it over");
    let member = lab.w.member();

    let item = lab.gated_for("Deploy", &[], Holder::Agent { role: Some(workhorse) });
    lab.w.claim(&worker, &item, HOUR).expect("claimed ungated");
    regate(&path, &item, &[DEPLOY]);
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "the premise: gated since");
    let epoch = lab.w.item(&item).claim.unwrap().epoch;

    lab.w.claim(&worker, &item, HOUR).expect("claimed again by its holder");
    lab.w.ok(member, claim_cmd(&item, Some(&worker)));
    lab.w.renew(&worker, &item, HOUR).expect("renewed");
    let claim = lab.w.item(&item).claim.expect("still claimed");
    assert_eq!((claim.thread, claim.epoch), (worker, epoch), "the same claim");

    lab.w.pass(2 * HOUR);
    refused_cleanly(&mut lab, World::agent(&other), claim_cmd(&item, None), &item, GATED, "taking over a lapsed claim");
}

/// What else holds a claim back is said first, as before: an item behind a
/// sealed wall reads as no item at all, a thread whose role may not pick it
/// up is told so, a new worker on an item that waits is told it waits, and
/// a thread claiming for itself an item held for a go is told of the go.
#[test]
fn a_gated_tasks_refusals_keep_their_order() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    let holder = Holder::Agent { role: Some(workhorse.clone()) };

    // A role that picks up nothing of the workhorse's.
    let elsewhere = lab.w.outcome(&project, "Elsewhere");
    let research = lab.w.role("research", |role| role.picks_up.outcomes = vec![elsewhere.clone()]);
    let researcher = lab.w.thread_in(&project, &research, "Research");
    let item = lab.gated_for("Deploy", &[DEPLOY], holder.clone());
    let (before, rev) = (snapshot(&lab.w.item(&item)), lab.w.store.revision());
    let refused = lab.w.refused(World::agent(&researcher), claim_cmd(&item, None));
    assert!(matches!(refused, Rejected::RoleMayNot { .. }), "{refused:?}");
    assert_eq!(snapshot(&lab.w.item(&item)), before, "a wrong role: the item is as it was");
    assert_eq!(lab.w.store.revision(), rev, "a wrong role: nothing was written");
    // Filed gated and claimed by a role that may not pick it up: told of
    // the role, and nothing is filed.
    let mut file = item_under(&lab.outcome, "Deploy, filed by research");
    file.gate = vec![DEPLOY.to_owned()];
    file.auto_dispatch = Some(false);
    file.claim = Some(NewClaim { thread: Some(researcher.clone()), lease: HOUR });
    let (items, rev) = (lab.w.store.all::<Item>().unwrap().len(), lab.w.store.revision());
    let refused = lab.w.refused(World::agent(&researcher), Command::ItemFile(file));
    assert!(matches!(refused, Rejected::RoleMayNot { .. }), "{refused:?}");
    assert_eq!(lab.w.store.all::<Item>().unwrap().len(), items, "a wrong role filing: nothing filed");
    assert_eq!(lab.w.store.revision(), rev, "a wrong role filing: nothing was written");

    // Waits on something open: a new worker is told it waits.
    let waits = lab.gated_for("Deploy after the build", &[DEPLOY], holder.clone());
    let member = lab.w.member();
    lab.w.ok(member.clone(), Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: waits.clone() }, on: WaitOn::Event { pattern: "build.done".into() }, why: "After the build.".into(), stuck_after: None }));
    refused_cleanly(&mut lab, World::agent(&hive), start_on(&project, &workhorse, &waits, "Deploy"), &waits, "waits on something still open", "an open wait");

    // Held for a member's go: a thread claiming for itself is told of it.
    let on_go = lab.gated_for("Deploy on the go", &[DEPLOY], holder);
    lab.w.ok(member.clone(), Command::HoldSet(HoldSet { retention_sources: Default::default(), id: None, reason: "waits for a go".into(), releases: Releases::Go { member: None }, items: vec![on_go.clone()] }));
    refused_cleanly(&mut lab, World::agent(&worker), claim_cmd(&on_go, None), &on_go, "held waiting for a member's go", "a go hold");

    // Behind a sealed wall: no item at all, word for word.
    let vault: CompartmentId = made(&lab.w.ok(member.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    lab.w.ok(member, Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
    let sealed = lab.gated_for("Deploy the client's build", &[DEPLOY], Holder::Agent { role: None });
    let home = lab.w.thread(None, "Setting up");
    let before = snapshot(&lab.w.item(&sealed));
    let kept = lab.w.refused(World::agent(&home), claim_cmd(&sealed, None));
    let ghost: ItemId = GHOST_ITEM.parse().unwrap();
    let missing = lab.w.refused(World::agent(&home), claim_cmd(&ghost, None));
    assert!(matches!(&kept, Rejected::NotFound { row } if row.id == sealed.as_str()), "{kept:?}");
    assert_eq!(
        format!("{kept} | {kept:?}").replace(sealed.as_str(), "<id>"),
        format!("{missing} | {missing:?}").replace(GHOST_ITEM, "<id>"),
        "a sealed gated item and a missing one read apart"
    );
    // Starting a thread on it from outside the wall reads the same.
    let start = |item: &ItemId| {
        let mut create = new_thread(None, "Deploy it from outside");
        create.claim_item = Some(item.clone());
        Command::ThreadCreate(create)
    };
    let threads = thread_count(&lab);
    let kept = lab.w.refused(World::agent(&home), start(&sealed));
    let missing = lab.w.refused(World::agent(&home), start(&ghost));
    assert!(matches!(&kept, Rejected::NotFound { row } if row.id == sealed.as_str()), "{kept:?}");
    assert_eq!(
        format!("{kept} | {kept:?}").replace(sealed.as_str(), "<id>"),
        format!("{missing} | {missing:?}").replace(GHOST_ITEM, "<id>"),
        "a start on a sealed gated item and on a missing one read apart"
    );
    assert_eq!(thread_count(&lab), threads, "no thread made");
    assert_eq!(snapshot(&lab.w.item(&sealed)), before, "the sealed item is as it was");
}

/// The whole of what a refused claim or start of a gated item says.
fn gated_words(lab: &mut Lab, actor: Actor, command: Command, item: &ItemId, what: &str) -> String {
    refused_cleanly(lab, actor.clone(), command.clone(), item, GATED, what);
    match lab.w.refused(actor, command) {
        Rejected::Conflict { reason } => reason,
        other => panic!("{what}: {other:?}"),
    }
}

/// What it says with no ask open for a gate: those named, and what to do.
fn asks_for(gates: &str) -> String {
    format!("{GATED} (unlifted gates: {gates}; raise an approval ask with `ask_raise` naming this item and its `gate`)")
}

/// What it says with `ask` open for one of its gates.
fn waits_on(ask: &AskId) -> String {
    format!("{GATED} (waiting on open approval ask `{ask}`)")
}

/// With no ask open for a gate of the item, a refused claim or start names
/// the gates nothing lifts, three at most and the rest counted, and says to
/// raise their ask. One an approval would lift is not named, and an open
/// ask that asks for no gate is none to wait on.
#[test]
fn a_refused_claim_names_the_gates_left_and_says_to_ask() {
    let (mut lab, path) = disk_lab("gates-left");
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    let member = lab.w.member();
    for (gates, says) in [
        (vec![DEPLOY], "deploy"),
        (vec![OUTSIDE, IRREVERSIBLE, SPENDS], "outside, irreversible, spends"),
        (vec![OUTSIDE, IRREVERSIBLE, SPENDS, DEPLOY], "outside, irreversible, spends, +1 more"),
        (vec![REVIEW, OUTSIDE, IRREVERSIBLE, SPENDS, DEPLOY], "review, outside, irreversible, +2 more"),
    ] {
        let item = parked(&mut lab, &format!("Release: {says}"), &gates, &[]);
        for (what, actor, command) in [
            ("a worker's claim", World::agent(&worker), claim_cmd(&item, None)),
            ("a member's claim for it", member.clone(), claim_cmd(&item, Some(&worker))),
            ("a start by Hive", World::agent(&hive), start_on(&project, &workhorse, &item, "Release")),
        ] {
            assert_eq!(gated_words(&mut lab, actor, command, &item, what), asks_for(says), "{what}");
        }
    }

    // One approved before the hub cleared gates on an answer lifts as the
    // other does: only the other is named.
    let item = parked(&mut lab, "Deploy and pay", &[DEPLOY, SPENDS], &[]);
    lab.approved(&hive, &item, DEPLOY);
    legacy(&path, &item, &[DEPLOY, SPENDS]);
    assert_eq!(gated_words(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, "approved before"), asks_for("spends"));

    // A plain question about the item is not its gate's ask.
    lab.raise(&hive, &item, None, vec![choice("p1")]);
    assert_eq!(gated_words(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, "a question"), asks_for("spends"));

    // Nor is a gate a standing approval lifts named.
    allow_here(&mut lab, None, Limits::default());
    let item = parked(&mut lab, "Deploy and pay, by a rule", &[DEPLOY, SPENDS], &[]);
    assert_eq!(gated_words(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, "a standing approval"), asks_for("spends"));
}

/// With an ask open for a gate of the item, a refused claim or start names
/// it and says to wait: whichever of the gates it is for, and one whose
/// approval is asked only after a choice. Answered no, it is waited on no
/// more; answered yes, the claim goes through.
#[test]
fn a_refused_claim_names_the_open_ask_it_waits_on() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    let member = lab.w.member();
    let item = parked(&mut lab, "Pay and deploy", &[SPENDS, DEPLOY], &[]);
    let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
    for (what, actor, command) in [
        ("a worker's claim", World::agent(&worker), claim_cmd(&item, None)),
        ("a member's claim for it", member.clone(), claim_cmd(&item, Some(&worker))),
        ("a start by Hive", World::agent(&hive), start_on(&project, &workhorse, &item, "Deploy")),
    ] {
        assert_eq!(gated_words(&mut lab, actor, command, &item, what), waits_on(&ask), "{what}");
    }
    lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::No, ""));
    assert_eq!(gated_words(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, "after a no"), asks_for("spends, deploy"));

    let item = parked(&mut lab, "Roll it out", &[DEPLOY], &[]);
    let ask = lab.raise(&hive, &item, None, vec![choice("p1"), on_a(approve("p2", DEPLOY))]);
    assert_eq!(gated_words(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, "a choice first"), waits_on(&ask));
    lab.w.ok(member.clone(), answer(&ask, "p1", pick("a"), ""));
    assert_eq!(gated_words(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, "the approval left"), waits_on(&ask));
    lab.w.ok(member, answer(&ask, "p2", AnswerValue::Yes, ""));
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
}

/// An open ask for the item's gate that the claimant does not see, raised
/// by a thread across a sealed wall, never tells of itself: the refusal
/// reads word for word as with no ask open, for a member naming that
/// claimant too. One the claimant sees is named, never the hidden one
/// raised before it.
#[test]
fn a_refused_claim_never_tells_of_an_ask_across_a_sealed_wall() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let member = lab.w.member();
    let open = lab.w.project("Open work");
    let root = lab.w.thread(Some(&open), "Open root");
    let mut create = new_thread(Some(&project), "Under an open root");
    create.parent = Some(ThreadParent { thread: root, parent_as: ParentAs::Helper });
    let straddler: ThreadId = made(&lab.w.ok(member.clone(), Command::ThreadCreate(create)));
    let inside = lab.worker("Inside");
    let item = parked(&mut lab, "Deploy the client's build", &[DEPLOY], &[]);
    let vault: CompartmentId = made(&lab.w.ok(member.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    lab.w.ok(member.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
    assert_eq!(gated_words(&mut lab, World::agent(&inside), claim_cmd(&item, None), &item, "none open"), asks_for(DEPLOY));

    let (hidden, _) = raised(&mut lab, member.clone(), Some(&straddler), None, &item, vec![approve("p1", DEPLOY)]);
    assert_eq!(hidden.state, AskState::Open, "the premise: open across the wall");
    for (what, actor, command) in [
        ("inside, for itself", World::agent(&inside), claim_cmd(&item, None)),
        ("a member naming it", member.clone(), claim_cmd(&item, Some(&inside))),
        ("a start by Hive", World::agent(&hive), start_on(&project, &workhorse, &item, "Deploy")),
    ] {
        assert_eq!(gated_words(&mut lab, actor, command, &item, what), asks_for(DEPLOY), "{what}: as with none open");
    }

    lab.w.pass(HOUR);
    let (seen, _) = raised(&mut lab, World::agent(&inside), None, None, &item, vec![approve("p1", DEPLOY)]);
    assert_ne!(seen.id, hidden.id, "the premise: an ask of its own");
    assert_eq!(gated_words(&mut lab, World::agent(&inside), claim_cmd(&item, None), &item, "one it sees"), waits_on(&seen.id));
}

/// Nor does one raised in a conversation the owner's assistant holds from
/// work, with no sealed wall about: the same words before it and while it
/// is open. One the worker sees is named, never the held one before it.
#[test]
fn a_refused_claim_never_tells_of_an_ask_the_assistant_holds_from_work() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    let member = lab.w.member();
    let assistant = owners_assistant(&mut lab.w);
    let item = parked(&mut lab, "Deploy the build", &[DEPLOY], &[]);
    let tries = |item: &ItemId| {
        [
            ("a worker's claim", World::agent(&worker), claim_cmd(item, None)),
            ("a member's claim for it", member.clone(), claim_cmd(item, Some(&worker))),
            ("a start by Hive", World::agent(&hive), start_on(&project, &workhorse, item, "Deploy")),
        ]
    };
    for (what, actor, command) in tries(&item) {
        assert_eq!(gated_words(&mut lab, actor, command, &item, what), asks_for(DEPLOY), "{what}: none open");
    }

    let (held, _) = raised(&mut lab, World::agent(&assistant), Some(&assistant), None, &item, vec![approve("p1", DEPLOY)]);
    assert_eq!((held.state, held.thread.as_ref(), held.item.as_ref()), (AskState::Open, Some(&assistant), Some(&item)), "the premise: open, in his assistant's conversation");
    for (what, actor, command) in tries(&item) {
        assert_eq!(gated_words(&mut lab, actor, command, &item, what), asks_for(DEPLOY), "{what}: as with none open");
    }

    lab.w.pass(HOUR);
    let (seen, _) = raised(&mut lab, World::agent(&worker), None, None, &item, vec![approve("p1", DEPLOY)]);
    assert_ne!(seen.id, held.id, "the premise: an ask of its own");
    assert_eq!(gated_words(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, "one it sees"), waits_on(&seen.id));
}

/// The member's iMessage line with his assistant on it: his assistant
/// thread, outside every project.
fn owners_assistant(w: &mut World) -> ThreadId {
    let id = "dev.pill.sendblue";
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: id.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{id}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    }))
    .unwrap();
    let line = ChannelAdd {
        name: "imessage".into(),
        plugin: Some(id.into()),
        assistant: true,
        member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
        ..ChannelAdd::default()
    };
    w.ok(w.member(), Command::ChannelAdd(line));
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant thread")
}

// ------------------- 17. a standing approval already there, on a gated item

/// The standing approval's uses logged for `item`.
fn uses_on(lab: &Lab, rule: &RuleId, item: &ItemId) -> Vec<RuleUse> {
    lab.w.store.rule_uses(rule).unwrap().into_iter().filter(|u| u.item.as_ref() == Some(item)).collect()
}

fn all_uses(lab: &Lab) -> Vec<RuleUse> {
    lab.w.store.all::<Rule>().unwrap().iter().flat_map(|rule| lab.w.store.rule_uses(&rule.id).unwrap()).collect()
}

fn use_notices(lab: &Lab) -> Vec<Notice> {
    lab.w.store.all::<Notice>().unwrap().into_iter().filter(|n| n.key.as_deref().is_some_and(|k| k.starts_with("rule-use:"))).collect()
}

fn in_lab(lab: &Lab) -> Scope {
    Scope::Project { project: lab.project.clone() }
}

/// The member adds a standing approval for `deploy`.
fn allow(lab: &mut Lab, scope: Scope, role: Option<RoleId>, limits: Limits) -> RuleId {
    allow_with(lab, scope, role, limits, Vec::new(), false, false)
}

/// As [`allow`], in the lab's project.
fn allow_here(lab: &mut Lab, role: Option<RoleId>, limits: Limits) -> RuleId {
    let scope = in_lab(lab);
    allow(lab, scope, role, limits)
}

fn allow_with(lab: &mut Lab, scope: Scope, role: Option<RoleId>, limits: Limits, never: Vec<ThingId>, per_thing: bool, notice: bool) -> RuleId {
    let add = standing_rule_with(lab, scope, role, limits, never, per_thing, notice);
    let member = lab.w.member();
    made(&lab.w.ok(member, add))
}

fn once_a_day() -> Limits {
    Limits { at_most: Some(AtMost { count: 1, period: DAY }), ..Limits::default() }
}

/// A gated task for the workhorse.
fn gated_file(lab: &Lab, title: &str, gates: &[&str], things: &[&str], auto: bool) -> ItemFile {
    let mut file = item_under(&lab.outcome, title);
    file.holder = Some(Holder::Agent { role: Some(lab.workhorse.clone()) });
    file.auto_dispatch = Some(auto);
    file.gate = gates.iter().map(|g| (*g).to_owned()).collect();
    file.things = things.iter().map(|key| about(key)).collect();
    file
}

/// As [`gated_file`], filed by the member and left unclaimed.
fn parked(lab: &mut Lab, title: &str, gates: &[&str], things: &[&str]) -> ItemId {
    let file = gated_file(lab, title, gates, things, false);
    let member = lab.w.member();
    lab.w.file(member, file).0
}

fn things_of(lab: &Lab, item: &ItemId) -> Vec<ThingId> {
    let mut things: Vec<ThingId> = lab.w.store.all::<ItemThing>().unwrap().into_iter().filter(|l| l.item == *item).map(|l| l.thing).collect();
    things.sort();
    things
}

/// `by` raises an ask about `item`, to `to`: the ask its command answered.
fn raised(lab: &mut Lab, by: Actor, thread: Option<&ThreadId>, to: Option<&MemberId>, item: &ItemId, parts: Vec<NewPart>) -> (Ask, Applied) {
    let applied = lab.w.ok(by, gate_ask(thread, to, item, parts, Vec::new()));
    let Output::Raised { ask } = &applied.output else { panic!("not raised: {:?}", applied.output) };
    ((**ask).clone(), applied)
}

/// An ask for the `deploy` gate of `item`, bringing `deliverables`.
fn gate_ask(thread: Option<&ThreadId>, to: Option<&MemberId>, item: &ItemId, parts: Vec<NewPart>, deliverables: Vec<DeliverableRefBlock>) -> Command {
    Command::AskRaise(AskRaise {
        deliverables,
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: Some(item.clone()),
        thread: thread.cloned(),
        to: to.cloned(),
        title: format!("Deploy {item}?"),
        attachments: Vec::new(),
        blocking: false,
        gate: Some(DEPLOY.into()),
        gates: Vec::new(),
        parts,
        together: false,
        brief: Brief { context: "The release goes out once it is approved: a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn set_room(lab: &mut Lab, at_once: u32) -> Applied {
    let update: Command = serde_json::from_value(serde_json::json!({ "name": "role.update", "args": { "role": lab.workhorse, "at_once": at_once } })).unwrap();
    let member = lab.w.member();
    lab.w.ok(member, update)
}

/// A second member, written in as no command adds one here.
fn second_member(lab: &Lab, path: &std::path::Path) -> MemberId {
    let other = MemberId::parse("mem_00000000000000000000000001").unwrap();
    rusqlite::Connection::open(path)
        .unwrap()
        .execute(
            "INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) SELECT ?1, rev, created_rev, 0, json_set(body, '$.id', ?1, '$.role', 'member', '$.name', 'Sam'), 0 FROM r_member WHERE id = ?2",
            rusqlite::params![other.as_str(), lab.w.owner.as_str()],
        )
        .unwrap();
    other
}

/// Nothing lifts `item`'s gates, however it is claimed or started: each is
/// refused as gated with nothing written, and no approval is used.
fn stays_gated(lab: &mut Lab, item: &ItemId, what: &str) {
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    let member = lab.w.member();
    let (before, uses, notices) = (snapshot(&lab.w.item(item)), all_uses(lab).len(), use_notices(lab).len());
    refused_cleanly(lab, World::agent(&worker), claim_cmd(item, None), item, GATED, what);
    refused_cleanly(lab, World::agent(&hive), start_on(&project, &workhorse, item, "Deploy"), item, GATED, what);
    let applied = lab.w.ok(member, batch(&project, BatchAction::Dispatch, vec![item.clone()]));
    assert_eq!(results(&applied)[0].code.as_deref(), Some("gated"), "{what}: {:?}", results(&applied));
    assert_eq!(snapshot(&lab.w.item(item)), before, "{what}: a batch leaves the item as it was");
    assert_eq!((all_uses(lab).len(), use_notices(lab).len()), (uses, notices), "{what}: no use logged, no notice posted");
}

/// The live miss: a standing approval that was there before the item lifts
/// its gate as it is claimed or started, whichever way, with one use logged
/// for whoever did it and its notice posted.
#[test]
fn a_standing_approval_already_there_lifts_the_gate_as_an_item_is_claimed_or_started() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    let member = lab.w.member();
    let scope = in_lab(&lab);
    let rule = allow_with(&mut lab, scope, None, Limits::default(), Vec::new(), false, true);

    let check = |lab: &Lab, item: &ItemId, by: &Actor, what: &str| {
        assert!(lab.gate(item).is_empty(), "{what}: ungated");
        assert!(lab.claimer(item).is_some(), "{what}: claimed");
        let uses = uses_on(lab, &rule, item);
        assert_eq!(uses.len(), 1, "{what}: one use: {uses:?}");
        assert_eq!(&uses[0].by, by, "{what}: used by who did it");
        let key = format!("rule-use:{rule}:{}", uses[0].seq);
        let notices: Vec<Notice> = use_notices(lab).into_iter().filter(|n| n.key.as_deref() == Some(key.as_str())).collect();
        assert_eq!(notices.len(), 1, "{what}: its notice");
        assert_eq!(notices[0].project.as_ref(), Some(&project), "{what}: in its project");
    };

    let item = parked(&mut lab, "Started by Hive", &[DEPLOY], &[]);
    assert!(uses_on(&lab, &rule, &item).is_empty(), "filed unclaimed, nothing is used");
    let started: ThreadId = made(&lab.w.ok(World::agent(&hive), start_on(&project, &workhorse, &item, "Deploy")));
    assert_eq!(lab.claimer(&item), Some(started));
    check(&lab, &item, &World::agent(&hive), "thread.create {claim_item}");

    let item = parked(&mut lab, "Claimed by a worker", &[DEPLOY], &[]);
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
    check(&lab, &item, &World::agent(&worker), "item.claim");

    let item = parked(&mut lab, "Claimed by the member", &[DEPLOY], &[]);
    lab.w.ok(member.clone(), claim_cmd(&item, Some(&worker)));
    check(&lab, &item, &member, "item.claim, by a member");

    let mut file = gated_file(&lab, "Filed claimed", &[DEPLOY], &["git.example/app/pull/9"], false);
    file.claim = Some(NewClaim { thread: None, lease: HOUR });
    let (item, _) = lab.w.file(World::agent(&worker), file);
    check(&lab, &item, &World::agent(&worker), "item.file {claim}");
    assert_eq!(uses_on(&lab, &rule, &item)[0].thing, things_of(&lab, &item).first().cloned(), "its use names its one thing");

    let item = parked(&mut lab, "Dispatched in a batch", &[DEPLOY], &[]);
    let applied = lab.w.ok(World::agent(&hive), batch(&project, BatchAction::Dispatch, vec![item.clone()]));
    assert!(results(&applied)[0].ok, "{:?}", results(&applied));
    check(&lab, &item, &World::agent(&hive), "item.batch dispatch");

    let file = gated_file(&lab, "Started by the hub", &[DEPLOY], &[], true);
    let applied = lab.w.ok(member, Command::ItemFile(file));
    let Output::Filed { item, .. } = &applied.output else { panic!("{:?}", applied.output) };
    assert!(dispatched(&applied, item).is_some(), "started as it is filed");
    check(&lab, item, &Actor::Hub, "auto_dispatch");
}

/// An item filed or handed on and left unclaimed keeps its gate and uses
/// no approval: one that is parked never spends a limited one.
#[test]
fn a_standing_approval_is_not_used_on_an_item_nobody_takes() {
    let mut lab = lab(any_member);
    let scope = in_lab(&lab);
    let workhorse = lab.workhorse.clone();
    let rule = allow(&mut lab, scope, None, once_a_day());
    let item = parked(&mut lab, "Parked", &[DEPLOY], &[]);
    let member = lab.w.member();
    lab.w.ok(member, hold(&item, &workhorse, Some(false)));
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()]);
    assert!(uses_on(&lab, &rule, &item).is_empty());
}

/// One of two gates covered is not enough: refused by every path, with the
/// covered gate left on and no use of the approval logged. The other gate
/// covered by an answered ask, both lift together.
#[test]
fn a_standing_approval_never_half_lifts_an_items_gates() {
    let (mut lab, path) = disk_lab("half");
    let hive = lab.hive();
    let worker = lab.worker("Claiming it");
    let scope = in_lab(&lab);
    let rule = allow_with(&mut lab, scope, None, Limits::default(), Vec::new(), false, true);

    for gates in [&[DEPLOY, "spends"], &["spends", DEPLOY]] {
        let item = parked(&mut lab, "Deploy and pay", gates, &[]);
        stays_gated(&mut lab, &item, "one gate of two");
        assert_eq!(lab.gate(&item), gates.iter().map(|g| (*g).to_owned()).collect::<Vec<_>>());
    }
    // Filed claimed: nothing filed, nothing written.
    let mut file = gated_file(&lab, "Deploy and pay, claimed", &[DEPLOY, "spends"], &["git.example/app/pull/4"], false);
    file.claim = Some(NewClaim { thread: None, lease: HOUR });
    let (items, things, rev) = (lab.w.store.all::<Item>().unwrap().len(), lab.w.store.all::<Thing>().unwrap().len(), lab.w.store.revision());
    let refused = lab.w.refused(World::agent(&worker), Command::ItemFile(file));
    conflict_says(&refused, GATED, "filed claimed");
    assert!(refused.to_string().contains(FILE_UNCLAIMED), "{refused}");
    assert_eq!((lab.w.store.all::<Item>().unwrap().len(), lab.w.store.all::<Thing>().unwrap().len(), lab.w.store.revision()), (items, things, rev));
    // Nor does the hub start one.
    let file = gated_file(&lab, "Deploy and pay, by the hub", &[DEPLOY, "spends"], &[], true);
    let member = lab.w.member();
    let (item, _) = lab.w.file(member, file);
    assert!(lab.claimer(&item).is_none());
    assert_eq!(lab.gate(&item).len(), 2);
    assert!(all_uses(&lab).is_empty() && use_notices(&lab).is_empty());

    // `spends` approved before the hub cleared gates on an answer, `deploy`
    // covered by the rule: both lift, each approval used once.
    let item = parked(&mut lab, "Deploy, paid for", &["spends"], &[]);
    let ask = lab.approved(&hive, &item, "spends");
    legacy(&path, &item, &[DEPLOY, "spends"]);
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
    assert!(lab.gate(&item).is_empty());
    assert!(used(&lab.w.ask(&ask), "p1").is_some(), "the yes is used");
    assert_eq!(uses_on(&lab, &rule, &item).len(), 1);
}

/// A standing approval lifts nothing as an item is claimed or started
/// where it does not hold, and an ask raised for that gate stays open in
/// the member's Inbox: ended, on other days, spent, inside its gap, on a
/// thing it never covers, counted per thing with none named, for another
/// role, in another project, or by another member than the gate's decider.
#[test]
fn a_standing_approval_lifts_no_claim_where_it_does_not_hold() {
    const ALL: [Weekday; 7] = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun];
    const PULL: &str = "git.example/vault/pull/7";
    type Setup = fn(&mut Lab, &std::path::Path, &ItemId);
    /// Uses the approval once, on another item.
    fn use_once(lab: &mut Lab) {
        let other = parked(lab, "The first", &[DEPLOY], &[]);
        let worker = lab.worker("The first's worker");
        lab.w.ok(World::agent(&worker), claim_cmd(&other, None));
        assert_eq!(all_uses(lab).len(), 1, "the premise: used once");
    }
    let cases: [(&str, Setup); 9] = [
        ("ended", |lab, _, _| {
            let limits = Limits { ends_at: Some(lab.w.now - 1), ..Limits::default() };
            allow_here(lab, None, limits);
        }),
        ("another day", |lab, _, _| {
            let today = Weekday::of(lab.w.now);
            let limits = Limits { days: ALL.iter().copied().filter(|d| *d != today).collect(), ..Limits::default() };
            allow_here(lab, None, limits);
        }),
        ("spent", |lab, _, _| {
            allow_here(lab, None, once_a_day());
            use_once(lab);
        }),
        ("inside its gap", |lab, _, _| {
            allow_here(lab, None, Limits { min_gap: Some(HOUR), ..Limits::default() });
            use_once(lab);
        }),
        ("a thing it never covers", |lab, _, item| {
            let (scope, never) = (in_lab(lab), things_of(lab, item));
            assert_eq!(never.len(), 1, "the premise: one thing");
            allow_with(lab, scope, None, Limits::default(), never, false, false);
        }),
        ("per thing, none named", |lab, path, item| {
            rusqlite::Connection::open(path).unwrap().execute("DELETE FROM r_item_thing WHERE item = ?1", [item.as_str()]).unwrap();
            assert!(things_of(lab, item).is_empty(), "the premise: no thing");
            let scope = in_lab(lab);
            allow_with(lab, scope, None, Limits::default(), Vec::new(), true, false);
        }),
        ("another role's", |lab, _, _| {
            let hive_role = lab.w.project_role(&lab.project, ProjectRole::Hive);
            allow_here(lab, Some(hive_role), Limits::default());
        }),
        ("another project's", |lab, _, _| {
            let elsewhere = lab.w.project("Elsewhere");
            allow(lab, Scope::Project { project: elsewhere }, None, Limits::default());
        }),
        ("another member decides", |lab, path, _| {
            let sam = second_member(lab, path);
            let mut gates = default_gates();
            gates.push(Gate { name: DEPLOY.into(), decides: Decides::Ask { member: Some(sam) } });
            let (member, project) = (lab.w.member(), lab.project.clone());
            lab.w.ok(member, Command::ProjectSetGates(ProjectSetGates { project, gates }));
            allow_here(lab, None, Limits::default());
        }),
    ];
    for (what, setup) in cases {
        let (mut lab, path) = disk_lab("where");
        let item = parked(&mut lab, "Deploy the vault", &[DEPLOY], &[PULL]);
        setup(&mut lab, &path, &item);
        stays_gated(&mut lab, &item, what);
        let hive = lab.hive();
        let uses = all_uses(&lab).len();
        let (ask, _) = raised(&mut lab, World::agent(&hive), None, None, &item, vec![approve("p1", DEPLOY)]);
        assert_eq!(ask.state, AskState::Open, "{what}: the member's to answer");
        assert!(ask.surfaced_at.is_some(), "{what}: in the Inbox");
        assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "{what}");
        assert_eq!(all_uses(&lab).len(), uses, "{what}: nothing used");
    }
}

/// A deliverable of `project` with one committed revision, by the member.
fn file_in(lab: &mut Lab, project: &ProjectId, n: u8) -> (DeliverableId, DeliverableRevisionId) {
    let member = lab.w.member();
    let register = DeliverableRegister {
        project: Some(project.clone()),
        name: Some("Release notes.md".into()),
        media_type: Some("text/markdown".into()),
        source: Some(DeliverableSource::Artifact { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) }),
        ..Default::default()
    };
    let registered = lab.w.ok(member.clone(), Command::DeliverableRegister(register));
    let Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, .. } } = &registered.output else { panic!("{:?}", registered.output) };
    let commit = DeliverableCommitRevision {
        deliverable: deliverable.clone(),
        state: None,
        parents: None,
        content_ref: RevisionContentRef::Attachment { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) },
        sha256: format!("{n:02x}").repeat(32),
        byte_size: 10,
        summary: "The first".into(),
        change_set_summary: None,
        expect_head: None,
        external_version: None,
        hold_wake: false,
    };
    let committed = lab.w.ok(member, Command::DeliverableCommitRevision(commit));
    let Output::Deliverable { deliverable: DeliverableOut::Revision { revision, .. } } = &committed.output else { panic!("{:?}", committed.output) };
    (deliverable.clone(), revision.clone())
}

/// An ask a standing approval answers as it is raised keeps the files it
/// was raised with: its row's count and its pin agree, in the one step. One
/// that may not be pinned refuses it whole, and no approval is used.
#[test]
fn an_ask_a_standing_approval_answers_keeps_the_deliverables_it_was_raised_with() {
    let mut lab = lab(any_member);
    let rule = allow_here(&mut lab, None, Limits::default());
    let item = parked(&mut lab, "Deploy the vault", &[DEPLOY], &[]);
    let hive = lab.hive();
    let (project, elsewhere) = (lab.project.clone(), lab.w.project("Elsewhere"));
    let (ours, revision) = file_in(&mut lab, &project, 1);
    let (theirs, _) = file_in(&mut lab, &elsewhere, 2);
    let block = |deliverable: &DeliverableId| DeliverableRefBlock { deliverable: deliverable.clone(), revision: None, compare_from: None, title: None, summary: None };
    let asking = |deliverable: &DeliverableId| gate_ask(None, None, &item, vec![approve("p1", DEPLOY)], vec![block(deliverable)]);

    let asks = lab.w.store.all::<Ask>().unwrap().len();
    lab.w.send(World::agent(&hive), asking(&theirs)).expect_err("another project's file");
    assert_eq!(lab.w.store.all::<Ask>().unwrap().len(), asks, "no ask kept");
    assert_eq!((lab.gate(&item), all_uses(&lab).len()), (vec![DEPLOY.to_owned()], 0), "nothing lifted, nothing used");

    let applied = lab.w.ok(World::agent(&hive), asking(&ours));
    let Output::Raised { ask } = &applied.output else { panic!("not raised: {:?}", applied.output) };
    assert_eq!(ask.state, AskState::Withdrawn, "answered by the rule");
    assert_eq!((lab.gate(&item), uses_on(&lab, &rule, &item).len()), (Vec::new(), 1));
    assert_eq!((ask.pinned_deliverables_count, ask.pins_rev), (1, applied.revision));
    let pin = lab.w.store.find::<DeliverablePin>(&PinSubject::Ask { ask: ask.id.clone() }.key()).unwrap().expect("its pin");
    assert_eq!((pin.rev, pin.project.as_ref()), (applied.revision, Some(&project)));
    assert_eq!(pin.deliverables, vec![DeliverableRefBlock { revision: Some(revision), ..block(&ours) }]);
}

/// Where a limit frees up, the same claim goes through; a rule for the
/// item's own role holds; and a rule counted per thing is used once on
/// each of an item's things.
#[test]
fn a_standing_approval_lifts_a_claim_again_once_it_holds() {
    let mut lab = lab(any_member);
    let (scope, workhorse) = (in_lab(&lab), lab.workhorse.clone());
    let worker = lab.worker("Deploying");
    let rule = allow(&mut lab, scope, Some(workhorse), once_a_day());
    let first = parked(&mut lab, "First", &[DEPLOY], &[]);
    let second = parked(&mut lab, "Second", &[DEPLOY], &[]);
    lab.w.ok(World::agent(&worker), claim_cmd(&first, None));
    refused_cleanly(&mut lab, World::agent(&worker), claim_cmd(&second, None), &second, GATED, "spent today");
    lab.w.pass(DAY + 1);
    lab.w.ok(World::agent(&worker), claim_cmd(&second, None));
    assert_eq!((uses_on(&lab, &rule, &first).len(), uses_on(&lab, &rule, &second).len()), (1, 1));

    let mut lab = self::lab(any_member);
    let scope = in_lab(&lab);
    let worker = lab.worker("Deploying");
    let rule = allow_with(&mut lab, scope, None, once_a_day(), Vec::new(), true, true);
    let both = parked(&mut lab, "Both", &[DEPLOY], &["git.example/app/pull/1", "git.example/app/pull/2"]);
    lab.w.ok(World::agent(&worker), claim_cmd(&both, None));
    let mut on: Vec<ThingId> = uses_on(&lab, &rule, &both).into_iter().filter_map(|u| u.thing).collect();
    on.sort();
    assert_eq!(on, things_of(&lab, &both), "one use for each thing");
    assert_eq!(use_notices(&lab).len(), 1, "one notice for the lift");
    // One of its things spent: refused whole.
    let mixed = parked(&mut lab, "One spent, one not", &[DEPLOY], &["git.example/app/pull/1", "git.example/app/pull/3"]);
    stays_gated(&mut lab, &mixed, "one thing spent");
}

/// A project's own approval is used before the workspace's; the
/// workspace's where the project's does not hold.
#[test]
fn a_projects_standing_approval_is_used_before_the_workspaces() {
    let mut lab = lab(any_member);
    let worker = lab.worker("Deploying");
    let workspace = allow(&mut lab, Scope::Workspace, None, Limits::default());
    let scope = in_lab(&lab);
    let own = allow(&mut lab, scope, None, once_a_day());
    let first = parked(&mut lab, "First", &[DEPLOY], &[]);
    let second = parked(&mut lab, "Second", &[DEPLOY], &[]);
    lab.w.ok(World::agent(&worker), claim_cmd(&first, None));
    assert_eq!((uses_on(&lab, &own, &first).len(), uses_on(&lab, &workspace, &first).len()), (1, 0));
    lab.w.ok(World::agent(&worker), claim_cmd(&second, None));
    assert_eq!((uses_on(&lab, &own, &second).len(), uses_on(&lab, &workspace, &second).len()), (0, 1));
}

/// The hub uses an approval only on the item it starts: not on one that
/// waits, or for its role to have room, nor past the approval's limit when
/// one pass finds two; nor does it start a gated item an open ask is about.
#[test]
fn the_hub_uses_a_standing_approval_only_on_what_it_starts() {
    let mut lab = lab(any_member);
    let member = lab.w.member();
    let scope = in_lab(&lab);
    let rule = allow(&mut lab, scope, None, Limits::default());
    set_room(&mut lab, 1);
    let first = gated_file(&lab, "Takes the room", &[], &[], true);
    let (first, _) = lab.w.file(member.clone(), first);
    assert!(lab.claimer(&first).is_some(), "the premise: the role is full");
    let file = gated_file(&lab, "No room yet", &[DEPLOY], &[], true);
    let (waiting, _) = lab.w.file(member.clone(), file);
    let mut file = gated_file(&lab, "Waits on the build", &[DEPLOY], &[], true);
    file.waits_on = vec![waits_on_item(&first)];
    let (behind, _) = lab.w.file(member.clone(), file);
    for item in [&waiting, &behind] {
        assert!(lab.claimer(item).is_none());
        assert_eq!(lab.gate(item), vec![DEPLOY.to_owned()]);
    }
    assert!(all_uses(&lab).is_empty(), "nothing started, nothing used");
    let applied = set_room(&mut lab, 5);
    assert!(dispatched(&applied, &waiting).is_some(), "started once there is room");
    assert_eq!(uses_on(&lab, &rule, &waiting).len(), 1);
    assert!(lab.claimer(&behind).is_none() && uses_on(&lab, &rule, &behind).is_empty(), "still waits");

    // One use left, two items ready in the one pass.
    let mut lab = self::lab(any_member);
    let member = lab.w.member();
    allow_here(&mut lab, None, once_a_day());
    set_room(&mut lab, 1);
    let full = gated_file(&lab, "Takes the room", &[], &[], true);
    lab.w.file(member.clone(), full);
    let mut two = Vec::new();
    for title in ["One", "Two"] {
        let file = gated_file(&lab, title, &[DEPLOY], &[], true);
        two.push(lab.w.file(member.clone(), file).0);
    }
    let applied = set_room(&mut lab, 5);
    assert_eq!(two.iter().filter(|item| dispatched(&applied, item).is_some()).count(), 1, "one use, one start");
    assert_eq!(two.iter().filter(|item| lab.gate(item).is_empty()).count(), 1);
    assert_eq!(all_uses(&lab).len(), 1);

    // An ask the rule left open (it asks more than an approval).
    let mut lab = self::lab(any_member);
    let member = lab.w.member();
    allow_here(&mut lab, None, Limits::default());
    let hive = lab.hive();
    let file = gated_file(&lab, "Which build?", &[DEPLOY], &[], true);
    let (item, _) = lab.w.file(World::agent(&hive), file);
    let (ask, _) = raised(&mut lab, World::agent(&hive), None, None, &item, vec![approve("p1", DEPLOY), choice("p2")]);
    assert_eq!(ask.state, AskState::Open, "the premise: asks more than an approval");
    let sweep = gated_file(&lab, "Sets off a pass", &[], &[], true);
    let (sweep, _) = lab.w.file(member, sweep);
    assert!(lab.claimer(&sweep).is_some(), "the premise: a pass ran");
    assert!(lab.claimer(&item).is_none(), "waits on its open ask");
    assert!(all_uses(&lab).is_empty());
}

/// The thread a routine of the project that runs now opened. It is in the
/// Hive's role, so the project's own Hive is started first: else it would be
/// the one [`Lab::hive`] finds, and all that Hive starts the run's too.
fn routine_run(lab: &mut Lab) -> ThreadId {
    let hive = lab.hive();
    let create = serde_json::json!({ "scope": { "kind": "project", "project": lab.project }, "name": "Nightly", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Tidy up" } });
    let create: Command = serde_json::from_value(serde_json::json!({ "name": "routine.create", "args": create })).unwrap();
    let member = lab.w.member();
    let routine: RoutineId = made(&lab.w.ok(member, create));
    lab.w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    let project = lab.project.clone();
    let run = made(&lab.w.ok(Actor::Routine { routine }, Command::ThreadCreate(new_thread(Some(&project), "Nightly"))));
    assert_eq!(lab.hive(), hive, "the project's Hive is not the run's");
    run
}

/// Invariant 9: a standing approval lifts nothing on a routine's run's
/// doing. An item its run filed, a claim its run makes or is given, and an
/// ask its run raises all wait for the member's own yes.
#[test]
fn a_standing_approval_lifts_nothing_on_a_routines_doing() {
    let mut lab = lab(any_member);
    allow_here(&mut lab, None, Limits::default());
    let run = routine_run(&mut lab);
    let hive = lab.hive();
    let member = lab.w.member();

    let file = gated_file(&lab, "Filed by the run", &[DEPLOY], &[], true);
    let (theirs, _) = lab.w.file(World::agent(&run), file);
    assert!(lab.w.item(&theirs).from_routine.is_some(), "the premise: the run's");
    assert!(lab.claimer(&theirs).is_none(), "the hub starts none of its gated items");
    stays_gated(&mut lab, &theirs, "a routine's item");
    let (ask, _) = raised(&mut lab, World::agent(&hive), None, None, &theirs, vec![approve("p1", DEPLOY)]);
    assert_eq!(ask.state, AskState::Open, "about a routine's item");

    let mut any = gated_file(&lab, "A person's", &[DEPLOY], &[], false);
    any.holder = Some(Holder::Agent { role: None });
    let (ours, _) = lab.w.file(member.clone(), any);
    refused_cleanly(&mut lab, World::agent(&run), claim_cmd(&ours, None), &ours, GATED, "the run claiming for itself");
    refused_cleanly(&mut lab, member.clone(), claim_cmd(&ours, Some(&run)), &ours, GATED, "claimed for the run");
    let (ask, _) = raised(&mut lab, World::agent(&run), None, None, &ours, vec![approve("p1", DEPLOY)]);
    assert!(ask.from_routine.is_some(), "the premise: the run's ask");
    assert_eq!(ask.state, AskState::Open, "raised by the run");
    assert!(all_uses(&lab).is_empty());
    // The member's yes still does.
    lab.w.ok(member, answer(&ask.id, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&ours).is_empty());
}

/// Behind a sealed wall: a thread straddling it is lifted no gate and
/// answered no ask by any approval, the workspace's included, and one of
/// another project never reaches in. Work wholly inside keeps its
/// project's approval.
#[test]
fn a_standing_approval_never_lifts_a_gate_across_a_sealed_wall() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let member = lab.w.member();
    let open = lab.w.project("Open work");
    let root = lab.w.thread(Some(&open), "Open root");
    let mut create = new_thread(Some(&project), "Under an open root");
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    let straddler: ThreadId = made(&lab.w.ok(member.clone(), Command::ThreadCreate(create)));
    let inside = lab.worker("Inside");
    let mut any = gated_file(&lab, "Deploy the client's build", &[DEPLOY], &[], false);
    any.holder = Some(Holder::Agent { role: None });
    let (item, _) = lab.w.file(member.clone(), any);
    let vault: CompartmentId = made(&lab.w.ok(member.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    lab.w.ok(member.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));

    // Another project's approval never reaches in.
    allow(&mut lab, Scope::Project { project: open }, None, Limits::default());
    refused_cleanly(&mut lab, World::agent(&inside), claim_cmd(&item, None), &item, GATED, "another project's");

    // The workspace's holds for no thread across the wall.
    allow(&mut lab, Scope::Workspace, None, Limits::default());
    let rev = lab.w.store.revision();
    lab.w.refused(World::agent(&straddler), claim_cmd(&item, None));
    lab.w.refused(member.clone(), claim_cmd(&item, Some(&straddler)));
    assert_eq!(lab.w.store.revision(), rev, "nothing written");
    let (ask, _) = raised(&mut lab, member.clone(), Some(&straddler), None, &item, vec![approve("p1", DEPLOY)]);
    assert_eq!(ask.state, AskState::Open, "a straddler's ask");
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()]);
    assert!(all_uses(&lab).is_empty());

    // Wholly inside, its project's own does.
    let scope = in_lab(&lab);
    let own = allow(&mut lab, scope, None, Limits::default());
    lab.w.ok(World::agent(&inside), claim_cmd(&item, None));
    assert_eq!(uses_on(&lab, &own, &item).len(), 1);
}

/// The member's no to an item's gate outweighs a standing approval said
/// before it, on a claim and on the same ask raised again; one said after
/// it is the newer word.
#[test]
fn a_standing_approval_never_overrides_a_later_no() {
    let mut lab = lab(any_member);
    allow_here(&mut lab, None, Limits::default());
    let hive = lab.hive();
    let worker = lab.worker("Deploying");
    let member = lab.w.member();
    let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
    lab.w.pass(1_000);
    let (ask, _) = raised(&mut lab, World::agent(&hive), None, None, &item, vec![approve("p1", DEPLOY), choice("p2")]);
    lab.w.ok(member.clone(), answer(&ask.id, "p1", AnswerValue::No, "Not this one"));
    assert_eq!(lab.w.ask(&ask.id).state, AskState::Open, "the premise: its choice is still open");
    stays_gated(&mut lab, &item, "a no on an ask still open");
    lab.w.ok(member, answer(&ask.id, "p2", AnswerValue::Chosen { options: vec!["b".into()] }, ""));
    assert_eq!(lab.w.ask(&ask.id).state, AskState::Answered, "the premise: answered no");
    stays_gated(&mut lab, &item, "a no");
    let (again, _) = raised(&mut lab, World::agent(&hive), None, None, &item, vec![approve("p1", DEPLOY)]);
    assert_eq!(again.state, AskState::Open, "asked again, it is the member's");
    assert!(all_uses(&lab).is_empty());

    lab.w.pass(1_000);
    let newer = allow_here(&mut lab, None, Limits::default());
    assert!(lab.gate(&item).is_empty(), "the newer word answers the open ask");
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
    assert_eq!(uses_on(&lab, &newer, &item).len(), 1);
}

/// An ask for a gate a standing approval covers is answered as it is
/// raised: withdrawn by the rule in the command's own answer, never in the
/// Inbox nor told to Hive, its item ungated and (unless Hive raised it
/// mid-turn) started, one use logged for the asker and its notice posted.
#[test]
fn a_standing_approval_already_there_answers_an_ask_as_it_is_raised() {
    let mut lab = lab(any_member);
    let scope = in_lab(&lab);
    let rule = allow_with(&mut lab, scope, None, Limits::default(), Vec::new(), false, true);
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    let owner = lab.w.owner.clone();

    for (what, by, to) in [("a worker", worker.clone(), None), ("Hive", hive.clone(), None), ("to its member", worker, Some(owner.clone()))] {
        let file = gated_file(&lab, &format!("Deploy, asked by {what}"), &[DEPLOY], &[], true);
        let (item, _) = lab.w.file(World::agent(&hive), file);
        assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "{what}: the premise: Hive's to place mid-turn");
        let notices = use_notices(&lab).len();
        let (ask, applied) = raised(&mut lab, World::agent(&by), None, to.as_ref(), &item, vec![approve("p1", DEPLOY)]);
        assert_eq!(ask.state, AskState::Withdrawn, "{what}");
        let withdrawn = ask.withdrawn.as_ref().expect("withdrawn");
        assert_eq!((withdrawn.rule.as_ref(), withdrawn.note.as_str()), (Some(&rule), "a rule answers it"), "{what}");
        assert_eq!((ask.surfaced_at, ask.surfaced_rev, ask.for_hive.as_ref()), (None, None, None), "{what}: reached nobody");
        assert_eq!(lab.w.ask(&ask.id).state, AskState::Withdrawn, "{what}: as kept");
        assert!(lab.w.store.needs(&owner).unwrap().is_empty(), "{what}: nothing for the member");
        assert!(events_of(&applied.events, EventKind::HiveTold).is_empty(), "{what}: no Hive told");
        for kind in [EventKind::AskRaised, EventKind::AskWithdrawn] {
            assert_eq!(events_of(&applied.events, kind).len(), 1, "{what}: {kind:?} once");
        }
        assert!(told(&lab, &by).iter().all(|t| !t.contains(GO_ON)), "{what}: read in the answer, not told again");
        assert!(lab.gate(&item).is_empty(), "{what}: ungated");
        assert_eq!(dispatched(&applied, &item).is_some(), by != hive, "{what}: started, unless Hive is placing it");
        let uses = uses_on(&lab, &rule, &item);
        assert_eq!(uses.len(), 1, "{what}: {uses:?}");
        assert_eq!(uses[0].by, World::agent(&by), "{what}");
        assert_eq!(use_notices(&lab).len(), notices + 1, "{what}: its notice");
    }

    // A gate Hive decides: answered before any Hive hears of it.
    let mut lab = self::lab(|_| Decides::Hive);
    allow_here(&mut lab, None, Limits::default());
    let worker = lab.worker("Getting it ready");
    let item = parked(&mut lab, "Hive's gate", &[DEPLOY], &[]);
    let threads = thread_count(&lab);
    let (ask, applied) = raised(&mut lab, World::agent(&worker), None, None, &item, vec![approve("p1", DEPLOY)]);
    assert_eq!((ask.state, ask.for_hive), (AskState::Withdrawn, None));
    assert!(events_of(&applied.events, EventKind::HiveTold).is_empty());
    assert_eq!(thread_count(&lab), threads, "no check-in opened");
}

/// An ask that is not a plain approval of that gate, is put to another
/// member than the rule's, is about an ungated item, or is held by its
/// project's pause stays open, its item gated and the approval unused.
#[test]
fn a_standing_approval_leaves_open_an_ask_it_does_not_answer() {
    let (mut lab, path) = disk_lab("open");
    let sam = second_member(&lab, &path);
    allow_here(&mut lab, None, Limits::default());
    let hive = lab.hive();
    let member = lab.w.member();
    let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);

    let (mixed, _) = raised(&mut lab, World::agent(&hive), None, None, &item, vec![approve("p1", DEPLOY), choice("p2")]);
    let (sams, _) = raised(&mut lab, World::agent(&hive), None, Some(&sam), &item, vec![approve("p1", DEPLOY)]);
    let plain = parked(&mut lab, "Nothing gated", &[], &[]);
    let (general, _) = raised(&mut lab, World::agent(&hive), None, None, &plain, vec![approve("p1", DEPLOY)]);
    for (ask, what) in [(&mixed, "a choice too"), (&sams, "another member's"), (&general, "no gate to lift")] {
        assert_eq!(ask.state, AskState::Open, "{what}");
        assert!(ask.surfaced_at.is_some(), "{what}: in the Inbox");
    }

    let project = lab.project.clone();
    lab.w.ok(member, Command::ProjectPause(ProjectPause { project, reason: "On hold".into(), keep: Keep::default() }));
    let held_back = parked(&mut lab, "While paused", &[DEPLOY], &[]);
    let (held, _) = raised(&mut lab, World::agent(&hive), None, None, &held_back, vec![approve("p1", DEPLOY)]);
    assert_eq!((held.state, held.held.is_some()), (AskState::Open, true), "held by the pause");
    for item in [&item, &held_back] {
        assert_eq!(lab.gate(item), vec![DEPLOY.to_owned()]);
    }
    assert!(all_uses(&lab).is_empty());
}

// ---------- 18. what a standing approval answers as an ask is raised, and tells

/// How the live ask behind this said its action: in its asker's words.
const IN_WORDS: &str = "Update the router on the home server to the latest finished version";

/// `part`, asked only once `p1` is answered yes.
fn once_yes(mut part: NewPart) -> NewPart {
    part.when = Some(pill_proto::when::When::Equals { part: "p1".into(), value: "yes".into() });
    part
}

fn spend(id: &str) -> NewPart {
    let mut spend: NewPart = serde_json::from_value(PartKind::Spend.example()).expect("an example is a part");
    spend.id = Some(id.into());
    spend
}

/// Raised, the ask is answered by `rule` there and then: in nobody's Inbox.
fn answered_by(ask: &Ask, rule: &RuleId, what: &str) {
    assert_eq!(ask.state, AskState::Withdrawn, "{what}");
    assert_eq!(ask.withdrawn.as_ref().and_then(|w| w.rule.as_ref()), Some(rule), "{what}: by the rule");
    assert_eq!((ask.surfaced_at, ask.for_hive.as_ref()), (None, None), "{what}: reached nobody");
}

fn left_open(ask: &Ask, what: &str) {
    assert_eq!(ask.state, AskState::Open, "{what}: the member's to answer");
    assert!(ask.surfaced_at.is_some(), "{what}: in the Inbox");
}

/// An approval's action is its asker's own words: the ask's gate says what
/// it is for, and the rule for that gate answers it. An action that is the
/// name of another gate asks for that one, which the rule does not answer.
#[test]
fn a_standing_approval_answers_an_action_in_words_and_never_another_gates() {
    let mut lab = lab(any_member);
    let rule = allow_here(&mut lab, None, Limits::default());
    let worker = lab.worker("Getting it ready");
    let raise = |lab: &mut Lab, item: &ItemId, parts: Vec<NewPart>| raised(lab, World::agent(&worker), None, None, item, parts).0;

    for parts in [vec![approve("p1", IN_WORDS)], vec![approve("p1", DEPLOY), approve("p2", IN_WORDS)], vec![approve("p1", "DEPLOY")]] {
        let item = parked(&mut lab, "In words", &[DEPLOY], &[]);
        let ask = raise(&mut lab, &item, parts);
        answered_by(&ask, &rule, "in words");
        assert!(lab.gate(&item).is_empty());
        assert_eq!(uses_on(&lab, &rule, &item).len(), 1);
    }

    // `spends` is built in, `review` this project's, each on the item or not.
    let uses = all_uses(&lab).len();
    for (other, gates) in [("spends", &[DEPLOY][..]), ("spends", &[DEPLOY, "spends"]), (" Review ", &[DEPLOY])] {
        for parts in [vec![approve("p1", DEPLOY), approve("p2", other)], vec![approve("p1", other)]] {
            let item = parked(&mut lab, "Another gate too", gates, &[]);
            let ask = raise(&mut lab, &item, parts);
            assert_eq!(ask.state, AskState::Open, "`{other}` asked too");
            assert_eq!(lab.gate(&item).len(), gates.len(), "`{other}`: nothing lifted");
        }
    }
    assert_eq!(all_uses(&lab).len(), uses, "nothing used");
}

/// Parts asked only once `p1` is answered yes, and what each is.
fn asked_later() -> [(&'static str, NewPart); 3] {
    [("a choice", once_yes(choice("p2"))), ("a spend", once_yes(spend("p2"))), ("another approval", once_yes(approve("p2", IN_WORDS)))]
}

/// A part asked only once another is answered is not asked yet as the ask is
/// raised: the rule leaves the ask open, whatever that part is, so the
/// member sees it.
#[test]
fn a_standing_approval_never_drops_a_part_asked_later() {
    for (what, later) in asked_later() {
        let mut lab = lab(any_member);
        let hive = lab.hive();
        allow_here(&mut lab, None, Limits::default());
        let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
        let (ask, _) = raised(&mut lab, World::agent(&hive), None, None, &item, vec![approve("p1", DEPLOY), later]);
        left_open(&ask, what);
        assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "{what}");
        assert!(all_uses(&lab).is_empty(), "{what}");
    }
}

/// Nor does a rule added while such an ask is open answer it: it lifts no
/// gate, and its asker is told to ask again, never to go on.
#[test]
fn a_standing_approval_added_later_does_not_answer_a_part_not_asked_yet() {
    for (what, later) in asked_later() {
        let mut lab = lab(any_member);
        let asker = lab.worker("Asking first");
        let item = parked(&mut lab, "Asked before the rule", &[DEPLOY], &[]);
        lab.raise(&asker, &item, Some(DEPLOY), vec![approve("p1", DEPLOY), later]);
        allow_here(&mut lab, None, Limits::default());
        assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "{what}");
        assert!(all_uses(&lab).is_empty(), "{what}");
        let told = told(&lab, &asker);
        assert!(told.iter().any(|t| t.contains("The rule answers approvals only")), "{what}: {told:?}");
        assert!(told.iter().all(|t| !t.contains(GO_ON)), "{what}: {told:?}");
    }
}

/// A worker started on an item a standing approval ungated is told of it in
/// its first message: the rule's id, its gate and its words, which are its
/// terms. One on an item it lifted nothing from is not.
#[test]
fn a_worker_is_told_the_standing_approval_and_its_terms() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let hive = lab.hive();
    let member = lab.w.member();
    let terms = "Deploys need no ask. Every one posts a notice with the full changelog in plain words, and the restart heads-up still goes out.";
    let mut add = standing_rule(&lab, in_lab(&lab), None, Limits::default(), Vec::new());
    if let Command::RuleAdd(rule) = &mut add {
        rule.text = terms.into();
    }
    let rule: RuleId = made(&lab.w.ok(member.clone(), add));
    let says = |lab: &Lab, item: &ItemId, what: &str| {
        let first = handoff(lab, &lab.claimer(item).expect("started"));
        assert!(first.contains(rule.as_str()) && first.contains(terms) && first.contains("every action behind the `deploy` gate"), "{what}: {first}");
        assert_eq!(first.matches(terms).count(), 1, "{what}: once");
    };

    let file = gated_file(&lab, "Started by the hub", &[DEPLOY], &[], true);
    let (item, _) = lab.w.file(member.clone(), file);
    says(&lab, &item, "auto_dispatch");

    let item = parked(&mut lab, "In a batch", &[DEPLOY], &[]);
    lab.w.ok(World::agent(&hive), batch(&project, BatchAction::Dispatch, vec![item.clone()]));
    says(&lab, &item, "item.batch");

    // Lifted before it is started, by the ask it answered.
    let item = parked(&mut lab, "Asked first", &[DEPLOY], &[]);
    raised(&mut lab, World::agent(&hive), None, None, &item, vec![approve("p1", IN_WORDS)]);
    assert!(lab.gate(&item).is_empty() && lab.claimer(&item).is_none(), "the premise: lifted, not started");
    lab.w.ok(World::agent(&hive), batch(&project, BatchAction::Dispatch, vec![item.clone()]));
    says(&lab, &item, "after its ask");

    let file = gated_file(&lab, "Nothing gated", &[], &[], true);
    let (item, _) = lab.w.file(member, file);
    let first = handoff(&lab, &lab.claimer(&item).expect("started"));
    assert!(!first.contains(rule.as_str()) && !first.contains(terms), "{first}");
}

/// The gate a standing approval lifted, asked for again while the rule still
/// holds: answered by it at once, with no second use or notice, even where
/// that one use was all it had. So a filer whose item was started as it was
/// filed, a worker that asks again, and a blind retry never reach the Inbox.
#[test]
fn a_gate_a_standing_approval_lifted_is_never_asked_of_the_member_again() {
    let mut lab = lab(any_member);
    let scope = in_lab(&lab);
    let rule = allow_with(&mut lab, scope, None, once_a_day(), Vec::new(), false, true);
    let filer = lab.worker("Filing it");
    let again = |lab: &mut Lab, by: &ThreadId, item: &ItemId, what: &str| {
        let (ask, applied) = raised(lab, World::agent(by), None, None, item, vec![approve("p1", IN_WORDS)]);
        answered_by(&ask, &rule, what);
        assert!(events_of(&applied.events, EventKind::HiveTold).is_empty(), "{what}: no Hive told");
        assert_eq!(uses_on(lab, &rule, item).len(), 1, "{what}: no second use");
        assert_eq!(use_notices(lab).len(), all_uses(lab).len(), "{what}: no second notice");
    };

    // Lifted as it is filed and started.
    let file = gated_file(&lab, "Started as it is filed", &[DEPLOY], &[], true);
    let (item, _) = lab.w.file(World::agent(&filer), file);
    let worker = lab.claimer(&item).expect("the premise: started as it is filed");
    again(&mut lab, &filer, &item, "its filer");
    again(&mut lab, &worker, &item, "its worker");

    // Lifted by a claim, then by an ask, each on its own day.
    lab.w.pass(DAY + 1);
    let item = parked(&mut lab, "Claimed", &[DEPLOY], &[]);
    lab.w.ok(World::agent(&filer), claim_cmd(&item, None));
    again(&mut lab, &filer, &item, "its claimer");
    lab.w.pass(DAY + 1);
    let item = parked(&mut lab, "Asked", &[DEPLOY], &[]);
    let (first, _) = raised(&mut lab, World::agent(&filer), None, None, &item, vec![approve("p1", IN_WORDS)]);
    answered_by(&first, &rule, "the first ask");
    again(&mut lab, &filer, &item, "a blind retry");

    // An item it never lifted: the approval is spent, and this one asks.
    let fresh = parked(&mut lab, "Another item", &[DEPLOY], &[]);
    let owner = lab.w.owner.clone();
    let (ask, _) = raised(&mut lab, World::agent(&filer), None, Some(&owner), &fresh, vec![approve("p1", IN_WORDS)]);
    left_open(&ask, "another item");
}

/// Asked again, the gate it lifted is the member's to answer where the rule
/// holds no more (removed, ended, or not for the role the item is now held
/// for), after a no given since, for a thing it was not used on, or beside
/// another question; and where no rule lifted it, but the member's own yes.
#[test]
fn a_gate_lifted_before_is_asked_again_where_the_standing_approval_holds_no_more() {
    /// A lab whose rule lifted the gate of the item given back, for its worker.
    fn lifted_once(role: bool, limits: Limits, per_thing: bool) -> (Lab, RuleId, ItemId, ThreadId) {
        let mut lab = lab(any_member);
        let (scope, workhorse) = (in_lab(&lab), lab.workhorse.clone());
        let rule = allow_with(&mut lab, scope, role.then_some(workhorse), limits, Vec::new(), per_thing, false);
        let worker = lab.worker("Deploying");
        let item = parked(&mut lab, "Deploy", &[DEPLOY], &["git.example/app/pull/1"]);
        lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
        assert_eq!(uses_on(&lab, &rule, &item).len(), 1, "the premise: lifted once");
        (lab, rule, item, worker)
    }
    /// Asked by its worker, who is in the workhorse's role.
    fn asked_again(lab: &mut Lab, by: &ThreadId, item: &ItemId) -> Ask {
        raised(lab, World::agent(by), None, None, item, vec![approve("p1", IN_WORDS)]).0
    }

    let (mut lab, rule, item, worker) = lifted_once(false, Limits::default(), false);
    let member = lab.w.member();
    lab.w.ok(member, Command::RuleRemove(OnRule { rule }));
    left_open(&asked_again(&mut lab, &worker, &item), "removed");

    let ends = Limits { ends_at: Some(START + HOUR), ..Limits::default() };
    let (mut lab, _, item, worker) = lifted_once(false, ends, false);
    lab.w.pass(2 * HOUR);
    left_open(&asked_again(&mut lab, &worker, &item), "ended");

    let (mut lab, _, item, worker) = lifted_once(true, Limits::default(), false);
    let hive_role = lab.w.project_role(&lab.project, ProjectRole::Hive);
    lab.w.ok(World::agent(&worker), hold(&item, &hive_role, None));
    left_open(&asked_again(&mut lab, &worker, &item), "held for another role");

    let (mut lab, rule, item, worker) = lifted_once(false, Limits::default(), false);
    let (hive, member) = (lab.hive(), lab.w.member());
    lab.w.pass(1_000);
    let (mixed, _) = raised(&mut lab, World::agent(&hive), None, None, &item, vec![approve("p1", DEPLOY), choice("p2")]);
    left_open(&mixed, "a question beside it");
    lab.w.ok(member.clone(), answer(&mixed.id, "p1", AnswerValue::No, "Not today after all"));
    lab.w.ok(member, answer(&mixed.id, "p2", AnswerValue::Chosen { options: vec!["b".into()] }, ""));
    left_open(&asked_again(&mut lab, &worker, &item), "a no since");
    assert_eq!(uses_on(&lab, &rule, &item).len(), 1);

    // Counted per thing: a thing linked since was never judged.
    let (mut lab, _, item, worker) = lifted_once(false, once_a_day(), true);
    let member = lab.w.member();
    let named: Command = serde_json::from_value(serde_json::json!({ "name": "thing.upsert", "args": { "key": "git.example/app/pull/2", "kind": "pull request", "source": "git" } })).unwrap();
    let thing: ThingId = made(&lab.w.ok(member.clone(), named));
    lab.w.ok(member, Command::ThingLink(ThingLink { item: item.clone(), thing, relation: String::new() }));
    assert_eq!(things_of(&lab, &item).len(), 2, "the premise: a second thing");
    left_open(&asked_again(&mut lab, &worker, &item), "a thing it was not used on");

    // The member's yes lifted it, and no rule.
    let mut lab = self::lab(any_member);
    let hive = lab.hive();
    let worker = lab.worker("Deploying");
    let item = parked(&mut lab, "Approved by hand", &[DEPLOY], &[]);
    lab.approved(&hive, &item, DEPLOY);
    allow_here(&mut lab, None, Limits::default());
    left_open(&asked_again(&mut lab, &worker, &item), "the member's own yes");
    assert!(all_uses(&lab).is_empty());
}

/// An ask is judged on its item as a claim is: about one whose sides
/// straddle a sealed wall, no rule answers it.
#[test]
fn a_standing_approval_answers_no_ask_on_a_straddling_item() {
    let mut lab = lab(any_member);
    let member = lab.w.member();
    let project = lab.project.clone();
    let client = lab.w.project("Client work");
    let root = lab.w.thread(Some(&client), "Client root");
    let mut create = new_thread(Some(&project), "Under the client's root");
    create.parent = Some(ThreadParent { thread: root, parent_as: ParentAs::Helper });
    let owing: ThreadId = made(&lab.w.ok(member.clone(), Command::ThreadCreate(create)));
    let mut file = gated_file(&lab, "Owed across the wall", &[DEPLOY], &[], false);
    (file.outcome, file.project, file.thread) = (None, Some(project.clone()), Some(owing));
    let (item, _) = lab.w.file(member.clone(), file);
    let vault: CompartmentId = made(&lab.w.ok(member.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    lab.w.ok(member.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client, compartment: Some(vault) }));
    allow_here(&mut lab, None, Limits::default());
    allow(&mut lab, Scope::Workspace, None, Limits::default());
    let (ask, _) = raised(&mut lab, member.clone(), None, None, &item, vec![approve("p1", DEPLOY)]);
    assert_eq!(ask.state, AskState::Open, "a straddling item");
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()]);
    assert!(all_uses(&lab).is_empty());
}

/// An ask is judged on its thread as a claim is: for a routine's run's
/// thread, whoever raises it, no rule answers it (invariant 9).
#[test]
fn a_standing_approval_answers_no_ask_for_a_routines_thread() {
    let mut lab = lab(any_member);
    let member = lab.w.member();
    let rule = allow_here(&mut lab, None, Limits::default());
    let run = routine_run(&mut lab);
    let worker = lab.worker("A person's");
    let item = parked(&mut lab, "A person's item", &[DEPLOY], &[]);
    let (ask, _) = raised(&mut lab, member.clone(), Some(&run), None, &item, vec![approve("p1", DEPLOY)]);
    assert!(ask.from_routine.is_none(), "the premise: a person raised it");
    assert_eq!(ask.state, AskState::Open, "for the run's thread");
    assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()]);
    assert!(all_uses(&lab).is_empty());
    // For a person's thread, it is answered.
    let (ask, _) = raised(&mut lab, member, Some(&worker), None, &item, vec![approve("p1", DEPLOY)]);
    answered_by(&ask, &rule, "for a person's thread");
}

/// A worker is told only what would answer its ask now: started after the
/// member said No to the gate the rule had lifted, or once the rule has
/// ended, it is not told to go ahead by that rule.
#[test]
fn a_worker_is_never_told_to_go_ahead_after_a_no_or_by_a_rule_that_ended() {
    for ended in [false, true] {
        let mut lab = lab(any_member);
        let project = lab.project.clone();
        let (hive, member) = (lab.hive(), lab.w.member());
        let limits = Limits { ends_at: ended.then_some(START + HOUR), ..Limits::default() };
        let rule = allow_here(&mut lab, None, limits);
        let worker = lab.worker("Deploying");
        let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
        lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
        assert_eq!(uses_on(&lab, &rule, &item).len(), 1, "the premise: lifted by the rule");
        if ended {
            lab.w.pass(2 * HOUR);
        } else {
            lab.w.pass(1_000);
            let (ask, _) = raised(&mut lab, World::agent(&hive), None, None, &item, vec![approve("p1", DEPLOY), choice("p2")]);
            lab.w.ok(member.clone(), answer(&ask.id, "p1", AnswerValue::No, "Not today after all"));
            lab.w.ok(member.clone(), answer(&ask.id, "p2", AnswerValue::Chosen { options: vec!["b".into()] }, ""));
        }
        lab.w.ok(World::agent(&worker), Command::ItemRelease(ItemRelease { item: item.clone(), note: None }));
        assert!(lab.gate(&item).is_empty(), "the premise: its gate is still off");
        let applied = lab.w.ok(member, batch(&project, BatchAction::Dispatch, vec![item.clone()]));
        assert!(results(&applied)[0].ok, "{:?}", results(&applied));
        let next = lab.claimer(&item).expect("started again");
        assert_ne!(next, worker);
        let first = handoff(&lab, &next);
        assert!(!first.contains(rule.as_str()) && !first.contains("may go ahead"), "ended: {ended}: {first}");
    }
}

/// A rule an `always` made keeps its asker's words for that one action as
/// its text: a worker on another item is told the rule covers the gate, and
/// never those words as the member's.
#[test]
fn a_worker_is_never_told_an_askers_words_as_the_members_terms() {
    let mut lab = lab(any_member);
    let (hive, member) = (lab.hive(), lab.w.member());
    let first = parked(&mut lab, "The router", &[DEPLOY], &[]);
    let (ask, _) = raised(&mut lab, World::agent(&hive), None, None, &first, vec![approve("p1", IN_WORDS)]);
    lab.w.ok(member.clone(), answer(&ask.id, "p1", AnswerValue::Always { limits: Limits::default() }, ""));
    let rule = deploy_rule(&lab);
    assert_eq!(rule.text, IN_WORDS, "the premise: the asker's words");
    let file = gated_file(&lab, "The site", &[DEPLOY], &[], true);
    let (second, _) = lab.w.file(member, file);
    assert_eq!(uses_on(&lab, &rule.id, &second).len(), 1, "the premise: lifted by it");
    let told = handoff(&lab, &lab.claimer(&second).expect("started"));
    assert!(told.contains(rule.id.as_str()) && told.contains("every action behind the `deploy` gate"), "{told}");
    assert!(!told.contains(IN_WORDS), "{told}");
}

/// A use the member marked wrong answers nothing: the gate it lifted is
/// asked of the member again.
#[test]
fn a_lift_marked_wrong_answers_no_later_ask() {
    let mut lab = lab(any_member);
    let rule = allow_here(&mut lab, None, Limits::default());
    let worker = lab.worker("Deploying");
    let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
    let seq = uses_on(&lab, &rule, &item)[0].seq;
    let member = lab.w.member();
    lab.w.ok(member, Command::RuleMark(RuleMark { rule, seq, wrong: true }));
    let (ask, _) = raised(&mut lab, World::agent(&worker), None, None, &item, vec![approve("p1", IN_WORDS)]);
    left_open(&ask, "marked wrong");
}

/// Only the workspace's gates and the item's own project's are named by an
/// action: a word that is another project's gate is an asker's word here.
#[test]
fn another_projects_gate_name_is_only_a_word() {
    let mut lab = lab(any_member);
    let member = lab.w.member();
    let elsewhere = lab.w.project("Elsewhere");
    let mut gates = default_gates();
    gates.push(Gate { name: "publish".into(), decides: Decides::Ask { member: None } });
    lab.w.ok(member.clone(), Command::ProjectSetGates(ProjectSetGates { project: elsewhere.clone(), gates }));
    let mut add = standing_rule(&lab, Scope::Project { project: elsewhere }, None, Limits::default(), Vec::new());
    if let Command::RuleAdd(RuleAdd { kind: RuleKind::Standing { standing }, .. }) = &mut add {
        standing.gate = "publish".into();
    }
    lab.w.ok(member, add);
    let rule = allow_here(&mut lab, None, Limits::default());
    let worker = lab.worker("Deploying");
    let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
    let (ask, _) = raised(&mut lab, World::agent(&worker), None, None, &item, vec![approve("p1", "publish")]);
    answered_by(&ask, &rule, "a word");
}

/// The items titled `title`.
fn titled(lab: &Lab, title: &str) -> Vec<ItemId> {
    lab.w.store.all::<Item>().unwrap().into_iter().filter(|i| i.title == title).map(|i| i.id).collect()
}

/// A thread's blind retry of a gated filing the hub started as it was filed,
/// a standing approval lifting its gate, is the item it filed: no second
/// item, worker, use or notice.
#[test]
fn a_blind_retry_of_a_gated_filing_the_hub_started_starts_no_second() {
    for limits in [Limits::default(), once_a_day()] {
        let mut lab = lab(any_member);
        let scope = in_lab(&lab);
        let rule = allow_with(&mut lab, scope, None, limits, Vec::new(), false, true);
        let filer = lab.worker("Filing it");
        let file = gated_file(&lab, "Started by the hub", &[DEPLOY], &[], true);
        let (item, _) = lab.w.file(World::agent(&filer), file.clone());
        let started = lab.claimer(&item).expect("the premise: started as it is filed");
        let threads = thread_count(&lab);
        lab.w.pass(1_000);
        let (again, _) = lab.w.file(World::agent(&filer), file);
        assert_eq!(again, item, "the same item");
        assert_eq!((titled(&lab, "Started by the hub").len(), thread_count(&lab)), (1, threads), "no second item nor worker");
        assert_eq!(lab.claimer(&item), Some(started));
        assert_eq!((uses_on(&lab, &rule, &item).len(), all_uses(&lab).len(), use_notices(&lab).len()), (1, 1, 1));
    }
}

/// So is one of a gated item filed claimed, under an approval that claim
/// used up: the item again, never a refusal.
#[test]
fn a_blind_retry_of_a_gated_item_filed_claimed_is_never_refused() {
    let mut lab = lab(any_member);
    let rule = allow_here(&mut lab, None, once_a_day());
    let filer = lab.worker("Filing it");
    let mut file = gated_file(&lab, "Filed claimed", &[DEPLOY], &[], false);
    file.claim = Some(NewClaim { thread: None, lease: HOUR });
    let (item, _) = lab.w.file(World::agent(&filer), file.clone());
    assert_eq!(uses_on(&lab, &rule, &item).len(), 1, "the premise: its one use today");
    lab.w.pass(1_000);
    let (again, _) = lab.w.file(World::agent(&filer), file.clone());
    assert_eq!(again, item, "the same item");
    assert_eq!((titled(&lab, "Filed claimed").len(), all_uses(&lab).len()), (1, 1));
    // Another filing is refused, as the approval is spent.
    file.title = "Another, filed claimed".into();
    let refused = lab.w.refused(World::agent(&filer), Command::ItemFile(file));
    conflict_says(&refused, GATED, "another filing");
}

/// Any other difference in gates is another filing: more gates than the
/// item was filed with, a gate the member's own yes took off, or one lifted
/// by a use since marked wrong.
#[test]
fn a_filing_gated_otherwise_is_never_a_retry() {
    let mut lab = lab(any_member);
    let rule = allow_here(&mut lab, None, Limits::default());
    let (hive, member) = (lab.hive(), lab.w.member());
    let filer = lab.worker("Filing it");
    let filed = |lab: &mut Lab, title: &str, gates: &[&str]| {
        let file = gated_file(lab, title, gates, &[], false);
        lab.w.file(World::agent(&filer), file).0
    };

    // Lifted by the rule: the same gates are the retry, one more is not.
    let first = filed(&mut lab, "Lifted by the rule", &[DEPLOY]);
    raised(&mut lab, World::agent(&hive), None, None, &first, vec![approve("p1", IN_WORDS)]);
    assert!(lab.gate(&first).is_empty() && lab.claimer(&first).is_none(), "the premise: lifted, and nobody's");
    assert_eq!(filed(&mut lab, "Lifted by the rule", &[DEPLOY]), first);
    let more = filed(&mut lab, "Lifted by the rule", &[DEPLOY, "spends"]);
    assert_ne!(more, first, "one gate more");
    assert_eq!(lab.gate(&more).len(), 2, "gated as it was filed");

    // Never gated: filed with a gate, it is another.
    let plain = filed(&mut lab, "Not gated", &[]);
    assert_ne!(filed(&mut lab, "Not gated", &[DEPLOY]), plain);

    // Lifted by the member's yes, not by a rule.
    let approved = filed(&mut lab, "Approved by hand", &["spends"]);
    lab.approved(&hive, &approved, "spends");
    assert_ne!(filed(&mut lab, "Approved by hand", &["spends"]), approved);

    // Lifted by a use the member marked wrong.
    let wrong = filed(&mut lab, "Marked wrong", &[DEPLOY]);
    raised(&mut lab, World::agent(&hive), None, None, &wrong, vec![approve("p1", IN_WORDS)]);
    let seq = uses_on(&lab, &rule, &wrong)[0].seq;
    lab.w.ok(member, Command::RuleMark(RuleMark { rule: rule.clone(), seq, wrong: true }));
    assert_ne!(filed(&mut lab, "Marked wrong", &[DEPLOY]), wrong);
}

// ------- 19. what a claim tells its worker, an item sent back, and parity

/// What the hub's note of standing approvals begins with, wherever it is.
const NOTE: &str = "Approved by a standing approval of the member's";
/// What stands before it in a member's own message, where what goes unseen
/// starts.
const UNSEEN: &str = "<!-- pill:brief-context -->";
const TERMS: &str = "Deploys need no ask";

fn send_to(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn start_with(lab: &Lab, item: &ItemId, first: Option<&str>) -> Command {
    let mut create = new_thread(Some(&lab.project), "Deploy");
    create.role = Some(lab.workhorse.clone());
    create.claim_item = Some(item.clone());
    create.first_message = first.map(str::to_owned);
    Command::ThreadCreate(create)
}

/// `text` carries the note once, with the rule, its gate and its terms.
fn noted(text: &str, rule: &RuleId, what: &str) {
    assert_eq!(text.matches(NOTE).count(), 1, "{what}: {text}");
    assert_eq!(text.matches(rule.as_str()).count(), 1, "{what}: {text}");
    assert!(text.contains(&format!("every action behind the `deploy` gate: \u{201c}{TERMS}\u{201d}")), "{what}: {text}");
}

fn sent_back(lab: &mut Lab, item: &ItemId) {
    lab.w.close(item, "Done");
    let member = lab.w.member();
    lab.w.ok(member, Command::ItemReopen(ItemNote { retention_sources: Default::default(), item: item.clone(), note: "Not yet".into() }));
}

fn ask_deploy(lab: &mut Lab, by: &ThreadId, item: &ItemId) -> Ask {
    raised(lab, World::agent(by), None, None, item, vec![approve("p1", DEPLOY)]).0
}

/// A thread started on an item it claims, by an agent or a member, reads the
/// standing approval in the very message its first turn takes: the one it
/// was made with, or the brief the hub wrote it.
#[test]
fn a_thread_started_with_its_claim_reads_the_standing_approval_in_its_first_message() {
    let mut lab = lab(any_member);
    let rule = allow_here(&mut lab, None, Limits::default());
    let hive = lab.hive();
    let member = lab.w.member();

    let item = parked(&mut lab, "Started by Hive", &[DEPLOY], &[]);
    let create = start_with(&lab, &item, Some("Ship the site"));
    let by_hive: ThreadId = made(&lab.w.ok(World::agent(&hive), create));
    let queued = told(&lab, &by_hive);
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert!(queued[0].starts_with(&format!("Ship the site\n\n{NOTE}")), "{queued:?}");
    noted(&queued[0], &rule, "Hive's");
    // What the hub added is no part of what the thread says it is doing.
    let registered = lab.w.store.registration(&by_hive).unwrap().expect("registered from its first message");
    assert_eq!(registered.current_desc, "Ship the site");
    // Its starter's blind retry of those words is still that message.
    lab.w.pass(1_000);
    lab.w.ok(World::agent(&hive), send_to(&by_hive, "Ship the site"));
    assert_eq!(told(&lab, &by_hive), queued, "a retry");

    // A member's: his words read as his, the note as what goes unseen.
    let any = Holder::Agent { role: None };
    let item = lab.gated_for("Started by a member", &[DEPLOY], any.clone());
    let by_member = |item: &ItemId, project: &ProjectId, first: Option<&str>| {
        let mut create = new_thread(Some(project), "");
        create.claim_item = Some(item.clone());
        create.first_message = first.map(str::to_owned);
        Command::ThreadCreate(create)
    };
    let project = lab.project.clone();
    let theirs: ThreadId = made(&lab.w.ok(member.clone(), by_member(&item, &project, Some("Ship the docs"))));
    let queued = told(&lab, &theirs);
    assert_eq!(queued.len(), 1, "{queued:?}");
    noted(&queued[0], &rule, "a member's");
    assert!(queued[0].starts_with(&format!("Ship the docs\n\n{UNSEEN}\n{NOTE}")), "{queued:?}");
    assert_eq!(pill_proto::attach::member_words(&queued[0]), "Ship the docs");
    assert!(!lab.thread_row(&theirs).title.contains("Approved"), "{}", lab.thread_row(&theirs).title);

    // A member's with no message: the hub's brief carries it.
    let item = lab.gated_for("Started on a brief", &[DEPLOY], any);
    let briefed: ThreadId = made(&lab.w.ok(member, by_member(&item, &project, None)));
    let queued = told(&lab, &briefed);
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert!(queued[0].starts_with("Claimed item") && !queued[0].contains(UNSEEN), "{queued:?}");
    noted(&queued[0], &rule, "a brief");

    // An item no approval lifted anything from: the words alone.
    let plain = parked(&mut lab, "Nothing gated", &[], &[]);
    let create = start_with(&lab, &plain, Some("Tidy up"));
    let tidy: ThreadId = made(&lab.w.ok(World::agent(&hive), create));
    assert_eq!(told(&lab, &tidy), vec!["Tidy up".to_owned()]);
}

/// Made with its claim and no message, a thread starts nothing by itself;
/// the message its starter opens it with carries the approval, once, and a
/// blind retry of that message is still it. Later ones carry nothing.
#[test]
fn a_thread_opened_by_a_later_send_reads_the_standing_approval_in_it() {
    let mut lab = lab(any_member);
    let rule = allow_here(&mut lab, None, Limits::default());
    let hive = lab.hive();
    let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
    let create = start_with(&lab, &item, None);
    let worker: ThreadId = made(&lab.w.ok(World::agent(&hive), create));
    let row = lab.thread_row(&worker);
    assert!(row.queued.is_empty() && row.turn.is_none(), "no turn before its task: {row:?}");
    assert_eq!(uses_on(&lab, &rule, &item).len(), 1, "the premise: lifted by its claim");

    lab.w.ok(World::agent(&hive), send_to(&worker, "Ship the site"));
    let queued = told(&lab, &worker);
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert!(queued[0].starts_with(&format!("Ship the site\n\n{NOTE}")), "{queued:?}");
    noted(&queued[0], &rule, "its opening");

    lab.w.pass(1_000);
    lab.w.ok(World::agent(&hive), send_to(&worker, "Ship the site"));
    assert_eq!(told(&lab, &worker), queued, "a retry queues and adds nothing");
    lab.w.ok(World::agent(&hive), send_to(&worker, "And the docs"));
    assert_eq!(told(&lab, &worker)[1..], ["And the docs".to_owned()], "a later message");
}

/// What the first message carries stays last in it, where it is read: the
/// note goes between the member's words and the hub's block.
#[test]
fn the_standing_approval_goes_before_what_the_first_message_carries() {
    let mut lab = lab(any_member);
    let rule = allow_here(&mut lab, None, Limits::default());
    let (hive, member) = (lab.hive(), lab.w.member());
    let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
    let create = start_with(&lab, &item, None);
    let worker: ThreadId = made(&lab.w.ok(World::agent(&hive), create));
    let carried: Command = serde_json::from_value(serde_json::json!({ "name": "thread.send_attached", "args": {
        "thread": worker, "text": "Ship this",
        "notes": [{ "anchor": { "on": "diff", "path": "src/app.ts", "line": 3, "side": "new" }, "text": "Rename this" }],
    } }))
    .unwrap();
    lab.w.ok(member, carried);
    let queued = told(&lab, &worker);
    noted(&queued[0], &rule, "with a comment");
    assert!(queued[0].ends_with("\n```") && queued[0].find(NOTE) < queued[0].find("```pill-attached"), "{queued:?}");
    assert_eq!(pill_proto::attach::member_words(&queued[0]), "Ship this");
}

/// A thread that claims an item for itself is told of the standing approval
/// and its terms: queued while it rests, steered into the turn it runs.
/// A claim renewed, a filing retried, and an ungated item tell it nothing.
#[test]
fn a_thread_claiming_for_itself_is_told_the_standing_approval() {
    let mut lab = lab(any_member);
    let rule = allow_here(&mut lab, None, Limits::default());
    let member = lab.w.member();

    // At rest, then claimed again by it and by the member: told once.
    let idle = lab.worker("Resting");
    let item = parked(&mut lab, "Claimed at rest", &[DEPLOY], &[]);
    lab.w.ok(World::agent(&idle), claim_cmd(&item, None));
    let once = told(&lab, &idle);
    assert_eq!(once.len(), 1, "{once:?}");
    noted(&once[0], &rule, "at rest");
    lab.w.ok(World::agent(&idle), claim_cmd(&item, None));
    lab.w.ok(member.clone(), claim_cmd(&item, Some(&idle)));
    lab.w.ok(World::agent(&idle), Command::ItemRenew(ItemClaim { item: item.clone(), thread: None, lease: HOUR }));
    assert_eq!(told(&lab, &idle), once, "a renewal");

    // Filed claimed, and its blind retry.
    let filer = lab.worker("Filing it");
    let mut file = gated_file(&lab, "Filed claimed", &[DEPLOY], &[], false);
    file.claim = Some(NewClaim { thread: None, lease: HOUR });
    lab.w.file(World::agent(&filer), file.clone());
    let once = told(&lab, &filer);
    assert_eq!(once.len(), 1, "{once:?}");
    noted(&once[0], &rule, "filed claimed");
    lab.w.pass(1_000);
    lab.w.file(World::agent(&filer), file);
    assert_eq!(told(&lab, &filer), once, "a retry");

    // Mid-turn: into that turn, with nothing left queued.
    let busy = lab.worker("At work");
    let started = lab.w.hub(Command::HubTurnWanted(TurnWanted { thread: busy.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    let item = parked(&mut lab, "Claimed mid-turn", &[DEPLOY], &[]);
    let applied = lab.w.ok(World::agent(&busy), claim_cmd(&item, None));
    let steered = events_of(&applied.events, EventKind::ThreadSteered);
    assert_eq!(steered.len(), 1, "{:?}", applied.events);
    noted(steered[0].detail["text"].as_str().unwrap(), &rule, "mid-turn");
    assert!(told(&lab, &busy).is_empty());

    let plain = parked(&mut lab, "Nothing gated", &[], &[]);
    let applied = lab.w.ok(World::agent(&busy), claim_cmd(&plain, None));
    assert!(events_of(&applied.events, EventKind::ThreadSteered).is_empty());
}

/// The rule an `always` made says its asker's words until the member edits
/// it: what he writes instead is his, told to a worker as its terms and to
/// the thread whose ask it answers.
#[test]
fn an_always_rule_the_member_edited_tells_his_words() {
    let mut lab = lab(any_member);
    let (hive, member) = (lab.hive(), lab.w.member());
    let first = parked(&mut lab, "The router", &[DEPLOY], &[]);
    let (ask, _) = raised(&mut lab, World::agent(&hive), None, None, &first, vec![approve("p1", IN_WORDS)]);
    lab.w.ok(member.clone(), answer(&ask.id, "p1", AnswerValue::Always { limits: once_a_day() }, ""));
    let rule = deploy_rule(&lab);
    // Asked while the rule is spent, so still open once it holds again.
    let asker = lab.worker("Asking");
    let second = parked(&mut lab, "The site", &[DEPLOY], &[]);
    let open = ask_deploy(&mut lab, &asker, &second);
    left_open(&open, "the premise: the rule is spent");

    let terms = "Deploy after 6pm, and post the changelog";
    lab.w.ok(member, Command::RuleEdit(RuleEdit { rule: rule.id.clone(), text: Some(terms.into()), origin: None, standing: None, private: None }));
    assert!(matches!(deploy_rule(&lab).origin.said_in, Some(SaidIn::Ask { .. })), "the premise: an `always` still");
    lab.w.pass(DAY + 1);
    let create = start_with(&lab, &second, Some("Ship the site"));
    let worker: ThreadId = made(&lab.w.ok(World::agent(&hive), create));
    let queued = told(&lab, &worker);
    assert!(queued[0].contains(rule.id.as_str()) && queued[0].contains(terms) && !queued[0].contains(IN_WORDS), "{queued:?}");
    assert_eq!(lab.w.ask(&open.id).state, AskState::Withdrawn);
    assert!(told(&lab, &asker).iter().any(|t| t.contains(GO_ON) && t.contains(terms)), "{:?}", told(&lab, &asker));
}

/// An item sent back is approved afresh in its new round: its worker is not
/// told the last round's approval, its ask is judged by every limit of the
/// rule, and where that holds a new use is logged, with its notice, once.
#[test]
fn an_item_sent_back_is_approved_afresh_within_the_rules_limits() {
    let mut lab = lab(any_member);
    let scope = in_lab(&lab);
    let rule = allow_with(&mut lab, scope, None, once_a_day(), Vec::new(), false, true);
    let worker = lab.worker("Deploying");
    let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
    assert_eq!(uses_on(&lab, &rule, &item).iter().map(|u| u.item_round).collect::<Vec<_>>(), vec![Some(0)]);
    sent_back(&mut lab, &item);
    assert_eq!((lab.w.item(&item).round, lab.gate(&item).len()), (1, 0), "the premise: its gate still off");

    let next = lab.worker("Deploying again");
    lab.w.ok(World::agent(&next), claim_cmd(&item, None));
    assert!(told(&lab, &next).iter().all(|t| !t.contains(NOTE)), "{:?}", told(&lab, &next));
    let spent = ask_deploy(&mut lab, &next, &item);
    left_open(&spent, "spent today");
    assert_eq!((all_uses(&lab).len(), use_notices(&lab).len()), (1, 1));

    lab.w.pass(DAY + 1);
    let rev = lab.w.item(&item).rev;
    let holds = ask_deploy(&mut lab, &next, &item);
    answered_by(&holds, &rule, "the next day");
    assert_eq!(lab.w.item(&item).rev, rev, "its gate was off: the item is not written");
    let rounds = |lab: &Lab| uses_on(lab, &rule, &item).iter().map(|u| u.item_round).collect::<Vec<_>>();
    assert_eq!(rounds(&lab), vec![Some(0), Some(1)]);
    assert_eq!(use_notices(&lab).len(), 2, "its notice");
    // Asked again in that round: the same approval, counted once.
    answered_by(&ask_deploy(&mut lab, &next, &item), &rule, "again");
    assert_eq!((rounds(&lab).len(), use_notices(&lab).len()), (2, 2));

    // Marked wrong, this round's lift answers no more, and is not made again.
    lab.w.pass(DAY + 1);
    let seq = uses_on(&lab, &rule, &item)[1].seq;
    let member = lab.w.member();
    lab.w.ok(member, Command::RuleMark(RuleMark { rule: rule.clone(), seq, wrong: true }));
    left_open(&ask_deploy(&mut lab, &next, &item), "marked wrong");
    assert_eq!(rounds(&lab).len(), 2);
}

/// So is one asked about before a rule is added: a rule that does not hold
/// leaves the ask open, and one that does answers it with a use of its own.
#[test]
fn a_rule_added_judges_an_item_sent_back_by_its_limits() {
    let mut lab = lab(any_member);
    let first = allow_here(&mut lab, None, once_a_day());
    let worker = lab.worker("Deploying");
    let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
    sent_back(&mut lab, &item);
    let open = ask_deploy(&mut lab, &worker, &item);
    left_open(&open, "the premise: spent");

    let ended = Limits { ends_at: Some(lab.w.now - 1), ..Limits::default() };
    let ended = allow_here(&mut lab, None, ended);
    assert_eq!(lab.w.ask(&open.id).state, AskState::Open, "an ended rule");
    assert!(uses_on(&lab, &ended, &item).is_empty());

    let holds = allow_here(&mut lab, None, Limits::default());
    let ask = lab.w.ask(&open.id);
    assert_eq!(ask.withdrawn.and_then(|w| w.rule), Some(holds.clone()));
    assert_eq!(uses_on(&lab, &holds, &item).iter().map(|u| u.item_round).collect::<Vec<_>>(), vec![Some(1)]);
    assert_eq!(uses_on(&lab, &first, &item).len(), 1);
}

/// A use logged before uses kept their round is its item's first round's:
/// it answers there as before, and no round after.
#[test]
fn a_use_with_no_round_is_the_first_rounds() {
    let (mut lab, path) = disk_lab("rounds");
    let rule = allow_here(&mut lab, None, Limits::default());
    let worker = lab.worker("Deploying");
    let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
    rusqlite::Connection::open(&path).unwrap().execute("UPDATE r_rule_use SET body = json_remove(body, '$.item_round')", []).unwrap();
    assert_eq!(uses_on(&lab, &rule, &item)[0].item_round, None, "the premise: a legacy row");
    assert!(snapshot(&uses_on(&lab, &rule, &item)[0]).get("item_round").is_none(), "nor written back");
    answered_by(&ask_deploy(&mut lab, &worker, &item), &rule, "its first round");
    assert_eq!(uses_on(&lab, &rule, &item).len(), 1, "no second use");
    sent_back(&mut lab, &item);
    answered_by(&ask_deploy(&mut lab, &worker, &item), &rule, "its second");
    assert_eq!(uses_on(&lab, &rule, &item).iter().map(|u| u.item_round).collect::<Vec<_>>(), vec![None, Some(1)]);
}

/// A rule added while an ask for another gate too is open leaves it whole
/// for the member, on an item or on none, named as its answer or not; and
/// answers one that only words its action.
#[test]
fn a_rule_added_never_answers_an_ask_for_another_gate_too() {
    let mut lab = lab(any_member);
    let asker = lab.worker("Asking first");
    let mut both = Vec::new();
    for (other, gates) in [("spends", &[DEPLOY][..]), ("spends", &[DEPLOY, "spends"]), (" Review ", &[DEPLOY])] {
        let item = parked(&mut lab, "Two gates asked", gates, &[]);
        let ask = lab.raise(&asker, &item, Some(DEPLOY), vec![approve("p1", DEPLOY), approve("p2", other)]);
        both.push((item, ask, gates.len()));
    }
    let raise = |item: Option<ItemId>, title: &str, parts: Vec<NewPart>| {
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item,
            thread: None,
            to: None,
            title: title.into(),
            attachments: Vec::new(),
            blocking: false,
            gate: Some(DEPLOY.into()),
            gates: Vec::new(),
            parts,
            together: false,
            brief: Brief { context: "The release goes out once it is approved: a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        })
    };
    let alone: AskId = made(&lab.w.ok(World::agent(&asker), raise(None, "On no item", vec![approve("p1", DEPLOY), approve("p2", "review")])));
    let worded = parked(&mut lab, "In words", &[DEPLOY], &[]);
    let words = lab.raise(&asker, &worded, Some(DEPLOY), vec![approve("p1", DEPLOY), approve("p2", IN_WORDS)]);

    let mut add = standing_rule(&lab, in_lab(&lab), None, Limits::default(), Vec::new());
    if let Command::RuleAdd(rule) = &mut add {
        rule.answers = vec![both[0].1.clone()];
    }
    let member = lab.w.member();
    let rule: RuleId = made(&lab.w.ok(member, add));
    for (item, ask, gates) in &both {
        assert_eq!(lab.w.ask(ask).state, AskState::Open);
        assert_eq!(lab.gate(item).len(), *gates, "nothing lifted");
        assert!(uses_on(&lab, &rule, item).is_empty());
    }
    assert_eq!(lab.w.ask(&alone).state, AskState::Open, "on no item");
    assert_eq!(lab.w.ask(&words).state, AskState::Withdrawn, "in words");
    assert_eq!(uses_on(&lab, &rule, &worded).len(), 1);
    assert_eq!(told(&lab, &asker).concat().matches(GO_ON).count(), 1, "{:?}", told(&lab, &asker));
}

/// An ask for the gate a claim lifts, still open from when no approval held,
/// is withdrawn by that claim with the rule as its answer, its asker told,
/// and no use logged but the lift's. One that asks for more than that gate,
/// puts it to another member, was declined in part or is held stays open.
#[test]
fn a_claim_a_standing_approval_lifts_withdraws_the_ask_left_open() {
    let (mut lab, path) = disk_lab("stale");
    let sam = second_member(&lab, &path);
    let rule = allow_here(&mut lab, None, once_a_day());
    let member = lab.w.member();
    let spent = parked(&mut lab, "Today's one", &[DEPLOY], &[]);
    let (asker, worker) = (lab.worker("Asking"), lab.worker("Deploying"));
    lab.w.ok(World::agent(&asker), claim_cmd(&spent, None));

    let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
    let mut raise = |to: Option<&MemberId>, parts: Vec<NewPart>| {
        let ask = raised(&mut lab, World::agent(&asker), None, to, &item, parts).0;
        assert_eq!(ask.state, AskState::Open, "the premise: the rule is spent");
        ask.id
    };
    let stale = raise(None, vec![approve("p1", DEPLOY)]);
    let worded = raise(None, vec![approve("p1", IN_WORDS)]);
    let kept = [
        ("another gate", raise(None, vec![approve("p1", DEPLOY), approve("p2", "spends")])),
        ("a choice", raise(None, vec![approve("p1", DEPLOY), choice("p2")])),
        ("a part asked later", raise(None, vec![approve("p1", DEPLOY), once_yes(approve("p2", IN_WORDS))])),
        ("another member's", raise(Some(&sam), vec![approve("p1", DEPLOY)])),
    ];
    // The item waits on the ask's answer: that wait goes with it, and the
    // claim's own write keeps it gone.
    let wait = NewWait { on: WaitOn::Event { pattern: format!("ask.answered:{stale}") }, stuck_after: None, when: None, on_skip: Default::default() };
    lab.w.ok(member, Command::ItemWait(ItemWait { item: item.clone(), on: vec![wait], replace: false }));
    assert_eq!(lab.w.item(&item).open_waits().count(), 1, "the premise: waiting");

    lab.w.pass(DAY + 1);
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
    let row = lab.w.item(&item);
    assert_eq!(row.claim.as_ref().map(|c| &c.thread), Some(&worker));
    assert!(row.gate.is_empty());
    assert_eq!(row.open_waits().count(), 0, "{:?}", row.waits_on);
    for ask in [&stale, &worded] {
        let withdrawn = lab.w.ask(ask).withdrawn.expect("withdrawn");
        assert_eq!((withdrawn.rule.as_ref(), withdrawn.note.as_str()), (Some(&rule), "a rule answers it"));
    }
    for (what, ask) in &kept {
        assert_eq!(lab.w.ask(ask).state, AskState::Open, "{what}");
    }
    assert_eq!(uses_on(&lab, &rule, &item).len(), 1, "the lift's alone");
    assert_eq!(told(&lab, &asker).concat().matches(GO_ON).count(), 2, "{:?}", told(&lab, &asker));
}

/// A standing approval added starts what the hub starts itself and only its
/// gate held back, though nobody asked: in its project, or for the
/// workspace's in each. One not the hub's to start, or with another gate
/// left, stays.
#[test]
fn a_rule_added_starts_the_gated_items_nobody_asked_about() {
    for workspace in [false, true] {
        let mut lab = lab(any_member);
        let item = lab.gated("Nobody asked", &[DEPLOY], true, None);
        let two = lab.gated("Two gates", &[DEPLOY, "spends"], true, None);
        let off = lab.gated("Hive's to place", &[DEPLOY], false, None);
        let scope = if workspace { Scope::Workspace } else { in_lab(&lab) };
        let add = standing_rule(&lab, scope, None, Limits::default(), Vec::new());
        let member = lab.w.member();
        let applied = lab.w.ok(member, add);
        let rule: RuleId = made(&applied);
        let worker = dispatched(&applied, &item).expect("started as the rule is added");
        assert_eq!(lab.claimer(&item), Some(worker.clone()), "workspace: {workspace}");
        noted(&handoff(&lab, &worker), &rule, "its hand-off");
        assert_eq!(all_uses(&lab).len(), 1, "workspace: {workspace}");
        for (left, gates) in [(&two, 2), (&off, 1)] {
            assert!(lab.claimer(left).is_none() && lab.gate(left).len() == gates, "workspace: {workspace}");
        }
    }
}

/// The ask whose `always` answer made the rule is answered, not withdrawn:
/// a claim that rule lifts leaves it open while another part of it is.
#[test]
fn a_claim_never_withdraws_the_ask_its_rule_was_made_from() {
    let mut lab = lab(any_member);
    let member = lab.w.member();
    let (asker, worker) = (lab.worker("Asking"), lab.worker("Deploying"));
    let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
    let (ask, _) = raised(&mut lab, World::agent(&asker), None, None, &item, vec![approve("p1", DEPLOY), approve("p2", IN_WORDS)]);
    lab.w.ok(member, answer(&ask.id, "p1", AnswerValue::Always { limits: Limits::default() }, ""));
    let rule = deploy_rule(&lab);
    assert_eq!((lab.w.ask(&ask.id).state, lab.gate(&item).len()), (AskState::Open, 1), "the premise: half answered, its item still gated");

    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
    assert_eq!(lab.claimer(&item), Some(worker));
    assert!(lab.gate(&item).is_empty() && !uses_on(&lab, &rule.id, &item).is_empty(), "the premise: lifted by that rule");
    let kept = lab.w.ask(&ask.id);
    assert_eq!((kept.state, kept.withdrawn.is_none()), (AskState::Open, true), "its other part is still the member's");
    assert!(told(&lab, &asker).iter().all(|t| !t.contains(GO_ON)), "{:?}", told(&lab, &asker));
}

/// Invariant 9: an ask for a routine's run's thread, whoever raised it, is
/// not answered by a claim a person's thread makes.
#[test]
fn a_claim_never_withdraws_an_ask_for_a_routines_thread() {
    let mut lab = lab(any_member);
    let member = lab.w.member();
    let rule = allow_here(&mut lab, None, Limits::default());
    let run = routine_run(&mut lab);
    let worker = lab.worker("A person's");
    let item = parked(&mut lab, "A person's item", &[DEPLOY], &[]);
    let (ask, _) = raised(&mut lab, member, Some(&run), None, &item, vec![approve("p1", DEPLOY)]);
    assert!(ask.state == AskState::Open && ask.from_routine.is_none(), "the premise: a person raised it, for the run's thread");
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
    assert_eq!(uses_on(&lab, &rule, &item).len(), 1, "the premise: lifted");
    assert_eq!(lab.w.ask(&ask.id).state, AskState::Open);
    assert!(told(&lab, &run).iter().all(|t| !t.contains(GO_ON)), "{:?}", told(&lab, &run));
}

/// A thread whose own claim, start or batch withdraws the ask it raised is
/// told so, with the note the member gave with part of a yes.
#[test]
fn an_asker_that_claims_or_starts_the_item_is_told_the_members_note() {
    const FIRST: &str = "Only after 6pm";
    for how in ["claim", "start", "batch"] {
        let mut lab = lab(any_member);
        let project = lab.project.clone();
        let member = lab.w.member();
        let rule = allow_here(&mut lab, None, once_a_day());
        let other = lab.worker("Using it up");
        let spent = parked(&mut lab, "Today's one", &[DEPLOY], &[]);
        lab.w.ok(World::agent(&other), claim_cmd(&spent, None));

        let asker = if how == "claim" { lab.worker("Asking") } else { lab.hive() };
        let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
        let (ask, _) = raised(&mut lab, World::agent(&asker), None, None, &item, vec![approve("p1", DEPLOY), approve("p2", IN_WORDS)]);
        lab.w.ok(member, answer(&ask.id, "p1", AnswerValue::Yes, FIRST));
        assert_eq!(lab.w.ask(&ask.id).state, AskState::Open, "{how}: the premise: half answered");
        let told_note = |lab: &Lab| told(lab, &asker).iter().filter(|t| t.contains(GO_ON) && t.contains("follow it") && t.contains(FIRST)).count();
        assert_eq!(told_note(&lab), 0, "{how}");

        lab.w.pass(DAY + 1);
        let command = match how {
            "claim" => claim_cmd(&item, None),
            "start" => start_with(&lab, &item, Some("Ship the site")),
            _ => batch(&project, BatchAction::Dispatch, vec![item.clone()]),
        };
        lab.w.ok(World::agent(&asker), command);
        assert!(lab.claimer(&item).is_some(), "{how}");
        assert_eq!(lab.w.ask(&ask.id).withdrawn.and_then(|w| w.rule), Some(rule.clone()), "{how}");
        assert_eq!(told_note(&lab), 1, "{how}: {:?}", told(&lab, &asker));
        assert_eq!(uses_on(&lab, &rule, &item).len(), 1, "{how}: the lift's alone");
    }
}

/// An `always` rule edited to the member's answer in words says those words
/// as theirs, though it names the ask they were said in: another ask, or the
/// very one whose other part made the rule. So does one edited to a wording
/// they said yes to there.
#[test]
fn an_always_rule_edited_to_an_answer_in_words_tells_those_words() {
    const TERMS: &str = "Only staging, never production";
    let wording = || part("p2", serde_json::json!({ "kind": "change", "of": { "kind": "rule" }, "before": "Anywhere", "after": format!("{TERMS}.") }));
    let restart = || approve("p2", "Restart it after");
    let words = || AnswerValue::Text { text: TERMS.into() };
    for (what, same_ask, second_part, said) in [("another ask", false, restart(), words()), ("the same ask", true, restart(), words()), ("a wording accepted", true, wording(), AnswerValue::Yes)] {
        let mut lab = lab(any_member);
        let (hive, member, owner) = (lab.hive(), lab.w.member(), lab.w.owner.clone());
        let first = parked(&mut lab, "The router", &[DEPLOY], &[]);
        let (made_by, _) = raised(&mut lab, World::agent(&hive), None, None, &first, vec![approve("p1", IN_WORDS), second_part]);
        lab.w.ok(member.clone(), answer(&made_by.id, "p1", AnswerValue::Always { limits: once_a_day() }, ""));
        let rule = deploy_rule(&lab);
        assert_eq!(rule.text, IN_WORDS, "the premise: the asker's words");
        let said_in = if same_ask {
            lab.w.ok(member.clone(), answer(&made_by.id, "p2", said, ""));
            made_by.id.clone()
        } else {
            let plain = parked(&mut lab, "Nothing gated", &[], &[]);
            let (ask, _) = raised(&mut lab, World::agent(&hive), None, None, &plain, vec![approve("p1", IN_WORDS)]);
            lab.w.ok(member.clone(), answer(&ask.id, "p1", said, ""));
            ask.id
        };
        let asker = lab.worker("Asking");
        let second = parked(&mut lab, "The site", &[DEPLOY], &[]);
        let open = ask_deploy(&mut lab, &asker, &second);
        left_open(&open, "the premise: the rule is spent");

        let origin = Origin { member: owner, words: TERMS.into(), at: lab.w.now, said_in: Some(SaidIn::Ask { ask: said_in }), thread: None };
        lab.w.ok(member, Command::RuleEdit(RuleEdit { rule: rule.id.clone(), text: Some(TERMS.into()), origin: Some(origin), standing: None, private: None }));
        lab.w.pass(DAY + 1);
        let create = start_with(&lab, &second, Some("Ship the site"));
        let worker: ThreadId = made(&lab.w.ok(World::agent(&hive), create));
        let queued = told(&lab, &worker);
        assert!(queued[0].contains(rule.id.as_str()) && queued[0].contains(TERMS), "{what}: {queued:?}");
        let heard = told(&lab, &asker);
        assert!(heard.iter().any(|t| t.contains(GO_ON) && t.contains(TERMS)), "{what}: {heard:?}");
    }
}

/// The words of an `always` rule nobody edited stay its asker's, though the
/// member's answer to another part of that ask holds them; and words another
/// member gave there are never said as the rule's own member's.
#[test]
fn an_always_rule_never_tells_words_its_member_did_not_give() {
    const TERMS: &str = "Only staging, never production";
    for by_another in [false, true] {
        let (mut lab, path) = disk_lab(if by_another { "anothers-words" } else { "held-words" });
        let (hive, member, owner) = (lab.hive(), lab.w.member(), lab.w.owner.clone());
        let other = second_member(&lab, &path);
        let first = parked(&mut lab, "The router", &[DEPLOY], &[]);
        let (ask, _) = raised(&mut lab, World::agent(&hive), None, None, &first, vec![approve("p1", IN_WORDS), approve("p2", "Restart it after")]);
        lab.w.ok(member.clone(), answer(&ask.id, "p1", AnswerValue::Always { limits: Limits::default() }, ""));
        let rule = deploy_rule(&lab);
        assert_eq!((rule.text.as_str(), &rule.origin.member), (IN_WORDS, &owner), "the premise: the asker's words, the owner's rule");
        let (by, said) = if by_another { (Actor::Member { member: other.clone() }, TERMS.to_owned()) } else { (member.clone(), format!("{IN_WORDS} first, then restart")) };
        lab.w.ok(by, answer(&ask.id, "p2", AnswerValue::Text { text: said }, ""));
        if by_another {
            let origin = Origin { member: owner, words: TERMS.into(), at: lab.w.now, said_in: Some(SaidIn::Ask { ask: ask.id.clone() }), thread: None };
            lab.w.ok(member, Command::RuleEdit(RuleEdit { rule: rule.id.clone(), text: Some(TERMS.into()), origin: Some(origin), standing: None, private: None }));
        }
        let second = parked(&mut lab, "The site", &[DEPLOY], &[]);
        let create = start_with(&lab, &second, Some("Ship the site"));
        let worker: ThreadId = made(&lab.w.ok(World::agent(&hive), create));
        let queued = told(&lab, &worker);
        assert!(queued[0].contains(rule.id.as_str()) && queued[0].contains("every action behind the `deploy` gate"), "by another: {by_another}: {queued:?}");
        assert!(!queued[0].contains(IN_WORDS) && !queued[0].contains(TERMS), "by another: {by_another}: {queued:?}");
    }
}

/// Every day but this one.
fn not_today(lab: &Lab) -> Limits {
    const ALL: [Weekday; 7] = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun];
    let today = Weekday::of(lab.w.now);
    Limits { days: ALL.iter().copied().filter(|d| *d != today).collect(), ..Limits::default() }
}

/// A rule added while an item whose gate is off is asked about answers the
/// ask only where it holds there now, with a use and a notice of its own, in
/// its first round as in one it was sent back for, whatever took the gate off
/// before: a lift of this round marked wrong, or the member's own yes. Two
/// asks it answers are one use.
#[test]
fn a_rule_added_never_answers_an_ungated_item_unjudged() {
    for (by_hand, round) in [(false, 0), (false, 1), (true, 0), (true, 1)] {
        let what = format!("{}, round {round}", if by_hand { "the member's own yes" } else { "a lift marked wrong" });
        let mut lab = lab(any_member);
        let member = lab.w.member();
        let (worker, second) = (lab.worker("Deploying"), lab.worker("Deploying too"));
        let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
        if by_hand {
            lab.approved(&worker, &item, DEPLOY);
            if round > 0 {
                sent_back(&mut lab, &item);
            }
        } else {
            let first = allow_here(&mut lab, None, Limits::default());
            lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
            if round > 0 {
                sent_back(&mut lab, &item);
                answered_by(&ask_deploy(&mut lab, &worker, &item), &first, "the premise: lifted in its second round");
            }
            let seq = uses_on(&lab, &first, &item).into_iter().find(|u| u.item_round == Some(round)).expect("that lift").seq;
            lab.w.ok(member, Command::RuleMark(RuleMark { rule: first, seq, wrong: true }));
        }
        assert_eq!((lab.w.item(&item).round, lab.gate(&item).len()), (round, 0), "{what}: the premise");
        let asks = [ask_deploy(&mut lab, &worker, &item), ask_deploy(&mut lab, &second, &item)];
        for ask in &asks {
            left_open(ask, &what);
        }
        let notices = use_notices(&lab).len();

        // Not today.
        let scope = in_lab(&lab);
        let limits = not_today(&lab);
        let not_today = allow_with(&mut lab, scope.clone(), None, limits, Vec::new(), false, true);
        for ask in &asks {
            assert_eq!(lab.w.ask(&ask.id).state, AskState::Open, "{what}: not today");
        }
        assert_eq!((uses_on(&lab, &not_today, &item).len(), use_notices(&lab).len()), (0, notices), "{what}");
        assert!(told(&lab, &worker).iter().all(|t| !t.contains(GO_ON)), "{what}: {:?}", told(&lab, &worker));

        // Today, once.
        let holds = allow_with(&mut lab, scope, None, once_a_day(), Vec::new(), false, true);
        for (ask, by) in asks.iter().zip([&worker, &second]) {
            assert_eq!(lab.w.ask(&ask.id).withdrawn.and_then(|w| w.rule), Some(holds.clone()), "{what}");
            assert!(told(&lab, by).iter().any(|t| t.contains(GO_ON)), "{what}: {:?}", told(&lab, by));
        }
        assert_eq!(uses_on(&lab, &holds, &item).iter().map(|u| u.item_round).collect::<Vec<_>>(), vec![Some(round)], "{what}: one use");
        assert_eq!(use_notices(&lab).len(), notices + 1, "{what}: its notice");
    }
}

/// An ask that names a gate its item never carried, in any round, though the
/// member said yes to it before, lifts nothing: a rule added answers it, and
/// its one use is left for an item that does carry the gate.
#[test]
fn a_rule_added_spends_no_use_on_a_gate_the_item_never_carried() {
    for (round, yes_before) in [(0, false), (1, false), (0, true), (1, true)] {
        let what = format!("round {round}, a yes before: {yes_before}");
        let mut lab = lab(any_member);
        let (worker, member) = (lab.worker("Asking"), lab.w.member());
        let plain = parked(&mut lab, "Never gated", &[], &[]);
        if yes_before {
            let ask = lab.raise(&worker, &plain, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
            lab.w.ok(member, answer(&ask, "p1", AnswerValue::Yes, ""));
            assert_eq!(used(&lab.w.ask(&ask), "p1"), None, "{what}: the premise: it lifted nothing");
        }
        if round > 0 {
            sent_back(&mut lab, &plain);
        }
        assert_eq!(lab.w.item(&plain).round, round, "{what}: the premise");
        let ask = ask_deploy(&mut lab, &worker, &plain);
        left_open(&ask, &what);

        let rule = allow_here(&mut lab, None, once_a_day());
        assert_eq!(lab.w.ask(&ask.id).withdrawn.and_then(|w| w.rule), Some(rule.clone()), "{what}");
        assert!(all_uses(&lab).is_empty(), "{what}: {:?}", all_uses(&lab));
        let gated = parked(&mut lab, "Gated", &[DEPLOY], &[]);
        lab.w.ok(World::agent(&worker), claim_cmd(&gated, None));
        assert_eq!((uses_on(&lab, &rule, &gated).len(), all_uses(&lab).len()), (1, 1), "{what}: its one use");
    }
}

/// The ways an item comes to be asked about for a gate it does not carry now.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Off {
    /// The member's yes to a part that is no approval lifted it.
    Spend,
    Draft,
    /// The same, for the built-in `spends` gate.
    SpendsGate,
    /// A standing approval lifted it (as its item was claimed, as it was
    /// filed claimed, or as it was asked for), and is for another gate since.
    EditedClaimed,
    EditedFiled,
    EditedAsked,
    /// The item never carried it.
    Never,
    /// Nor here, though the member said yes to a spend asked for that gate.
    NeverSpend,
}

impl Off {
    const ALL: [Off; 8] = [Off::Spend, Off::Draft, Off::SpendsGate, Off::EditedClaimed, Off::EditedFiled, Off::EditedAsked, Off::Never, Off::NeverSpend];

    fn gate(self) -> &'static str {
        if self == Off::SpendsGate { "spends" } else { DEPLOY }
    }

    fn carried(self) -> bool {
        !matches!(self, Off::Never | Off::NeverSpend)
    }

    /// The item, its gate off.
    fn item(self, lab: &mut Lab, worker: &ThreadId) -> ItemId {
        let gates: &[&str] = if self.carried() { &[self.gate()] } else { &[] };
        let member = lab.w.member();
        let said_yes = |lab: &mut Lab, by: &ThreadId, part: NewPart| {
            let item = parked(lab, "Its gate is off", gates, &[]);
            let ask = lab.raise(by, &item, Some(self.gate()), vec![part]);
            lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
            item
        };
        let edited = |lab: &mut Lab, lift: &dyn Fn(&mut Lab) -> ItemId| {
            let rule = allow_here(lab, None, Limits::default());
            let item = lift(lab);
            assert_eq!(uses_on(lab, &rule, &item).len(), 1, "{self:?}: the premise: lifted by the rule");
            let standing = Standing { gate: "review".into(), limits: Limits::default(), per_thing: false, never: Vec::new(), notice_after_use: false };
            lab.w.ok(member.clone(), Command::RuleEdit(RuleEdit { rule, text: None, origin: None, standing: Some(standing), private: None }));
            item
        };
        match self {
            Off::Spend | Off::SpendsGate | Off::NeverSpend => said_yes(lab, worker, spend("p1")),
            Off::Draft => {
                let press = lab.w.role("press", |role| role.drafts_outward = true);
                let project = lab.project.clone();
                let announcer = lab.w.thread_in(&project, &press, "Announcing the build");
                said_yes(lab, &announcer, part("p1", serde_json::json!({ "kind": "draft", "recipient": "Dana Reyes", "text": "The build is out." })))
            }
            Off::EditedClaimed => edited(lab, &|lab| {
                let item = parked(lab, "Its gate is off", gates, &[]);
                lab.w.ok(World::agent(worker), claim_cmd(&item, None));
                item
            }),
            Off::EditedFiled => edited(lab, &|lab| {
                let mut file = gated_file(lab, "Its gate is off", gates, &[], false);
                file.claim = Some(NewClaim { thread: None, lease: HOUR });
                lab.w.file(World::agent(worker), file).0
            }),
            Off::EditedAsked => edited(lab, &|lab| {
                let item = parked(lab, "Its gate is off", gates, &[]);
                ask_deploy(lab, worker, &item);
                item
            }),
            Off::Never => parked(lab, "Its gate is off", gates, &[]),
        }
    }
}

/// A rule for `gate` here, that posts a notice as it is used.
fn allow_gate(lab: &mut Lab, gate: &str, limits: Limits) -> RuleId {
    let mut add = standing_rule_with(lab, in_lab(lab), None, limits, Vec::new(), false, true);
    if let Command::RuleAdd(RuleAdd { kind: RuleKind::Standing { standing }, .. }) = &mut add {
        standing.gate = gate.into();
    }
    let member = lab.w.member();
    made(&lab.w.ok(member, add))
}

/// However the gate came to be off, and in every round, an open ask for it is
/// answered only by a rule that holds there now. That rule is used where the
/// item carried the gate, counted by its limits, and not where it never did.
#[test]
fn a_rule_added_is_always_judged_and_used_only_where_the_gate_came_off() {
    for (off, round) in Off::ALL.into_iter().flat_map(|off| [(off, 0), (off, 1)]) {
        let what = format!("{off:?}, round {round}");
        let mut lab = lab(any_member);
        let worker = lab.worker("Deploying");
        let item = off.item(&mut lab, &worker);
        if round > 0 {
            sent_back(&mut lab, &item);
        }
        assert_eq!((lab.w.item(&item).round, lab.gate(&item).len()), (round, 0), "{what}: the premise");
        let asker = lab.worker("Asking again");
        let ask = lab.raise(&asker, &item, Some(off.gate()), vec![approve("p1", IN_WORDS)]);
        left_open(&lab.w.ask(&ask), &what);

        let limits = not_today(&lab);
        let refused = allow_gate(&mut lab, off.gate(), limits);
        assert_eq!(lab.w.ask(&ask).state, AskState::Open, "{what}: a rule that does not hold today");
        assert!(uses_on(&lab, &refused, &item).is_empty() && use_notices(&lab).is_empty(), "{what}");
        assert!(told(&lab, &asker).iter().all(|t| !t.contains(GO_ON)), "{what}: {:?}", told(&lab, &asker));

        let holds = allow_gate(&mut lab, off.gate(), once_a_day());
        assert_eq!(lab.w.ask(&ask).withdrawn.and_then(|w| w.rule), Some(holds.clone()), "{what}: one that holds");
        assert!(told(&lab, &asker).iter().any(|t| t.contains(GO_ON)), "{what}: {:?}", told(&lab, &asker));
        let used = if off.carried() { vec![Some(round)] } else { Vec::new() };
        assert_eq!(uses_on(&lab, &holds, &item).iter().map(|u| u.item_round).collect::<Vec<_>>(), used, "{what}");
        assert_eq!(use_notices(&lab).len(), used.len(), "{what}: its notice");

        // Once a day: spent, or still whole, for the next item.
        let next = parked(&mut lab, "The next one", &[off.gate()], &[]);
        let claim = claim_cmd(&next, None);
        if off.carried() {
            let refused = lab.w.refused(World::agent(&asker), claim);
            conflict_says(&refused, GATED, &what);
        } else {
            lab.w.ok(World::agent(&asker), claim);
            assert_eq!(uses_on(&lab, &holds, &next).len(), 1, "{what}");
        }
    }
}

/// A gate that came off before items kept which did is told by the use, or
/// the used approval, it left: a rule added is used there as before.
#[test]
fn a_rule_added_is_used_on_an_item_ungated_before_items_kept_it() {
    for by_hand in [false, true] {
        let (mut lab, path) = disk_lab(if by_hand { "legacy-yes" } else { "legacy-use" });
        let worker = lab.worker("Deploying");
        let item = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
        if by_hand {
            lab.approved(&worker, &item, DEPLOY);
        } else {
            let first = allow_here(&mut lab, None, Limits::default());
            lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
            let seq = uses_on(&lab, &first, &item)[0].seq;
            let member = lab.w.member();
            lab.w.ok(member, Command::RuleMark(RuleMark { rule: first, seq, wrong: true }));
        }
        assert_eq!(lab.w.item(&item).lifted, vec![DEPLOY.to_owned()], "the premise: kept now");
        rusqlite::Connection::open(&path).unwrap().execute("UPDATE r_item SET body = json_remove(body, '$.lifted')", []).unwrap();
        assert!(snapshot(&lab.w.item(&item)).get("lifted").is_none(), "the premise: a legacy row");
        let ask = ask_deploy(&mut lab, &worker, &item);
        left_open(&ask, "the premise");
        let rule = allow_here(&mut lab, None, once_a_day());
        assert_eq!(lab.w.ask(&ask.id).withdrawn.and_then(|w| w.rule), Some(rule.clone()));
        assert_eq!(uses_on(&lab, &rule, &item).len(), 1, "by hand: {by_hand}");
    }
}

// ------------------------------- 20. one ask for several of an item's gates

const OUTSIDE: &str = "outside";
const IRREVERSIBLE: &str = "irreversible";
const SPENDS: &str = "spends";
const REVIEW: &str = "review";
const RULES: &str = "rules";

/// An ask about `item` for all of `gates` at once.
fn gates_ask(item: &ItemId, gates: &[&str], parts: Vec<NewPart>) -> Command {
    let Command::AskRaise(mut ask) = gate_ask(None, None, item, parts, Vec::new()) else { unreachable!() };
    ask.gate = None;
    ask.gates = gates.iter().map(|g| (*g).to_owned()).collect();
    Command::AskRaise(ask)
}

/// `by` asks for all of `gates` of `item` in one approval, in words.
fn ask_gates(lab: &mut Lab, by: &ThreadId, item: &ItemId, gates: &[&str]) -> Ask {
    let applied = lab.w.ok(World::agent(by), gates_ask(item, gates, vec![approve("p1", IN_WORDS)]));
    let Output::Raised { ask } = applied.output else { panic!("not raised: {:?}", applied.output) };
    *ask
}

fn named(gates: &[&str]) -> Vec<String> {
    gates.iter().map(|g| (*g).to_owned()).collect()
}

/// The live miss: an item takes two gates and one ask covers both. One yes
/// lifts both in that step, uses its approval, and the item is claimed or
/// started; a gate put back after is never lifted by that yes again.
#[test]
fn one_yes_lifts_every_gate_its_ask_names_and_never_again() {
    let (mut lab, path) = disk_lab("several-gates");
    let project = lab.project.clone();
    let workhorse = lab.workhorse.clone();
    let member = lab.w.member();
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    for start in [true, false] {
        let item = parked(&mut lab, "Release and deploy", &[OUTSIDE, IRREVERSIBLE], &[]);
        refused_cleanly(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, GATED, "before");
        let ask = ask_gates(&mut lab, &hive, &item, &[OUTSIDE, IRREVERSIBLE]);
        assert_eq!((ask.gate.as_deref(), &ask.gates), (Some(OUTSIDE), &named(&[OUTSIDE, IRREVERSIBLE])));
        lab.w.ok(member.clone(), answer(&ask.id, "p1", AnswerValue::Yes, ""));
        assert!(lab.gate(&item).is_empty(), "both lift: {:?}", lab.gate(&item));
        assert!(used(&lab.w.ask(&ask.id), "p1").is_some(), "its approval is used");

        regate(&path, &item, &[IRREVERSIBLE, OUTSIDE]);
        stays_gated(&mut lab, &item, "put back");
        regate(&path, &item, &[]);
        if start {
            lab.w.ok(World::agent(&hive), start_on(&project, &workhorse, &item, "Release"));
        } else {
            lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
        }
        assert!(lab.claimer(&item).is_some());
    }

    // Left for the hub to start: the yes starts it, told of what approved it.
    let auto = lab.gated("Release by itself", &[OUTSIDE, IRREVERSIBLE], true, None);
    let ask = ask_gates(&mut lab, &hive, &auto, &[OUTSIDE, IRREVERSIBLE]);
    let applied = lab.w.ok(member, answer(&ask.id, "p1", AnswerValue::Yes, "After six"));
    let started = dispatched(&applied, &auto).expect("started on the yes");
    let told = handoff(&lab, &started);
    assert!(told.contains("for `outside`, `irreversible`; with: After six"), "{told}");
}

/// A no to one ask for several gates lifts none of them.
#[test]
fn a_no_to_an_ask_for_several_gates_lifts_none() {
    let mut lab = lab(any_member);
    let member = lab.w.member();
    let hive = lab.hive();
    let item = parked(&mut lab, "Release and deploy", &[OUTSIDE, DEPLOY], &[]);
    let ask = ask_gates(&mut lab, &hive, &item, &[OUTSIDE, DEPLOY]);
    lab.w.ok(member, answer(&ask.id, "p1", AnswerValue::No, ""));
    assert_eq!(lab.gate(&item), named(&[OUTSIDE, DEPLOY]));
}

/// Gates the ask does not name stay on, and hold the item, until each is
/// approved too.
#[test]
fn an_ask_for_some_of_an_items_gates_leaves_the_others() {
    let mut lab = lab(any_member);
    let member = lab.w.member();
    let hive = lab.hive();
    let worker = lab.worker("Getting it ready");
    let item = parked(&mut lab, "Release, deploy and pay", &[OUTSIDE, IRREVERSIBLE, SPENDS], &[]);
    let ask = ask_gates(&mut lab, &hive, &item, &[OUTSIDE, IRREVERSIBLE]);
    lab.w.ok(member, answer(&ask.id, "p1", AnswerValue::Yes, ""));
    assert_eq!(lab.gate(&item), named(&[SPENDS]));
    refused_cleanly(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, GATED, "one gate left");
    lab.approved(&hive, &item, SPENDS);
    assert!(lab.gate(&item).is_empty());
    lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
}

/// An ask for a gate Hive decides and one the member does is the member's,
/// whichever is named first; one for gates all Hive's is Hive's. Each gate
/// lifts only on the yes of who decides it.
#[test]
fn an_ask_for_several_gates_is_the_members_if_any_is_and_each_lifts_by_its_decider() {
    let (mut lab, path) = disk_lab("several-deciders");
    let sam = second_member(&lab, &path);
    let member = lab.w.member();
    let project = lab.project.clone();
    let worker = lab.worker("Getting it ready");
    for gates in [[REVIEW, DEPLOY], [DEPLOY, REVIEW]] {
        let item = parked(&mut lab, "Review and deploy", &gates, &[]);
        let ask = ask_gates(&mut lab, &worker, &item, &gates);
        assert_eq!(ask.for_hive, None, "{gates:?}: never Hive's to answer");
        assert!(ask.surfaced_at.is_some(), "{gates:?}: in the Inbox");
    }

    // `deploy` is the owner's alone: another member's yes lifts `review` only.
    let owner = lab.w.owner.clone();
    let mut gates = default_gates();
    gates.push(Gate { name: DEPLOY.into(), decides: Decides::Ask { member: Some(owner) } });
    gates.push(Gate { name: REVIEW.into(), decides: Decides::Hive });
    gates.push(Gate { name: "staging".into(), decides: Decides::Hive });
    lab.w.ok(member.clone(), Command::ProjectSetGates(ProjectSetGates { project, gates }));
    let item = parked(&mut lab, "Review and deploy", &[REVIEW, DEPLOY], &[]);
    let ask = ask_gates(&mut lab, &worker, &item, &[REVIEW, DEPLOY]);
    lab.w.ok(Actor::Member { member: sam }, answer(&ask.id, "p1", AnswerValue::Yes, ""));
    assert_eq!(lab.gate(&item), named(&[DEPLOY]), "the owner's gate stays");
    refused_cleanly(&mut lab, World::agent(&worker), claim_cmd(&item, None), &item, GATED, "the owner's gate");

    let item = parked(&mut lab, "Review and stage", &[REVIEW, "staging"], &[]);
    let ask = ask_gates(&mut lab, &worker, &item, &[REVIEW, "staging"]);
    let hive = ask.for_hive.clone().expect("Hive decides both");
    lab.w.ok(World::agent(&hive), answer(&ask.id, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&item).is_empty(), "{:?}", lab.gate(&item));
}

/// Of several gates the strictest is kept in `gate`, all a client from before
/// `gates` reads, so it never offers in one press what goes outside, cannot
/// be undone or spends; gates alike in that keep the order they were sent in.
#[test]
fn the_strictest_of_an_asks_gates_is_kept_first() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let all = [RULES, DEPLOY, REVIEW, SPENDS, OUTSIDE, IRREVERSIBLE];
    let item = parked(&mut lab, "Release, deploy and pay", &all, &[]);
    let cases: [(&[&str], &[&str], bool); 8] = [
        (&[SPENDS, IRREVERSIBLE], &[IRREVERSIBLE, SPENDS], true),
        (&[RULES, OUTSIDE], &[OUTSIDE, RULES], true),
        (&[RULES, SPENDS], &[SPENDS, RULES], false),
        (&[OUTSIDE, IRREVERSIBLE], &[OUTSIDE, IRREVERSIBLE], true),
        (&[IRREVERSIBLE, OUTSIDE], &[IRREVERSIBLE, OUTSIDE], true),
        (&[DEPLOY, REVIEW], &[DEPLOY, REVIEW], false),
        (&[REVIEW, DEPLOY], &[REVIEW, DEPLOY], false),
        (&all, &[OUTSIDE, IRREVERSIBLE, SPENDS, RULES, DEPLOY, REVIEW], true),
    ];
    for (sent, kept, alone) in cases {
        let ask = ask_gates(&mut lab, &hive, &item, sent);
        assert_eq!((ask.gate.as_deref(), &ask.gates), (Some(kept[0]), &named(kept)), "{sent:?}");
        assert_eq!(ask.outside_or_deleting(), alone, "{sent:?}");
        // As the store gives it back, too.
        assert_eq!(lab.w.ask(&ask.id).gates, named(kept), "{sent:?}");
    }

    // Named in `gate`, a laxer one still comes after.
    let Command::AskRaise(mut raise) = gates_ask(&item, &[IRREVERSIBLE], vec![approve("p1", "Another approval in words")]) else { unreachable!() };
    raise.gate = Some(SPENDS.into());
    let Output::Raised { ask } = lab.w.ok(World::agent(&hive), Command::AskRaise(raise)).output else { panic!("not raised") };
    assert_eq!((ask.gate.as_deref(), &ask.gates), (Some(IRREVERSIBLE), &named(&[IRREVERSIBLE, SPENDS])));
}

/// A standing approval for one gate never answers an ask for that gate and
/// another, whichever is named first and whichever is kept first: not as the
/// ask is raised, nor as the rule is added (even one said to answer that
/// ask), nor as the rule lifts its own gate in a claim.
#[test]
fn a_standing_approval_for_one_gate_never_answers_an_ask_for_several() {
    // The rule's gate, those asked for, and the one kept in `gate`, which is
    // what a rule finds the asks for its gate by.
    for (ruled, gates, first) in [
        (DEPLOY, [DEPLOY, OUTSIDE], OUTSIDE),
        (DEPLOY, [OUTSIDE, DEPLOY], OUTSIDE),
        (DEPLOY, [DEPLOY, REVIEW], DEPLOY),
        (DEPLOY, [REVIEW, DEPLOY], REVIEW),
        (SPENDS, [RULES, SPENDS], SPENDS),
        (IRREVERSIBLE, [SPENDS, IRREVERSIBLE], IRREVERSIBLE),
        (SPENDS, [SPENDS, IRREVERSIBLE], IRREVERSIBLE),
    ] {
        let what = format!("{ruled} of {gates:?}");
        let rule_for = |lab: &Lab, answers: Vec<AskId>| {
            let Command::RuleAdd(mut add) = standing_rule(lab, in_lab(lab), None, Limits::default(), Vec::new()) else { unreachable!() };
            let RuleKind::Standing { standing } = &mut add.kind else { unreachable!() };
            standing.gate = ruled.into();
            add.answers = answers;
            Command::RuleAdd(add)
        };
        let still_open = |lab: &Lab, ask: &Ask, when: &str| {
            let ask = lab.w.ask(&ask.id);
            assert_eq!((ask.state, ask.withdrawn.is_some()), (AskState::Open, false), "{what}: {when}");
            assert!(ask.surfaced_at.is_some(), "{what}: {when}: in the Inbox");
        };

        // The rule comes after the ask, then is there before the next.
        let mut lab = lab(any_member);
        let worker = lab.worker("Getting it ready");
        let item = parked(&mut lab, "Release and deploy", &gates, &[]);
        let before = ask_gates(&mut lab, &worker, &item, &gates);
        assert_eq!(before.gate.as_deref(), Some(first), "{what}: the premise: kept first");
        let (member, add) = (lab.w.member(), rule_for(&lab, Vec::new()));
        let rule: RuleId = made(&lab.w.ok(member, add));
        still_open(&lab, &before, "a rule added after it");
        let next = parked(&mut lab, "Release and deploy again", &gates, &[]);
        let after = ask_gates(&mut lab, &worker, &next, &gates);
        still_open(&lab, &after, "a rule there before it");
        for item in [&item, &next] {
            assert_eq!(lab.gate(item), named(&gates), "{what}: nothing lifted");
        }
        assert!(all_uses(&lab).is_empty(), "{what}: nothing used");

        // Of an item with the rule's gate alone, the rule lifts it in the
        // claim, and the ask for the other gate too stays the member's.
        let only = parked(&mut lab, "Its gate alone", &[ruled], &[]);
        let wider = ask_gates(&mut lab, &worker, &only, &gates);
        still_open(&lab, &wider, "on an item with the rule's gate alone");
        lab.w.ok(World::agent(&worker), claim_cmd(&only, None));
        assert_eq!(uses_on(&lab, &rule, &only).len(), 1, "{what}: the premise: the rule lifted it");
        still_open(&lab, &wider, "its item claimed");
        assert!(told(&lab, &worker).iter().all(|t| !t.contains(GO_ON)), "{what}: {:?}", told(&lab, &worker));

        // Said to answer that very ask.
        let mut lab = self::lab(any_member);
        let worker = lab.worker("Getting it ready");
        let item = parked(&mut lab, "Release and deploy", &gates, &[]);
        let ask = ask_gates(&mut lab, &worker, &item, &gates);
        let (member, add) = (lab.w.member(), rule_for(&lab, vec![ask.id.clone()]));
        lab.w.ok(member, add);
        still_open(&lab, &ask, "named by the rule");
        assert_eq!(lab.gate(&item), named(&gates), "{what}: named by the rule");
    }
}

/// `always` makes a standing approval for one gate, so an ask for several
/// takes none: it says so from its first write, and one given is refused
/// with nothing kept.
#[test]
fn always_is_refused_on_an_ask_for_several_gates() {
    let mut lab = lab(any_member);
    let member = lab.w.member();
    let hive = lab.hive();
    let item = parked(&mut lab, "Release and deploy", &[OUTSIDE, DEPLOY], &[]);
    let ask = ask_gates(&mut lab, &hive, &item, &[OUTSIDE, DEPLOY]);
    assert_eq!(ask.always_scope, Some(AlwaysScope::Refused));
    let rev = lab.w.store.revision();
    let refused = lab.w.refused(member.clone(), answer(&ask.id, "p1", AnswerValue::Always { limits: Limits::default() }, ""));
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("one gate at a time")), "{refused:?}");
    assert_eq!(lab.w.store.revision(), rev, "nothing was written");
    assert!(lab.w.store.all::<Rule>().unwrap().iter().all(|r| r.standing().is_none()), "no standing approval");
    assert_eq!((lab.w.ask(&ask.id).state, lab.gate(&item)), (AskState::Open, named(&[OUTSIDE, DEPLOY])));

    // One gate, however it is sent, takes it still.
    let one = parked(&mut lab, "Deploy", &[DEPLOY], &[]);
    let ask = ask_gates(&mut lab, &hive, &one, &[DEPLOY, DEPLOY]);
    assert_eq!((ask.gate.as_deref(), ask.gates.len()), (Some(DEPLOY), 0), "kept as an ask for one gate is");
    assert!(matches!(ask.always_scope, Some(AlwaysScope::Project { .. })), "{:?}", ask.always_scope);
    lab.w.ok(member, answer(&ask.id, "p1", AnswerValue::Always { limits: Limits::default() }, ""));
    assert!(lab.gate(&one).is_empty());
}

/// Every gate named is held to what one alone is: known here, never one
/// Pill keeps for its own asks, never blank, with a required part that
/// acts. Refused, nothing is written. Raised, it is never rewritten.
#[test]
fn every_gate_of_an_ask_is_checked_and_the_ask_never_rewritten() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let member = lab.w.member();
    let item = parked(&mut lab, "Release and deploy", &[OUTSIDE, DEPLOY], &[]);
    let yes = || vec![approve("p1", IN_WORDS)];
    let many: Vec<String> = (0..17).map(|n| format!("gate-{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    let optional = || {
        let mut part = approve("p2", IN_WORDS);
        part.required = false;
        vec![approve("p1", IN_WORDS), part]
    };
    let remote = format!("job.remote:{}:-", lab.mac);
    for (gates, parts, says) in [
        (vec![OUTSIDE, "launch"], yes(), "`launch` is not one of the project's gates"),
        (vec![OUTSIDE, ""], yes(), "has a name"),
        (vec!["  ", OUTSIDE], yes(), "has a name"),
        (vec![OUTSIDE, remote.as_str()], yes(), "a gate Pill keeps for its own asks"),
        (vec![remote.as_str(), OUTSIDE], yes(), "a gate Pill keeps for its own asks"),
        (vec![OUTSIDE, "channel.send:x:y"], yes(), "a gate Pill keeps for its own asks"),
        (many, yes(), "at most 16 gates"),
        (vec![OUTSIDE, DEPLOY], vec![choice("p1")], "at least one required approval"),
        // Only the second gate is one the item takes.
        (vec![SPENDS, DEPLOY], vec![choice("p1")], "`deploy` gate needs at least one required approval"),
        (vec![OUTSIDE, DEPLOY], optional(), "no optional ones"),
    ] {
        for by in [World::agent(&hive), member.clone()] {
            let (asks, rev) = (lab.w.store.all::<Ask>().unwrap().len(), lab.w.store.revision());
            let refused = lab.w.refused(by, gates_ask(&item, &gates, parts.clone()));
            assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains(says)), "{gates:?}: {refused:?}");
            assert_eq!((lab.w.store.all::<Ask>().unwrap().len(), lab.w.store.revision()), (asks, rev), "{gates:?}: nothing was written");
        }
    }

    let ask = ask_gates(&mut lab, &hive, &item, &[OUTSIDE, DEPLOY]);
    let update: Command = serde_json::from_value(serde_json::json!({ "name": "ask.update", "args": { "ask": ask.id, "reason": "Said more gently", "title": "All good?" } })).unwrap();
    let rev = lab.w.store.revision();
    let refused = lab.w.refused(World::agent(&hive), update);
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("an ask for a gate stays as it was raised")), "{refused:?}");
    assert_eq!(lab.w.store.revision(), rev, "nothing was written");
}

/// A blind retry of an ask for several gates is the ask it repeats; one for
/// the same first gate and another second is an ask of its own.
#[test]
fn a_retried_ask_for_several_gates_is_the_same_ask() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let item = parked(&mut lab, "Release and deploy", &[OUTSIDE, DEPLOY], &[]);
    let first = ask_gates(&mut lab, &hive, &item, &[OUTSIDE, DEPLOY]);
    assert_eq!(ask_gates(&mut lab, &hive, &item, &[OUTSIDE, DEPLOY]).id, first.id);
    let other = ask_gates(&mut lab, &hive, &item, &[OUTSIDE, SPENDS]);
    let one = ask_gates(&mut lab, &hive, &item, &[OUTSIDE]);
    assert!(other.id != first.id && one.id != first.id && one.id != other.id);
}

// -------------------- 21. a part that acts on the member's own yes alone

/// Each part that acts on the member's own yes alone, by its kind.
fn own_yes_parts() -> Vec<(&'static str, serde_json::Value)> {
    vec![
        ("outward_draft", serde_json::json!({ "kind": "outward_draft", "channel": "email", "to": ["alex@supplier.example"], "subject": "Released", "body": "Hi Alex,\n\nIt is out.\n\nThanks", "integration_id": "gmail", "profile": "Work" })),
        ("preflight_approval", preflight_deploy()),
        ("secret_lease", serde_json::json!({ "kind": "secret_lease", "vault_integration": "bitwarden", "item_name": "Cloudflare API token", "target_host": "api.cloudflare.com", "ttl_secs": 900, "why": "Purge the cache after the deploy", "env": "CLOUDFLARE_API_TOKEN" })),
        ("vault_unlock", serde_json::json!({ "kind": "vault_unlock", "secret": "DEPLOY_KEY", "action": "secret_env", "reason": "Deploy the site" })),
    ]
}

fn preflight_deploy() -> serde_json::Value {
    serde_json::json!({ "kind": "preflight_approval", "category": "deploy", "action": "Deploy the site", "target": "Production", "undo": "Roll back to the last deploy", "integration_id": "vercel" })
}

/// Who decides the `deploy` gate of `lab`, from now on.
fn decided_by(lab: &mut Lab, decides: Decides) {
    let mut gates = default_gates();
    gates.push(Gate { name: DEPLOY.into(), decides });
    let (project, member) = (lab.project.clone(), lab.w.member());
    lab.w.ok(member, Command::ProjectSetGates(ProjectSetGates { project, gates }));
}

/// Writes a yes to the first part of `ask` as an older hub kept it: by
/// `by`, or the Hive thread `hive`, come through `through`.
fn kept_yes(path: &std::path::Path, ask: &AskId, at: Millis, by: Option<&MemberId>, hive: Option<&ThreadId>, through: &str) {
    let mut given = serde_json::json!({ "value": { "kind": "yes" }, "at": at, "through": through });
    if let Some(by) = by {
        given["by"] = serde_json::json!(by);
    }
    if let Some(hive) = hive {
        given["hive"] = serde_json::json!(hive);
    }
    let rows = rusqlite::Connection::open(path)
        .unwrap()
        .execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].answer', json(?1)) WHERE id = ?2", rusqlite::params![given.to_string(), ask.as_str()])
        .unwrap();
    assert_eq!(rows, 1);
}

/// A yes the owner's assistant or Hive gave for the member, kept from
/// before the record refused one to a part that is his alone, lifts no
/// gate, whoever decides it: neither as the ask's last part is answered,
/// nor as the item is claimed, started or dispatched after. The same row
/// with his own yes on it lifts the gate.
#[test]
fn a_kept_yes_given_for_the_member_never_lifts_a_gate_only_his_own_may() {
    let (mut lab, path) = disk_lab("own-yes");
    let hive = lab.hive();
    let owner = lab.w.owner.clone();
    let member = lab.w.member();
    for (policy, decides) in [("any member", Decides::Ask { member: None }), ("the named member", Decides::Ask { member: Some(owner.clone()) }), ("Hive", Decides::Hive)] {
        decided_by(&mut lab, decides);
        for (kind, spec) in own_yes_parts() {
            for (whose, by, by_hive, through) in [("the assistant's", Some(&owner), None, pill_proto::ask::ASSISTANT_THROUGH), ("Hive's", None, Some(&hive), ""), ("a Hive's naming him", Some(&owner), Some(&hive), "")] {
                let what = format!("{kind}, {whose} yes, decided by {policy}");
                let item = parked(&mut lab, &what, &[DEPLOY], &[]);
                let question = part("p2", serde_json::json!({ "kind": "text", "question": "Which build?" }));
                let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![part("p1", spec.clone()), question]);
                let now = lab.w.now;
                kept_yes(&path, &ask, now, by, by_hive, through);

                // Its last part answered now: the ask is, the gate stays.
                lab.w.ok(member.clone(), answer(&ask, "p2", AnswerValue::Text { text: "The signed one".into() }, ""));
                let row = lab.w.ask(&ask);
                assert_eq!(row.state, AskState::Answered, "{what}: the premise");
                assert!(row.parts[0].answer.as_ref().is_some_and(|given| given.value == AnswerValue::Yes && given.lapsed.is_none()), "{what}: the premise: {:?}", row.parts[0].answer);
                assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "{what}: as it was answered");
                stays_gated(&mut lab, &item, &what);

                // The same row, the yes his own: the claim goes through.
                kept_yes(&path, &ask, now, Some(&owner), None, "web");
                let worker = lab.worker("Getting it ready");
                lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
                assert!(lab.gate(&item).is_empty(), "{what}: his own yes lifts it");
                assert_eq!(lab.claimer(&item), Some(worker), "{what}: claimed");
            }
        }
    }
}

/// The member's own yes to a pre-flight, given in Inbox, lifts its gate and
/// starts the task. His assistant's is refused and lifts nothing, while its
/// yes to an ordinary approval lifts the gate still: that say is its own.
#[test]
fn a_preflights_gate_waits_for_the_members_own_yes_and_an_approvals_takes_his_assistants() {
    let (mut lab, _path) = disk_lab("own-yes-given");
    let hive = lab.hive();
    let owner = lab.w.owner.clone();
    let member = lab.w.member();
    let assistant = owners_assistant(&mut lab.w);
    for (policy, decides) in [("any member", Decides::Ask { member: None }), ("the named member", Decides::Ask { member: Some(owner.clone()) })] {
        decided_by(&mut lab, decides);
        let item = lab.gated(&format!("Pre-flight, {policy}"), &[DEPLOY], true, None);
        let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![part("p1", preflight_deploy())]);
        let refused = lab.w.refused(World::agent(&assistant), answer(&ask, "p1", AnswerValue::Yes, ""));
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("approved by the member alone")), "{policy}: {refused:?}");
        assert_eq!(lab.gate(&item), vec![DEPLOY.to_owned()], "{policy}: his assistant's");
        let applied = lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
        assert!(lab.gate(&item).is_empty() && dispatched(&applied, &item).is_some(), "{policy}: his own lifts it, and it starts");

        let item = lab.gated(&format!("Approval, {policy}"), &[DEPLOY], true, None);
        let ask = lab.raise(&hive, &item, Some(DEPLOY), vec![approve("p1", DEPLOY)]);
        let applied = lab.w.ok(World::agent(&assistant), answer(&ask, "p1", AnswerValue::Yes, ""));
        let given = lab.w.ask(&ask).parts[0].answer.clone().expect("answered");
        assert_eq!((given.by.as_ref(), given.through.as_str()), (Some(&owner), pill_proto::ask::ASSISTANT_THROUGH), "{policy}: the premise: his assistant's");
        assert!(lab.gate(&item).is_empty() && dispatched(&applied, &item).is_some(), "{policy}: an approval takes his assistant's yes");
    }
}

// ------------- a gated item never waits on an ask that cannot lift its gate
// (`itm_01MB19S64J9N27FV0NWGPG96SX`)

/// An ask in `thread`'s conversation, about `item` or nothing, for `gates`.
fn loose_ask(thread: &ThreadId, item: Option<&ItemId>, gates: &[&str], parts: Vec<NewPart>) -> Command {
    let Command::AskRaise(mut ask) = gate_ask(Some(thread), None, &GHOST_ITEM.parse().unwrap(), parts, Vec::new()) else { unreachable!() };
    ask.item = item.cloned();
    ask.title = "Send the release note?".into();
    ask.gate = match gates {
        [one] => Some((*one).to_owned()),
        _ => None,
    };
    ask.gates = if gates.len() > 1 { named(gates) } else { Vec::new() };
    Command::AskRaise(ask)
}

/// The member raises [`loose_ask`] for `thread`: open.
fn loose(lab: &mut Lab, thread: &ThreadId, item: Option<&ItemId>, gates: &[&str], parts: Vec<NewPart>) -> AskId {
    let applied = lab.w.ok(lab.w.member(), loose_ask(thread, item, gates, parts));
    let Output::Raised { ask } = applied.output else { panic!("not raised: {:?}", applied.output) };
    assert_eq!((ask.state, ask.item.as_ref()), (AskState::Open, item), "the premise");
    ask.id
}

fn example(id: &str, kind: PartKind) -> NewPart {
    let mut part: NewPart = serde_json::from_value(kind.example()).expect("an example is a part");
    part.id = Some(id.into());
    part
}

fn answered_event(ask: &AskId) -> String {
    format!("ask.answered:{ask}")
}

fn event_wait(event: &str) -> NewWait {
    NewWait { on: WaitOn::Event { pattern: event.into() }, stuck_after: None, when: None, on_skip: Default::default() }
}

/// Every way an item there already is set to wait on `event`.
fn waits_set(item: &ItemId, event: &str) -> [(&'static str, Command); 4] {
    [
        ("item.wait", Command::ItemWait(ItemWait { item: item.clone(), on: vec![event_wait(event)], replace: false })),
        (
            "wait.add",
            Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: item.clone() }, on: WaitOn::Event { pattern: event.into() }, why: "Goes on once approved.".into(), stuck_after: None }),
        ),
        ("item.park", Command::ItemPark(ItemPark { item: item.clone(), until: None, event: Some(event.into()), epoch: None })),
        ("wake.set", Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item: item.clone() }, due_at: None, event: Some(event.into()) })),
    ]
}

fn filed_waiting(lab: &Lab, title: &str, gates: &[&str], ask: &AskId) -> Command {
    let mut file = gated_file(lab, title, gates, &[], false);
    file.waits_on = vec![event_wait(&answered_event(ask))];
    Command::ItemFile(file)
}

/// What a wait on `ask`, for `gates` of an item it is not about, is told.
fn cannot_lift(ask: &AskId, gates: &str) -> String {
    let which = if gates.contains(',') { "gates" } else { "gate" };
    format!("`{ask}` is not about this item, so its answer will not lift its {which} ({gates}); file the gated item first without `claim` and raise its approval ask with `ask_raise` naming this item and its `gate`, or file an ungated item only after `{ask}` is approved")
}

/// `command` is refused as a conflict in exactly `words`, and nothing at
/// all is written: no item, wake or thread, and no revision.
fn wait_refused(lab: &mut Lab, actor: Actor, command: Command, words: &str, what: &str) {
    let rows = |lab: &Lab| (snapshot(&lab.w.store.all::<Item>().unwrap()), snapshot(&lab.w.store.all::<Wake>().unwrap()), thread_count(lab), lab.w.store.revision());
    let before = rows(lab);
    match lab.w.refused(actor, command) {
        Rejected::Conflict { reason } => assert_eq!(reason, words, "{what}"),
        other => panic!("{what}: refused as {other:?}, not as a conflict"),
    }
    assert!(rows(lab) == before, "{what}: something was written");
}

/// Every way to wait on `ask` is refused for an item gated by `gates`:
/// filed waiting on it, or set to once filed.
fn every_wait_refused(lab: &mut Lab, gates: &[&str], ask: &AskId, says: &str, what: &str) {
    let hive = lab.hive();
    let words = cannot_lift(ask, says);
    let file = filed_waiting(lab, &format!("Send it: {what}"), gates, ask);
    wait_refused(lab, World::agent(&hive), file, &words, &format!("item.file, {what}"));
    let item = parked(lab, &format!("There already: {what}"), gates, &[]);
    for (how, command) in waits_set(&item, &answered_event(ask)) {
        wait_refused(lab, World::agent(&hive), command.clone(), &words, &format!("{how} by Hive, {what}"));
        let member = lab.w.member();
        wait_refused(lab, member, command, &words, &format!("{how} by the member, {what}"));
    }
}

/// The live miss: an approval raised before its task was filed, about no
/// item, then waited on by the task it was meant for. Its yes could never
/// lift the task's gate, so the wait is refused however it is set, while
/// the ask is open and once it is answered, whether the ask names the gate,
/// approves that action, or is itself the draft or spend.
#[test]
fn a_gated_item_never_waits_on_an_ask_about_no_item_for_its_gate() {
    for (what, gate, asks_gate, spec) in [
        ("an ask for the gate", OUTSIDE, true, approve("p1", OUTSIDE)),
        ("an approval of the action", OUTSIDE, false, approve("p1", OUTSIDE)),
        ("a draft", OUTSIDE, false, example("p1", PartKind::Draft)),
        ("a spend", SPENDS, false, spend("p1")),
    ] {
        let mut lab = lab(any_member);
        let hive = lab.hive();
        let gates: &[&str] = if asks_gate { &[gate] } else { &[] };
        let ask = loose(&mut lab, &hive, None, gates, vec![spec]);
        every_wait_refused(&mut lab, &[gate], &ask, gate, &format!("{what}, open"));

        let member = lab.w.member();
        lab.w.ok(member, answer(&ask, "p1", AnswerValue::Yes, ""));
        assert_eq!(lab.w.ask(&ask).state, AskState::Answered, "{what}: the premise");
        every_wait_refused(&mut lab, &[gate], &ask, gate, &format!("{what}, answered"));
    }

    let mut lab = lab(any_member);
    let hive = lab.hive();
    let ask = loose(&mut lab, &hive, None, &[], vec![part("p1", own_yes_parts().remove(0).1)]);
    every_wait_refused(&mut lab, &[OUTSIDE], &ask, OUTSIDE, "an outward draft, open");
}

/// Nor on an ask about another item, whose id the refusal never tells: it
/// reads as for an ask about none.
#[test]
fn a_gated_item_never_waits_on_another_items_ask_for_its_gate() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let other = parked(&mut lab, "Another send", &[OUTSIDE], &[]);
    let ask = loose(&mut lab, &hive, Some(&other), &[OUTSIDE], vec![approve("p1", OUTSIDE)]);
    assert!(!cannot_lift(&ask, OUTSIDE).contains(other.as_str()), "the words compared to never name it");
    every_wait_refused(&mut lab, &[OUTSIDE], &ask, OUTSIDE, "another item's, open");
    let member = lab.w.member();
    lab.w.ok(member, answer(&ask, "p1", AnswerValue::Yes, ""));
    assert!(lab.gate(&other).is_empty(), "the premise: it lifted its own item's");
    every_wait_refused(&mut lab, &[OUTSIDE], &ask, OUTSIDE, "another item's, answered");
}

/// Each way still takes the item's own ask, whose yes ends the wait and
/// lifts the gate: in that same step, or, for an item it brings back from
/// being parked (only an open item's gate lifts on an answer), as the item
/// is claimed, with no second ask.
#[test]
fn a_gated_item_still_waits_on_its_own_ask() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let member = lab.w.member();
    let worker = lab.worker("Sending it");
    for at in 0..4 {
        let item = parked(&mut lab, &format!("Send note {at}"), &[OUTSIDE], &[]);
        let ask = loose(&mut lab, &hive, Some(&item), &[OUTSIDE], vec![approve("p1", OUTSIDE)]);
        let (how, command) = waits_set(&item, &answered_event(&ask))[at].clone();
        lab.w.ok(World::agent(&hive), command);
        let pending = |lab: &Lab| lab.w.store.all::<Wake>().unwrap().iter().filter(|w| w.state == WakeState::Pending && w.event.as_deref() == Some(answered_event(&ask).as_str())).count();
        assert_eq!(pending(&lab), 1, "{how}: the premise: it waits");
        lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
        let row = lab.w.item(&item);
        assert_eq!(row.gate.is_empty(), how != "item.park", "{how}: lifted by the yes, unless parked");
        assert_eq!((row.state, row.open_waits().count(), pending(&lab)), (ItemState::Open, 0, 0), "{how}: waits no more");
        lab.w.ok(World::agent(&worker), claim_cmd(&item, None));
        assert!(lab.gate(&item).is_empty(), "{how}: claimed, ungated");
    }
}

/// What a gated item may wait on first, its own approval asked for after:
/// a question, and an ask for a gate it does not have. An item with no
/// gate waits on any, and so does a thread.
#[test]
fn a_wait_on_an_ask_for_something_else_is_set_as_before() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let member = lab.w.member();
    for (what, gates, asks, spec) in [
        ("a question", vec![OUTSIDE], vec![], choice("p1")),
        ("another gate's ask", vec![OUTSIDE], vec![SPENDS], approve("p1", SPENDS)),
        ("a draft, its ask for another gate", vec![OUTSIDE], vec![DEPLOY], example("p1", PartKind::Draft)),
        ("a spend, on an outside item", vec![OUTSIDE], vec![], spend("p1")),
        ("no gate on the item", vec![], vec![OUTSIDE], approve("p1", OUTSIDE)),
    ] {
        let ask = loose(&mut lab, &hive, None, &asks, vec![spec]);
        let file = filed_waiting(&lab, &format!("Filed: {what}"), &gates, &ask);
        lab.w.ok(World::agent(&hive), file);
        for (at, (how, _)) in waits_set(&GHOST_ITEM.parse().unwrap(), "").iter().enumerate() {
            let item = parked(&mut lab, &format!("{how}: {what}"), &gates, &[]);
            let (_, command) = waits_set(&item, &answered_event(&ask))[at].clone();
            lab.w.ok(World::agent(&hive), command);
        }
    }

    let ask = loose(&mut lab, &hive, None, &[OUTSIDE], vec![approve("p1", OUTSIDE)]);
    lab.w.ok(member, Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: hive }, due_at: None, event: Some(answered_event(&ask)) }));
}

/// A gated item's question answered, Hive is woken for it, gated still, to
/// raise its approval.
#[test]
fn a_gated_items_question_answered_wakes_hive_to_ask_for_its_gate() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let member = lab.w.member();
    let policy = serde_json::json!({ "name": "project.set_check_in_policy", "args": { "project": project, "route_item_events_to_owner": false } });
    lab.w.ok(member.clone(), serde_json::from_value(policy).unwrap());
    let worker = lab.worker("Getting it ready");
    let ask = loose(&mut lab, &worker, None, &[], vec![choice("p1")]);
    let file = filed_waiting(&lab, "Send the note", &[OUTSIDE], &ask);
    let Output::Filed { item, .. } = lab.w.ok(member.clone(), file).output else { panic!("not filed") };
    lab.w.pass(HOUR);

    let applied = lab.w.ok(member, answer(&ask, "p1", pick("a"), ""));
    let row = lab.w.item(&item);
    assert_eq!((row.open_waits().count(), row.gate, row.claim.is_none()), (0, named(&[OUTSIDE]), true), "waits no more, gated still");
    let told = events_of(&applied.events, EventKind::HiveTold);
    assert!(told.iter().any(|e| e.row.id == item.as_str()), "{told:?}");
}

/// An approval asked only after a choice counts while it may still come to
/// be asked, and once it was; answered without it, the ask was never for
/// the gate and is waited on as any question.
#[test]
fn an_approval_never_asked_for_is_no_ask_for_the_gate() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let member = lab.w.member();
    let parts = || vec![choice("p1"), on_a(approve("p2", OUTSIDE))];
    let asked = loose(&mut lab, &hive, None, &[], parts());
    every_wait_refused(&mut lab, &[OUTSIDE], &asked, OUTSIDE, "may yet be asked");
    lab.w.ok(member.clone(), answer(&asked, "p1", pick("a"), ""));
    lab.w.ok(member.clone(), answer(&asked, "p2", AnswerValue::Yes, ""));
    every_wait_refused(&mut lab, &[OUTSIDE], &asked, OUTSIDE, "asked and approved");

    let never = loose(&mut lab, &hive, None, &[], parts());
    lab.w.ok(member, answer(&never, "p1", pick("b"), ""));
    assert_eq!(lab.w.ask(&never).state, AskState::Answered, "the premise: answered without it");
    let file = filed_waiting(&lab, "Hold the note", &[OUTSIDE], &never);
    lab.w.ok(World::agent(&hive), file);
    for (at, (how, _)) in waits_set(&GHOST_ITEM.parse().unwrap(), "").iter().enumerate() {
        let item = parked(&mut lab, &format!("Held: {how}"), &[OUTSIDE], &[]);
        let (_, command) = waits_set(&item, &answered_event(&never))[at].clone();
        lab.w.ok(World::agent(&hive), command);
    }
}

/// An ask for the item's gate out of sight, across a sealed wall or of
/// another project, open or answered, is refused word for word as one that
/// is not there: never told apart by the gate it is for.
#[test]
fn a_gate_ask_out_of_sight_reads_as_one_that_is_not_there() {
    let mut lab = lab(any_member);
    let project = lab.project.clone();
    let member = lab.w.member();
    let hive = lab.hive();
    let open = lab.w.project("Open work");
    let root = lab.w.thread(Some(&open), "Open root");
    let mut create = new_thread(Some(&project), "Under an open root");
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    let straddler: ThreadId = made(&lab.w.ok(member.clone(), Command::ThreadCreate(create)));
    let item = parked(&mut lab, "Send the client's note", &[OUTSIDE], &[]);
    let vault: CompartmentId = made(&lab.w.ok(member.clone(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    lab.w.ok(member.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project, compartment: Some(vault) }));

    const GHOST_ASK: &str = "ask_01M9ZZZZZZZZZZZZZZZZZZZZZZ";
    let ghost: AskId = GHOST_ASK.parse().unwrap();
    for (what, thread) in [("across the wall", &straddler), ("another project's", &root)] {
        let ask = loose(&mut lab, thread, None, &[OUTSIDE], vec![approve("p1", OUTSIDE)]);
        for state in ["open", "answered"] {
            if state == "answered" {
                lab.w.ok(member.clone(), answer(&ask, "p1", AnswerValue::Yes, ""));
            }
            for actor in [World::agent(&hive), member.clone()] {
                let pairs = std::iter::once((("item.file", filed_waiting(&lab, "Send it", &[OUTSIDE], &ask)), ("item.file", filed_waiting(&lab, "Send it", &[OUTSIDE], &ghost))))
                    .chain(waits_set(&item, &answered_event(&ask)).into_iter().zip(waits_set(&item, &answered_event(&ghost))))
                    .collect::<Vec<_>>();
                for ((how, kept), (_, missing)) in pairs {
                    let rev = lab.w.store.revision();
                    let kept = lab.w.refused(actor.clone(), kept);
                    let missing = lab.w.refused(actor.clone(), missing);
                    assert!(matches!(&kept, Rejected::Invalid { .. }) && kept.to_string().contains("names no ask whose answer reaches it"), "{how}, {what}, {state}: {kept:?}");
                    assert_eq!(format!("{kept:?}").replace(ask.as_str(), "<id>"), format!("{missing:?}").replace(GHOST_ASK, "<id>"), "{how}, {what}, {state}");
                    assert_eq!(lab.w.store.revision(), rev, "{how}, {what}, {state}: nothing was written");
                }
            }
        }
    }
}

/// A withdrawn ask for the gate is refused as withdrawn, as ever.
#[test]
fn a_withdrawn_gate_ask_is_refused_as_withdrawn() {
    let mut lab = lab(any_member);
    let hive = lab.hive();
    let ask = loose(&mut lab, &hive, None, &[OUTSIDE], vec![approve("p1", OUTSIDE)]);
    let withdraw = serde_json::json!({ "name": "ask.withdraw", "args": { "ask": ask, "note": "" } });
    lab.w.ok(lab.w.member(), serde_json::from_value(withdraw).unwrap());
    let item = parked(&mut lab, "Send the note", &[OUTSIDE], &[]);
    let words = format!("{ask} was withdrawn and will never be answered; wait on something else");
    let file = filed_waiting(&lab, "Send it", &[OUTSIDE], &ask);
    wait_refused(&mut lab, World::agent(&hive), file, &words, "item.file");
    for (how, command) in waits_set(&item, &answered_event(&ask)) {
        wait_refused(&mut lab, World::agent(&hive), command, &words, how);
    }
}

/// The refusal names each gate of the item the ask is for once, in the
/// item's order, three at most and the rest counted; never one the ask is
/// not for.
#[test]
fn a_refused_wait_names_each_gate_once_and_counts_the_rest() {
    let (mut lab, path) = disk_lab("wait-gates");
    let hive = lab.hive();
    let ask = loose(&mut lab, &hive, None, &[OUTSIDE, IRREVERSIBLE, SPENDS, DEPLOY], vec![approve("p1", IN_WORDS)]);
    for (gates, says) in [
        (vec![OUTSIDE, OUTSIDE], "outside"),
        (vec![REVIEW, DEPLOY, OUTSIDE, DEPLOY], "deploy, outside"),
        (vec![SPENDS, DEPLOY, SPENDS, OUTSIDE], "spends, deploy, outside"),
        (vec![DEPLOY, OUTSIDE, DEPLOY, SPENDS, OUTSIDE, IRREVERSIBLE], "deploy, outside, spends, +1 more"),
    ] {
        let item = parked(&mut lab, &format!("Release: {says}"), &[DEPLOY], &[]);
        regate(&path, &item, &gates);
        assert_eq!(lab.gate(&item), named(&gates), "the premise");
        for (how, command) in waits_set(&item, &answered_event(&ask)) {
            wait_refused(&mut lab, World::agent(&hive), command, &cannot_lift(&ask, says), &format!("{how}: {says}"));
        }
    }
}
