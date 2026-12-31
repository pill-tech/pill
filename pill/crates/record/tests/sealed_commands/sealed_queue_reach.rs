//! A queue entry stays in the compartment of what waits.
//!
//! A queue entry is placed by who waits (`QueueEntry::who`), never by the
//! project it was entered with (`QueueEntry::project`, kept for the
//! queue's order): a thread by its own wall, a job by its thread's. Its
//! `project` is empty for every job and for a thread outside projects, so
//! placing by it read a sealed project's job, a sealed helper outside
//! projects, a straddler's job and the owner's assistant as open work, and
//! their `queue.*` events set off routines outside the compartment.
//!
//! Run with `cargo test -p pill-record --test sealed_commands sealed_queue_reach::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

/// Seals `project` in a sealed compartment of its own, named `name`.
fn seal(w: &mut World, project: &ProjectId, name: &str) -> CompartmentId {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault.clone()) }));
    vault
}

struct Walls {
    /// Sealed.
    client_a: ProjectId,
    /// Sealed, in another compartment.
    client_b: ProjectId,
    /// Open.
    launch: ProjectId,
    /// An open thread outside projects that holds every resource first, so
    /// whoever takes one after it waits in the queue.
    holder: ThreadId,
}

fn world() -> (World, Walls) {
    world_in(World::new())
}

/// [`world`], in a given store.
fn world_in(mut w: World) -> (World, Walls) {
    let client_a = w.project("Client A");
    seal(&mut w, &client_a, "Vault A");
    let client_b = w.project("Client B");
    seal(&mut w, &client_b, "Vault B");
    let launch = w.project("Spring launch");
    // Each project's own Hive discussion first: a thread a routine's run
    // opens there later is never the one people work from.
    for project in [&client_a, &client_b, &launch] {
        w.hive(project);
    }
    let holder = w.thread(None, "Holds the printers");
    (w, Walls { client_a, client_b, launch, holder })
}

/// A helper of `root`, in `project` or outside projects.
fn helper_of(w: &mut World, root: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// A job of `thread`, started by the member.
fn job_of(w: &mut World, thread: &ThreadId) -> Runner {
    let started = w.ok(w.member(), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false }));
    let job: JobId = made(&started);
    assert!(w.store.find::<Job>(job.as_str()).unwrap().is_some_and(|row| &row.thread == thread), "the job is {thread}'s");
    Runner::Job { job }
}

fn thread_runner(thread: &ThreadId) -> Runner {
    Runner::Thread { thread: thread.clone() }
}

/// `who` waits in the queue for a resource the holder took first: the seq
/// of its `queue.entered`.
fn enters(w: &mut World, walls: &Walls, who: &Runner) -> u64 {
    enters_for(w, walls, who).0
}

/// [`enters`], and the resource it waits for.
fn enters_for(w: &mut World, walls: &Walls, who: &Runner) -> (u64, ResourceId) {
    let n = w.store.all::<Resource>().unwrap().len();
    // A resource reaches who takes it (`#7648` P2-3): this one reaches
    // every wall, so any runner here may wait for it, a straddler too.
    let printer = w.resource_for_every_wall(&format!("Printer {n}"), 1);
    let take = |by: Runner| Command::ResourceTake(ResourceTake { resource: printer.clone(), by: Some(by), lease: None, amount: None });
    assert_eq!(w.ok(w.member(), take(thread_runner(&walls.holder))).output, Output::Started);
    let queued = w.ok(w.member(), take(who.clone()));
    assert!(matches!(queued.output, Output::Queued { .. }), "{who:?} waits: {:?}", queued.output);
    let entered = events_of(&queued.events, EventKind::QueueEntered);
    assert_eq!(entered.len(), 1, "one queue.entered: {:?}", queued.events);
    assert_eq!(entered[0].row, RowRef::new(RowKind::QueueEntry, who.key()), "about its queue entry");
    (entered[0].seq, printer)
}

fn on_event(w: &mut World, scope: Scope, event: &str) -> RoutineId {
    let n = w.store.all::<Routine>().unwrap().len();
    let when = RoutineWhen::On { event: event.into(), filter: None, debounce_ms: Some(1_000), coalesce: true };
    let create = RoutineCreate { id: None, scope, name: format!("Watch {event} {n}"), note: String::new(), reads: None, when, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

/// Whether event `seq` sets off a new routine of `scope`: it runs, or it is
/// refused as out of the routine's reach (`event_in_reach`), never
/// anything else.
fn sets_off(w: &mut World, scope: Scope, event: &str, seq: u64) -> bool {
    let routine = on_event(w, scope, event);
    let result = w.hub(Command::HubRoutineTriggerEvent(RoutineTriggerEvent {
        routine,
        event: event.into(),
        payload: None,
        cause: Some(seq),
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    }));
    let unseen = format!("no event {seq} is in the record");
    match result {
        Ok(ran) => {
            assert!(matches!(ran.output, Output::Created { .. }), "{event} {seq}: {:?}", ran.output);
            true
        }
        Err(Rejected::Invalid { reason }) if reason == unseen => false,
        Err(other) => panic!("{event} {seq}: refused as {other:?}, not as out of reach"),
    }
}

/// Which routines event `seq` sets off: the workspace's, the open
/// project's, sealed Client A's, sealed Client B's.
fn reach(w: &mut World, walls: &Walls, event: &str, seq: u64) -> [bool; 4] {
    let (launch, client_a, client_b) = (walls.launch.clone(), walls.client_a.clone(), walls.client_b.clone());
    [
        sets_off(w, Scope::Workspace, event, seq),
        sets_off(w, Scope::Project { project: launch }, event, seq),
        sets_off(w, Scope::Project { project: client_a }, event, seq),
        sets_off(w, Scope::Project { project: client_b }, event, seq),
    ]
}

/// Only Client A's own routine.
const SEALED_A: [bool; 4] = [false, false, true, false];
/// No routine at all.
const KEPT: [bool; 4] = [false, false, false, false];
/// The workspace's and the open project's, never a sealed one's.
const OPEN_PROJECT: [bool; 4] = [true, true, false, false];
/// Outside every project and compartment: open work, the open routines
/// alone, never a sealed one's (`itm_01M9ZYHZ8NNRKSF1R73Y8ETNDE`, `#20129`).
const OUTSIDE: [bool; 4] = [true, true, false, false];

fn entered_reach(w: &mut World, walls: &Walls, who: &Runner) -> [bool; 4] {
    let seq = enters(w, walls, who);
    reach(w, walls, "queue.entered", seq)
}

// ------------------------------------------------------- sealed work

#[test]
fn a_sealed_projects_job_waiting_sets_off_only_its_projects_routine() {
    let (mut w, walls) = world();
    let counsel = w.thread(Some(&walls.client_a), "Clause 9");
    let job = job_of(&mut w, &counsel);
    assert_eq!(entered_reach(&mut w, &walls, &job), SEALED_A, "a sealed project's job");
    // Its thread waiting, as before.
    assert_eq!(entered_reach(&mut w, &walls, &thread_runner(&counsel)), SEALED_A, "a sealed project's thread");
}

#[test]
fn a_sealed_helper_outside_projects_waiting_is_its_compartments_alone() {
    let (mut w, walls) = world();
    let root = w.thread(Some(&walls.client_a), "Clause review");
    let helper = helper_of(&mut w, &root, None, "A sealed helper");
    assert_eq!(w.store.find::<Thread>(helper.as_str()).unwrap().unwrap().project, None, "the helper is in no project");

    // The helper itself waiting: its entry names no project.
    let seq = enters(&mut w, &walls, &thread_runner(&helper));
    let entry = w.store.find::<QueueEntry>(&thread_runner(&helper).key()).unwrap().expect("its entry");
    assert_eq!(entry.project, None, "the queue's order keeps no project for it");
    assert_eq!(reach(&mut w, &walls, "queue.entered", seq), SEALED_A, "a sealed helper's thread");

    // A job of the helper.
    let job = job_of(&mut w, &helper);
    assert_eq!(entered_reach(&mut w, &walls, &job), SEALED_A, "a sealed helper's job");
}

#[test]
fn a_job_that_is_gone_waiting_sets_off_no_routine() {
    // Kept in a file, so its job can be taken out behind the record's back
    // once it waits, as an older record may have lost one.
    let dir = std::env::temp_dir().join(format!("pill-queue-gone-job-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let (mut w, walls) = world_in(World::with(pill_record::SqliteStore::open(&path).unwrap()));
    // An open project's job: its entry would set off the open routines.
    let writer = w.thread(Some(&walls.launch), "The announcement");
    let job = job_of(&mut w, &writer);
    let seq = enters(&mut w, &walls, &job);
    let Runner::Job { job: id } = &job else { unreachable!("a job") };
    let raw = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(raw.execute("DELETE FROM r_job WHERE id = ?1", [id.as_str()]).unwrap(), 1, "the job is there to take out");
    drop(raw);
    assert!(w.store.find::<Job>(id.as_str()).unwrap().is_none(), "the job is gone");
    assert_eq!(reach(&mut w, &walls, "queue.entered", seq), KEPT, "a job that is gone fails closed");
}

#[test]
fn a_straddler_waiting_sets_off_no_routine_on_either_side() {
    let (mut w, walls) = world();
    let sealed_root = w.thread(Some(&walls.client_a), "Clause review");
    let open_root = w.thread(Some(&walls.launch), "Print run");
    let launch = walls.launch.clone();
    let client_a = walls.client_a.clone();
    let open_under_sealed = helper_of(&mut w, &sealed_root, Some(&launch), "Spring launch, from Client A");
    let sealed_under_open = helper_of(&mut w, &open_root, Some(&client_a), "Client A, from the print run");
    // Outside projects, under an open project's thread whose root is
    // sealed: its nearest project is open and its root sealed.
    let projectless = helper_of(&mut w, &open_under_sealed, None, "Notes, from the straddler");
    assert_eq!(w.store.find::<Thread>(projectless.as_str()).unwrap().unwrap().project, None, "the straddler is in no project");
    let straddlers = [
        ("an open project's thread under a sealed root", open_under_sealed),
        ("a sealed project's thread under an open root", sealed_under_open),
        ("a thread outside projects across a wall", projectless),
    ];
    for (what, straddler) in straddlers {
        assert_eq!(entered_reach(&mut w, &walls, &thread_runner(&straddler)), KEPT, "{what}: its thread");
        let job = job_of(&mut w, &straddler);
        assert_eq!(entered_reach(&mut w, &walls, &job), KEPT, "{what}: its job");
    }
}

// ------------------------------------------- the owner's assistant

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

fn imessage(w: &mut World) {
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
}

/// The member's own assistant, opened by his first message on his line.
fn owners_assistant(w: &mut World) -> ThreadId {
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

#[test]
fn the_owners_assistant_waiting_sets_off_no_routine() {
    let (mut w, walls) = world();
    imessage(&mut w);
    let assistant = owners_assistant(&mut w);
    assert_eq!(entered_reach(&mut w, &walls, &thread_runner(&assistant)), KEPT, "his assistant's thread");
    let job = job_of(&mut w, &assistant);
    assert_eq!(entered_reach(&mut w, &walls, &job), KEPT, "his assistant's job");
}

fn dana(w: &mut World) -> ContactId {
    made(&w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: "Dana".into(),
            addresses: vec![Address { channel: "iMessage".into(), address: "+1 555 0123".into(), kind: Some("phone".into()) }],
            place: None,
            projects: Vec::new(),
        }),
    ))
}

/// A contact's own conversation, opened by her first message.
fn contacts_conversation(w: &mut World) -> ThreadId {
    dana(w);
    let applied = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", "+1 555 0123"), "Hi, it's Dana", 1))).unwrap();
    let theirs: ThreadId = events_of(&applied.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(w.store.find::<Thread>(theirs.as_str()).unwrap().unwrap().contact_conversation(), "her own conversation");
    theirs
}

#[test]
fn a_contacts_conversation_waiting_sets_off_no_routine() {
    let (mut w, walls) = world();
    imessage(&mut w);
    let theirs = contacts_conversation(&mut w);
    assert_eq!(entered_reach(&mut w, &walls, &thread_runner(&theirs)), KEPT, "a contact's conversation");
    let job = job_of(&mut w, &theirs);
    assert_eq!(entered_reach(&mut w, &walls, &job), KEPT, "a job of a contact's conversation");
}

// ------------------------------------------------------- open work

#[test]
fn open_work_waiting_still_sets_off_the_routines_that_see_it() {
    let (mut w, walls) = world();
    let errands = w.thread(None, "Errands");
    assert_eq!(entered_reach(&mut w, &walls, &thread_runner(&errands)), OUTSIDE, "a thread outside projects");
    let job = job_of(&mut w, &errands);
    assert_eq!(entered_reach(&mut w, &walls, &job), OUTSIDE, "a job outside projects");

    let writer = w.thread(Some(&walls.launch), "The announcement");
    assert_eq!(entered_reach(&mut w, &walls, &thread_runner(&writer)), OPEN_PROJECT, "an open project's thread");
    let job = job_of(&mut w, &writer);
    assert_eq!(entered_reach(&mut w, &walls, &job), OPEN_PROJECT, "an open project's job");
}

// ------------------------------------ queue.run_next and queue.moved

#[test]
fn running_next_or_moving_sealed_work_stays_in_its_compartment() {
    let (mut w, walls) = world();
    let counsel = w.thread(Some(&walls.client_a), "Clause 9");
    let root = w.thread(Some(&walls.client_a), "Clause review");
    let helper = helper_of(&mut w, &root, None, "A sealed helper");
    // Held too, so what moves onto it keeps waiting rather than taking it.
    // One every wall may wait for: a queue entry moves only onto a
    // resource that reaches who waits (`#7648` P2-3).
    let elsewhere = w.resource_for_every_wall("The scanner", 1);
    let hold = Command::ResourceTake(ResourceTake { resource: elsewhere.clone(), by: Some(thread_runner(&walls.holder)), lease: None, amount: None });
    assert_eq!(w.ok(w.member(), hold).output, Output::Started);
    let jobs = [("a sealed project's job", job_of(&mut w, &counsel)), ("a sealed helper's job", job_of(&mut w, &helper)), ("a sealed helper's thread", thread_runner(&helper))];
    for (what, who) in jobs {
        enters(&mut w, &walls, &who);

        let next = w.ok(w.member(), Command::QueueRunNext(OnQueued { who: who.clone() }));
        let ran_next = events_of(&next.events, EventKind::QueueRunNext);
        assert_eq!(ran_next.len(), 1, "{what}: one queue.run_next");
        assert_eq!(ran_next[0].row, RowRef::new(RowKind::QueueEntry, who.key()), "{what}: queue.run_next is about its entry");
        let seq = ran_next[0].seq;
        assert_eq!(reach(&mut w, &walls, "queue.run_next", seq), SEALED_A, "{what}: queue.run_next");

        let moved = w.ok(w.member(), Command::QueueMove(QueueMove { who: who.clone(), to: Capacity::Resource { resource: elsewhere.clone() } }));
        let was_moved = events_of(&moved.events, EventKind::QueueMoved);
        assert_eq!(was_moved.len(), 1, "{what}: one queue.moved");
        assert_eq!(was_moved[0].row, RowRef::new(RowKind::QueueEntry, who.key()), "{what}: queue.moved is about its entry");
        let seq = was_moved[0].seq;
        assert!(w.store.find::<QueueEntry>(&who.key()).unwrap().is_some(), "{what}: it still waits");
        assert_eq!(reach(&mut w, &walls, "queue.moved", seq), SEALED_A, "{what}: queue.moved");
    }
}

// ------------------------------- queue.admitted and queue.cancelled

/// The one event of `kind` a command made, about `who`'s queue entry.
fn one_about(applied: &Applied, kind: EventKind, who: &Runner, what: &str) -> u64 {
    let found = events_of(&applied.events, kind);
    assert_eq!(found.len(), 1, "{what}: one {kind:?}: {:?}", applied.events);
    assert_eq!(found[0].row, RowRef::new(RowKind::QueueEntry, who.key()), "{what}: about its entry");
    found[0].seq
}

/// An entry is gone once it is admitted or cancelled: what that tells is
/// placed by nothing, so it fails closed and sets off no routine, open or
/// sealed.
#[test]
fn an_admitted_or_cancelled_entry_sets_off_no_routine() {
    let (mut w, walls) = world();
    let errands = w.thread(None, "Errands");
    let writer = w.thread(Some(&walls.launch), "The announcement");
    let counsel = w.thread(Some(&walls.client_a), "Clause 9");
    let open_job = job_of(&mut w, &writer);
    let sealed_job = job_of(&mut w, &counsel);
    let holder = thread_runner(&walls.holder);

    // Admitted: the holder gives the resource back and the entry takes it.
    for (what, who) in [("an open thread", thread_runner(&errands)), ("an open project's job", open_job), ("a sealed project's job", sealed_job)] {
        let (_, printer) = enters_for(&mut w, &walls, &who);
        let given = w.ok(w.member(), Command::ResourceGiveBack(ResourceGiveBack { resource: printer, by: Some(holder.clone()) }));
        let seq = one_about(&given, EventKind::QueueAdmitted, &who, what);
        assert!(w.store.find::<QueueEntry>(&who.key()).unwrap().is_none(), "{what}: admitted, it waits no more");
        assert_eq!(reach(&mut w, &walls, "queue.admitted", seq), KEPT, "{what}: queue.admitted");
    }

    // Cancelled: taken out of the queue.
    let writer_again = w.thread(Some(&walls.launch), "The follow-up");
    let counsel_again = w.thread(Some(&walls.client_a), "Clause 10");
    let open_job = job_of(&mut w, &writer_again);
    let sealed_job = job_of(&mut w, &counsel_again);
    for (what, who) in [("an open project's thread", thread_runner(&writer_again)), ("an open project's job", open_job), ("a sealed project's thread", thread_runner(&counsel_again)), ("a sealed project's job", sealed_job)] {
        enters(&mut w, &walls, &who);
        let cancelled = w.ok(w.member(), Command::QueueCancel(OnQueued { who: who.clone() }));
        let seq = one_about(&cancelled, EventKind::QueueCancelled, &who, what);
        assert!(w.store.find::<QueueEntry>(&who.key()).unwrap().is_none(), "{what}: cancelled, it waits no more");
        assert_eq!(reach(&mut w, &walls, "queue.cancelled", seq), KEPT, "{what}: queue.cancelled");
    }
}

// ------------------------------- another project in the same vault

/// A project sealed in the same compartment is still another project: a
/// sealed project's waiting work sets off its own project's routine, never
/// its neighbour's in the vault.
#[test]
fn a_neighbour_in_the_same_vault_never_sees_a_projects_queue() {
    let (mut w, walls) = world();
    let vault = w.store.find::<Project>(walls.client_a.as_str()).unwrap().unwrap().compartment.expect("Client A is sealed");
    let client_a2 = w.project("Client A, second matter");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client_a2.clone(), compartment: Some(vault.clone()) }));
    assert_eq!(w.store.find::<Project>(client_a2.as_str()).unwrap().unwrap().compartment, Some(vault), "the same vault");

    let counsel = w.thread(Some(&walls.client_a), "Clause 9");
    let root = w.thread(Some(&walls.client_a), "Clause review");
    let helper = helper_of(&mut w, &root, None, "A sealed helper");
    let jobs = [("Client A's job", job_of(&mut w, &counsel)), ("Client A's sealed helper's job", job_of(&mut w, &helper)), ("Client A's sealed helper's thread", thread_runner(&helper))];
    for (what, who) in jobs {
        let seq = enters(&mut w, &walls, &who);
        let own = sets_off(&mut w, Scope::Project { project: walls.client_a.clone() }, "queue.entered", seq);
        let neighbour = sets_off(&mut w, Scope::Project { project: client_a2.clone() }, "queue.entered", seq);
        assert_eq!((own, neighbour), (true, false), "{what}: its own project's routine, never its neighbour's");
    }
}
