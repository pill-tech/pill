//! The record's invariants, checked after every step of long random
//! histories.
//!
//! Each history starts from the same small workspace: two projects with
//! their outcomes, six threads in three roles, two places, two models, two
//! resources, three things and two standing approvals. Then up to a hundred and fifty
//! commands are drawn at random: items are filed, claimed, parked, closed
//! and reopened; things report new versions, events and checks; asks are
//! raised, answered and acted on; projects are paused, stopped and resumed;
//! threads ask for turns and resources, are steered, stopped and removed;
//! routines run, act and are turned on, off and into test;
//! Hive proposes outcomes and pauses its project; the account is switched
//! off and on and threads are put on it; models go down and come back; time
//! passes and the hub ticks. Many
//! of the commands are refused, which is part of the test.
//!
//! After every step the whole record is read back and each invariant in
//! `docs/record.md` is checked against it, by code that does not share the
//! store's own reasoning:
//!
//! 1. one holder: [`one_holder`]
//! 2. closed items have proofs, done outcomes have nothing owed:
//!    [`proofs_and_done_outcomes`]
//! 3. one claim, and no lapsed lease honoured: [`leases`]
//! 4. a command applied twice changes the record once: [`twice_is_once`]
//! 5. dense revisions, and a client fed only by the change feed has exactly
//!    the hub's rows: [`revisions`], [`Client`], [`history_is_dense`]
//! 6. no place, role or resource above its limit: [`limits`]
//! 7. the queue's order is a function of the rows: [`queue_order`] here,
//!    and its own property test below
//! 8. a paused or stopped project starts nothing that is not kept:
//!    [`held_projects_start_nothing`]
//! 10. drafts and spends are used as answered, and once: [`answers`]
//! 11. a proof for one version never closes an item at another, and a new
//!     version of one thing leaves alone an item proved on another:
//!     [`versions`], [`a_report_reopens_only_what_was_proved_on_its_thing`]
//! 12. standing approvals keep their gap and their log:
//!     [`standing_approvals`]
//!
//! Four more follow what this part added: nothing names a removed thread
//! ([`nothing_names_a_removed_thread`]), a project's Hive is its own
//! discussion in its Hive role ([`each_hive_is_its_projects`]), a steer or
//! a stop reaches only a turn that runs and changes no row (a member's
//! steer marks only that a person wrote in the thread)
//! ([`steers_and_interrupts`]), and a thread is put only on an account the
//! record has ([`bound_accounts_exist`]).
//!
//! One more check is not among the twelve but is what the record says of
//! asks and models: a thread takes no turn while an ask of its own blocks
//! it, or while neither its model nor a fallback of its role is up
//! ([`turns_start_only_when_they_may`]).
//!
//! 9. a routine's run files items, posts in threads and sets wakes and
//!    nothing else, inside its project; one run at a time, starts at least
//!    a minute apart, never set off by what a run did, nothing after ten
//!    minutes, and a test run changes nothing: [`invariant_nine`]. Three
//!    routines run in every history: one the member made, one Hive proposed
//!    and the member accepted, and one in test.

use crate::common;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{order_queue, RecordStore, SqliteStore};
use proptest::prelude::*;

const TITLES: [&str; 3] = ["Review the terms", "Send the reply", "Publish the notes"];
const KEYS: [&str; 3] = ["supplier agreement", "press release", "release 4.2"];
const VERSIONS: [&str; 3] = ["v1", "v2", "v3"];
const CHECK: &str = "reviewed";
const EVENT: &str = "signed";
const PART: &str = "p";

fn version(n: u8) -> String {
    VERSIONS[n as usize % VERSIONS.len()].to_owned()
}

/// Where in `list` something is that `good` says a step can act on. One
/// time in five it says nothing, so that steps also miss.
fn index_where<K: Ord, V>(
    list: &[K],
    rows: &BTreeMap<K, V>,
    n: u8,
    good: impl Fn(&V) -> bool,
) -> Option<u8> {
    if n % 5 == 4 {
        return None;
    }
    let fits: Vec<usize> = list
        .iter()
        .enumerate()
        .filter(|(_, id)| rows.get(*id).is_some_and(&good))
        .map(|(at, _)| at)
        .collect();
    (!fits.is_empty()).then(|| fits[n as usize % fits.len()] as u8)
}

fn pick<T: Clone>(list: &[T], n: u8) -> Option<T> {
    if list.is_empty() {
        None
    } else {
        Some(list[n as usize % list.len()].clone())
    }
}

// ------------------------------------------------------------------- steps

/// One step of a history. The numbers choose among what exists when the
/// step is taken.
#[derive(Clone, Copy, Debug)]
enum Op {
    /// Minutes pass.
    Pass(u16),
    /// The hub does what the passing of time calls for.
    Tick,
    File {
        by: u8,
        outcome: u8,
        thing: Option<u8>,
        title: u8,
        closes: u8,
        claim: bool,
        behind: Option<u8>,
    },
    Claim {
        thread: u8,
        item: u8,
        minutes: u8,
    },
    Renew {
        thread: u8,
        item: u8,
    },
    Release {
        item: u8,
        member: bool,
    },
    Hold {
        item: u8,
        to: u8,
    },
    Wait {
        item: u8,
        on: u8,
        replace: bool,
    },
    Park {
        item: u8,
        minutes: u8,
    },
    Close {
        item: u8,
        by: u8,
        version: u8,
    },
    Reopen {
        item: u8,
    },
    Drop {
        item: u8,
    },
    Move {
        item: u8,
        outcome: u8,
    },
    /// Ranks an item, saying which revision of it the caller saw.
    Rank {
        item: u8,
        stale: bool,
    },
    Report {
        thing: u8,
        version: Option<u8>,
        event: bool,
        check: Option<(bool, Option<u8>)>,
        /// Who reports: the member, or a thread. Apart from `thing`, so
        /// a report keeps its reporter when its thing is chosen again.
        by: u8,
    },
    Link {
        item: u8,
        thing: u8,
        on: bool,
    },
    Raise {
        thread: u8,
        item: Option<u8>,
        kind: u8,
        thing: Option<u8>,
    },
    Answer {
        ask: u8,
        yes: bool,
    },
    TakeBack {
        ask: u8,
    },
    Withdraw {
        ask: u8,
    },
    /// The hub goes to act on an answer; `altered` changes what it is
    /// about to send or pay.
    UseAnswer {
        ask: u8,
        altered: bool,
    },
    UseRule {
        rule: u8,
        thing: Option<u8>,
        reason: bool,
    },
    Pause {
        project: u8,
        stop: bool,
        outcome: Option<u8>,
        item: Option<u8>,
    },
    Resume {
        project: u8,
    },
    CloseOutcome {
        outcome: u8,
    },
    MoveOutcome {
        outcome: u8,
        under: Option<u8>,
    },
    WantTurn {
        thread: u8,
        person: bool,
    },
    /// The thread's node began a turn by itself (`hub.turn_begun`): on a
    /// paired node the hub names (`node`), or one it does not.
    BeginTurn {
        thread: u8,
        person: bool,
        node: Option<u8>,
    },
    EndTurn {
        thread: u8,
    },
    Take {
        thread: u8,
        resource: u8,
        minutes: Option<u8>,
    },
    GiveBack {
        thread: u8,
        resource: u8,
    },
    RunNext {
        thread: u8,
    },
    LeaveQueue {
        thread: u8,
    },
    /// Changes how many a place, a role or a resource takes at once.
    Limit {
        of: u8,
        to: u8,
    },
    /// The hub finds a model up, down, limited, signed out or off.
    ModelState {
        model: u8,
        state: u8,
    },
    Wake {
        item: u8,
        minutes: u8,
    },
    HoldBack {
        item: u8,
        until: u8,
    },
    LetGo {
        hold: u8,
    },
    /// A member starts a thread, or a thread starts one.
    NewThread {
        project: u8,
        role: u8,
        by: u8,
    },
    /// A harness wants to start a helper from a thread.
    Helper {
        parent: u8,
        role: Option<u8>,
    },
    /// A member pins a thread to a place, or takes the pin away.
    PinPlace {
        thread: u8,
        place: Option<u8>,
    },
    /// A member says who decides one of a project's gates.
    Gates {
        project: u8,
        to: u8,
    },
    /// A member changes what a role may do: where it may run, or which
    /// gates it may decide.
    Rights {
        role: u8,
        what: u8,
    },
    /// A member changes which items a role picks up.
    Picks {
        role: u8,
        what: u8,
    },
    Archive {
        thread: u8,
    },
    /// A member steers a thread's turn.
    Steer {
        thread: u8,
    },
    /// A member stops a thread's turn, running or waiting.
    Interrupt {
        thread: u8,
    },
    /// A member removes a thread, with what it holds.
    Remove {
        thread: u8,
    },
    /// A member answers, in its thread, what a thread asked.
    Respond {
        ask: u8,
        yes: bool,
    },
    /// A project's Hive proposes an outcome from its discussion.
    Propose {
        project: u8,
        title: u8,
    },
    /// A project's Hive pauses its own project.
    HivePause {
        project: u8,
    },
    /// An outcome handed to a Hive thread, by a Hive thread or the member.
    HandOver {
        outcome: u8,
        to: u8,
        by: u8,
    },
    /// The account is switched off or on, or a thread is put on it.
    Account {
        what: u8,
        thread: u8,
    },
    /// The hub starts a routine's run, perhaps set off by an earlier event,
    /// perhaps asked for.
    RunStart {
        routine: u8,
        cause: u8,
    },
    /// The hub ends a routine's latest run.
    RunEnd {
        routine: u8,
        ok: bool,
    },
    /// A routine sends a command: one a run may send, or one it may not.
    RoutineAct {
        routine: u8,
        what: u8,
        target: u8,
    },
    /// The member turns a routine on, off, or into test.
    RoutineSet {
        routine: u8,
        what: u8,
    },
    /// Sends an earlier command again: as it was, or the same id with
    /// another command.
    Again {
        which: u16,
        altered: bool,
    },
    /// The client that reads rarely catches up.
    Sync,
}

fn op() -> impl Strategy<Value = Op> {
    let some = |weight: f64| proptest::option::weighted(weight, any::<u8>());
    prop_oneof![
        8 => (1u16..90).prop_map(Op::Pass),
        6 => Just(Op::Tick),
        10 => (any::<u8>(), any::<u8>(), some(0.7), any::<u8>(), any::<u8>(), any::<bool>(), some(0.2))
            .prop_map(|(by, outcome, thing, title, closes, claim, behind)| Op::File {
                by, outcome, thing, title, closes, claim, behind,
            }),
        10 => (any::<u8>(), any::<u8>(), any::<u8>())
            .prop_map(|(thread, item, minutes)| Op::Claim { thread, item, minutes }),
        4 => (any::<u8>(), any::<u8>()).prop_map(|(thread, item)| Op::Renew { thread, item }),
        3 => (any::<u8>(), any::<bool>()).prop_map(|(item, member)| Op::Release { item, member }),
        4 => (any::<u8>(), any::<u8>()).prop_map(|(item, to)| Op::Hold { item, to }),
        4 => (any::<u8>(), any::<u8>(), any::<bool>())
            .prop_map(|(item, on, replace)| Op::Wait { item, on, replace }),
        3 => (any::<u8>(), any::<u8>()).prop_map(|(item, minutes)| Op::Park { item, minutes }),
        10 => (any::<u8>(), any::<u8>(), any::<u8>())
            .prop_map(|(item, by, version)| Op::Close { item, by, version }),
        4 => any::<u8>().prop_map(|item| Op::Reopen { item }),
        2 => any::<u8>().prop_map(|item| Op::Drop { item }),
        3 => (any::<u8>(), any::<u8>()).prop_map(|(item, outcome)| Op::Move { item, outcome }),
        2 => (any::<u8>(), any::<bool>()).prop_map(|(item, stale)| Op::Rank { item, stale }),
        // One draw: its low byte picks the thing, as it always has, and its
        // high byte who reports, so the fixed histories take the same steps.
        12 => (
            any::<u16>(),
            some(0.55),
            any::<bool>(),
            proptest::option::weighted(0.6, (any::<bool>(), some(0.5))),
        )
            .prop_map(|(drawn, version, event, check)| Op::Report {
                thing: drawn as u8,
                version,
                event,
                check,
                by: (drawn >> 8) as u8,
            }),
        4 => (any::<u8>(), any::<u8>(), any::<bool>())
            .prop_map(|(item, thing, on)| Op::Link { item, thing, on }),
        6 => (any::<u8>(), some(0.7), any::<u8>(), some(0.6))
            .prop_map(|(thread, item, kind, thing)| Op::Raise { thread, item, kind, thing }),
        8 => (any::<u8>(), proptest::bool::weighted(0.8)).prop_map(|(ask, yes)| Op::Answer { ask, yes }),
        2 => any::<u8>().prop_map(|ask| Op::TakeBack { ask }),
        1 => any::<u8>().prop_map(|ask| Op::Withdraw { ask }),
        5 => (any::<u8>(), proptest::bool::weighted(0.25))
            .prop_map(|(ask, altered)| Op::UseAnswer { ask, altered }),
        8 => (any::<u8>(), some(0.6), any::<bool>())
            .prop_map(|(rule, thing, reason)| Op::UseRule { rule, thing, reason }),
        4 => (any::<u8>(), any::<bool>(), some(0.5), some(0.5))
            .prop_map(|(project, stop, outcome, item)| Op::Pause { project, stop, outcome, item }),
        3 => any::<u8>().prop_map(|project| Op::Resume { project }),
        4 => any::<u8>().prop_map(|outcome| Op::CloseOutcome { outcome }),
        2 => (any::<u8>(), some(0.6)).prop_map(|(outcome, under)| Op::MoveOutcome { outcome, under }),
        10 => (any::<u8>(), any::<bool>()).prop_map(|(thread, person)| Op::WantTurn { thread, person }),
        // Named on a paired node about half the time, from the draw that
        // picks the thread: no draw is added, so the fixed histories take
        // the same steps as before nodes were named.
        4 => (any::<u8>(), any::<bool>()).prop_map(|(thread, person)| Op::BeginTurn { thread, person, node: (thread >= 128).then_some(thread) }),
        6 => any::<u8>().prop_map(|thread| Op::EndTurn { thread }),
        6 => (any::<u8>(), any::<u8>(), some(0.5))
            .prop_map(|(thread, resource, minutes)| Op::Take { thread, resource, minutes }),
        3 => (any::<u8>(), any::<u8>()).prop_map(|(thread, resource)| Op::GiveBack { thread, resource }),
        2 => any::<u8>().prop_map(|thread| Op::RunNext { thread }),
        1 => any::<u8>().prop_map(|thread| Op::LeaveQueue { thread }),
        4 => (any::<u8>(), any::<u8>()).prop_map(|(of, to)| Op::Limit { of, to }),
        4 => (any::<u8>(), any::<u8>()).prop_map(|(model, state)| Op::ModelState { model, state }),
        3 => (any::<u8>(), any::<u8>()).prop_map(|(item, minutes)| Op::Wake { item, minutes }),
        2 => (any::<u8>(), any::<u8>()).prop_map(|(item, until)| Op::HoldBack { item, until }),
        2 => any::<u8>().prop_map(|hold| Op::LetGo { hold }),
        2 => (any::<u8>(), any::<u8>(), any::<u8>())
            .prop_map(|(project, role, by)| Op::NewThread { project, role, by }),
        3 => (any::<u8>(), some(0.5)).prop_map(|(parent, role)| Op::Helper { parent, role }),
        3 => (any::<u8>(), some(0.8)).prop_map(|(thread, place)| Op::PinPlace { thread, place }),
        3 => (any::<u8>(), any::<u8>()).prop_map(|(project, to)| Op::Gates { project, to }),
        4 => (any::<u8>(), any::<u8>()).prop_map(|(role, what)| Op::Rights { role, what }),
        3 => (any::<u8>(), any::<u8>()).prop_map(|(role, what)| Op::Picks { role, what }),
        1 => any::<u8>().prop_map(|thread| Op::Archive { thread }),
        3 => any::<u8>().prop_map(|thread| Op::Steer { thread }),
        3 => any::<u8>().prop_map(|thread| Op::Interrupt { thread }),
        1 => any::<u8>().prop_map(|thread| Op::Remove { thread }),
        4 => (any::<u8>(), proptest::bool::weighted(0.7)).prop_map(|(ask, yes)| Op::Respond { ask, yes }),
        2 => (any::<u8>(), any::<u8>()).prop_map(|(project, title)| Op::Propose { project, title }),
        1 => any::<u8>().prop_map(|project| Op::HivePause { project }),
        2 => (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(outcome, to, by)| Op::HandOver { outcome, to, by }),
        3 => (any::<u8>(), any::<u8>()).prop_map(|(what, thread)| Op::Account { what, thread }),
        3 => (any::<u8>(), any::<u8>()).prop_map(|(routine, cause)| Op::RunStart { routine, cause }),
        2 => (any::<u8>(), proptest::bool::weighted(0.8)).prop_map(|(routine, ok)| Op::RunEnd { routine, ok }),
        5 => (any::<u8>(), any::<u8>(), any::<u8>())
            .prop_map(|(routine, what, target)| Op::RoutineAct { routine, what, target }),
        1 => (any::<u8>(), any::<u8>()).prop_map(|(routine, what)| Op::RoutineSet { routine, what }),
        5 => (any::<u16>(), proptest::bool::weighted(0.2))
            .prop_map(|(which, altered)| Op::Again { which, altered }),
        2 => Just(Op::Sync),
    ]
}

/// What a step did.
#[allow(clippy::large_enum_variant)]
enum Did {
    /// Nothing was sent to the store.
    Waited,
    Ticked(Vec<Event>),
    Sent(Envelope, Result<Applied, Rejected>),
    /// An earlier command was sent again as it was. Its first result, and
    /// what came back this time.
    Again(Applied, Result<Applied, Rejected>),
    /// An earlier command's id was sent with another command.
    Reused(Result<Applied, Rejected>),
}

struct Plan {
    actor: Actor,
    command: Command,
    expect: Vec<Expect>,
}

// ------------------------------------------------------- the client's copy

const COLLECTIONS: [SyncCollection; 3] = [
    SyncCollection::Core,
    SyncCollection::Open,
    SyncCollection::Threads,
];

/// A client that knows the record only through the change feed.
struct Client {
    rev: Revision,
    rows: [HashMap<RowRef, AnyRow>; 3],
}

impl Client {
    fn new() -> Client {
        Client {
            rev: Revision::ZERO,
            rows: [HashMap::new(), HashMap::new(), HashMap::new()],
        }
    }

    /// Asks for what changed since the revision it has, and applies it.
    fn catch_up(&mut self, store: &SqliteStore) {
        for (n, collection) in COLLECTIONS.iter().enumerate() {
            let changes = store
                .changes_since(*collection, self.rev)
                .expect("the change feed reads");
            for change in changes {
                match change {
                    Change::Put { row } => {
                        self.rows[n].insert(row.row_ref(), row);
                    }
                    Change::Gone { row, .. } => {
                        self.rows[n].remove(&row);
                    }
                }
            }
        }
        self.rev = store.revision();
    }

    /// Invariant 5, second half: it has exactly the hub's rows.
    fn has_the_hubs_rows(&self, hub: &Snap, who: &str) {
        for (n, collection) in COLLECTIONS.iter().enumerate() {
            let expected = hub.collection(*collection);
            let mine = &self.rows[n];
            for (key, row) in &expected {
                match mine.get(key) {
                    None => panic!(
                        "{who} lacks {key:?} in {collection:?} at revision {}",
                        hub.rev
                    ),
                    Some(have) => assert_eq!(
                        have, row,
                        "{who} has an old {key:?} in {collection:?} at revision {}",
                        hub.rev
                    ),
                }
            }
            for key in mine.keys() {
                assert!(
                    expected.contains_key(key),
                    "{who} still has {key:?} in {collection:?} at revision {}; the hub does not",
                    hub.rev
                );
            }
        }
    }
}

// --------------------------------------------------------- the whole record

/// Every row of the record at one moment, read back from the store.
struct Snap {
    now: Millis,
    rev: Revision,
    all: HashMap<RowRef, AnyRow>,
    members: BTreeSet<MemberId>,
    projects: BTreeMap<ProjectId, Project>,
    outcomes: BTreeMap<OutcomeId, Outcome>,
    items: BTreeMap<ItemId, Item>,
    things: BTreeMap<ThingId, Thing>,
    links: Vec<ItemThing>,
    holds: BTreeMap<HoldId, Hold>,
    asks: BTreeMap<AskId, Ask>,
    rules: BTreeMap<RuleId, Rule>,
    uses: Vec<RuleUse>,
    threads: BTreeMap<ThreadId, Thread>,
    wakes: BTreeMap<WakeId, Wake>,
    places: BTreeMap<PlaceId, Place>,
    roles: BTreeMap<RoleId, Role>,
    models: BTreeMap<String, Model>,
    resources: BTreeMap<ResourceId, Resource>,
    queue: Vec<QueueEntry>,
    routines: BTreeMap<RoutineId, Routine>,
    runs: BTreeMap<RunId, Run>,
}

impl Snap {
    fn of(w: &World) -> Snap {
        let mut s = Snap {
            now: w.now,
            rev: w.store.revision(),
            all: HashMap::new(),
            members: BTreeSet::new(),
            projects: BTreeMap::new(),
            outcomes: BTreeMap::new(),
            items: BTreeMap::new(),
            things: BTreeMap::new(),
            links: Vec::new(),
            holds: BTreeMap::new(),
            asks: BTreeMap::new(),
            rules: BTreeMap::new(),
            uses: Vec::new(),
            threads: BTreeMap::new(),
            wakes: BTreeMap::new(),
            places: BTreeMap::new(),
            roles: BTreeMap::new(),
            models: BTreeMap::new(),
            resources: BTreeMap::new(),
            queue: Vec::new(),
            routines: BTreeMap::new(),
            runs: BTreeMap::new(),
        };
        for kind in RowKind::ALL {
            for row in w.store.rows(*kind).expect("the store reads") {
                match &row {
                    AnyRow::Member(r) => {
                        s.members.insert(r.id.clone());
                    }
                    AnyRow::Project(r) => {
                        s.projects.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::Outcome(r) => {
                        s.outcomes.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::Item(r) => {
                        s.items.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::Thing(r) => {
                        s.things.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::ItemThing(r) => s.links.push(r.clone()),
                    AnyRow::Hold(r) => {
                        s.holds.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::Ask(r) => {
                        s.asks.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::Rule(r) => {
                        s.rules.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::RuleUse(r) => s.uses.push(r.clone()),
                    AnyRow::Thread(r) => {
                        s.threads.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::Wake(r) => {
                        s.wakes.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::Place(r) => {
                        s.places.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::Role(r) => {
                        s.roles.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::Model(r) => {
                        s.models.insert(r.name.clone(), r.clone());
                    }
                    AnyRow::Resource(r) => {
                        s.resources.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::QueueEntry(r) => s.queue.push(r.clone()),
                    AnyRow::Routine(r) => {
                        s.routines.insert(r.id.clone(), r.clone());
                    }
                    AnyRow::Run(r) => {
                        s.runs.insert(r.id.clone(), r.clone());
                    }
                    _ => {}
                }
                s.all.insert(row.row_ref(), row);
            }
        }
        s
    }

    /// An outcome and everything above it.
    fn chain(&self, outcome: Option<&OutcomeId>) -> Vec<OutcomeId> {
        let mut chain = Vec::new();
        let mut next = outcome.cloned();
        while let Some(id) = next {
            if chain.contains(&id) {
                panic!("{id} is a part of itself");
            }
            next = self.outcomes.get(&id).and_then(|o| o.parent.clone());
            chain.push(id);
        }
        chain
    }

    /// The project, if it is paused or stopped.
    fn held(&self, project: Option<&ProjectId>) -> Option<&Project> {
        let project = self.projects.get(project?)?;
        matches!(project.state, ProjectState::Paused | ProjectState::Stopped).then_some(project)
    }

    fn item_kept(&self, project: &Project, item: &Item) -> bool {
        let Some(pause) = &project.pause else {
            return false;
        };
        pause.keep.items.contains(&item.id)
            || self
                .chain(item.outcome.as_ref())
                .iter()
                .any(|o| pause.keep.outcomes.contains(o))
    }

    /// A thread is kept by a kept outcome it is linked to, or by a kept
    /// item it has claimed.
    fn thread_kept(&self, project: &Project, thread: &Thread) -> bool {
        let Some(pause) = &project.pause else {
            return false;
        };
        let by_outcome = thread.outcomes.iter().any(|linked| {
            self.chain(Some(linked))
                .iter()
                .any(|o| pause.keep.outcomes.contains(o))
        });
        by_outcome
            || self.items.values().any(|item| {
                item.state == ItemState::Open
                    && item.claim.as_ref().is_some_and(|c| c.thread == thread.id)
                    && self.item_kept(project, item)
            })
    }

    /// The held project that keeps a thread's wakes back.
    fn holds_thread(&self, thread: &Thread) -> Option<&Project> {
        self.held(thread.project.as_ref()).filter(|project| !self.thread_kept(project, thread))
    }

    /// The held project that keeps an item's wakes back: its own, or that of
    /// the thread at work on it (its lease runs, and it is not archived).
    fn holds_item_wake(&self, item: &Item) -> Option<&Project> {
        let own = self.held(item.project.as_ref()).filter(|project| !self.item_kept(project, item));
        let claim = item.claim.as_ref().filter(|claim| claim.lease_until > self.now);
        let claimer = claim.and_then(|claim| self.threads.get(&claim.thread)).filter(|t| t.state != ThreadState::Archived);
        own.or_else(|| self.holds_thread(claimer?))
    }

    fn running_at(&self, place: &PlaceId) -> usize {
        self.threads
            .values()
            .filter(|t| t.state == ThreadState::Running && t.place.as_ref() == Some(place))
            .count()
    }

    fn running_in(&self, role: &RoleId) -> usize {
        self.threads
            .values()
            .filter(|t| t.state == ThreadState::Running && t.role.as_ref() == Some(role))
            .count()
    }

    /// A model the record does not know is taken to be up.
    fn up(&self, model: &str) -> bool {
        self.models
            .get(model)
            .is_none_or(|m| m.state == ModelState::Up)
    }

    /// The open ask of a thread's own that blocks it.
    fn blocks(&self, thread: &ThreadId) -> Option<&Ask> {
        self.asks.values().find(|ask| {
            ask.state == AskState::Open && ask.blocking && ask.thread.as_ref() == Some(thread)
        })
    }

    fn version_of(&self, thing: &ThingId) -> Option<String> {
        self.things.get(thing).and_then(|t| t.version.clone())
    }

    /// The items still owed that wait on this one: directly, behind a hold
    /// it releases, or through others that do.
    fn behind(&self, item: &ItemId) -> BTreeSet<ItemId> {
        let mut found = BTreeSet::new();
        let mut frontier = VecDeque::from([item.clone()]);
        while let Some(current) = frontier.pop_front() {
            let holds: Vec<&HoldId> = self
                .holds
                .values()
                .filter(|h| {
                    h.state == HoldState::Active
                        && matches!(&h.releases, Releases::Item { item } if *item == current)
                })
                .map(|h| &h.id)
                .collect();
            for (id, other) in &self.items {
                if !other.state.owed() || id == item || found.contains(id) {
                    continue;
                }
                let waits = other.open_waits().any(|wait| match &wait.on {
                    WaitOn::Item { item } => *item == current,
                    WaitOn::Hold { hold } => holds.contains(&hold),
                    _ => false,
                });
                if waits {
                    found.insert(id.clone());
                    frontier.push_back(id.clone());
                }
            }
        }
        found
    }

    /// What a client should hold of one collection: everything of its
    /// kinds, except that `open` holds only items still owed, the links and
    /// things of those items, open asks and pending wakes.
    fn collection(&self, collection: SyncCollection) -> HashMap<RowRef, AnyRow> {
        let owed = |item: &ItemId| self.items.get(item).is_some_and(|i| i.state.owed());
        self.all
            .iter()
            .filter(|(key, _)| collection.kinds().contains(&key.kind))
            .filter(|(_, row)| match row {
                AnyRow::Item(item) => item.state.owed(),
                AnyRow::Ask(ask) => ask.state == AskState::Open,
                AnyRow::Wake(wake) => wake.state == WakeState::Pending,
                AnyRow::Notice(notice) => !notice.past,
                AnyRow::ItemThing(link) => owed(&link.item),
                AnyRow::Thing(thing) => self
                    .links
                    .iter()
                    .any(|link| link.thing == thing.id && owed(&link.item)),
                _ => true,
            })
            .map(|(key, row)| (key.clone(), row.clone()))
            .collect()
    }
}

// -------------------------------------------------------------- the history

struct Lab {
    w: World,
    /// Each project's Hive, by the project's place in `projects`.
    hives: Vec<ThreadId>,
    /// A second discussion in each project: Hive too, keeping what is
    /// accepted or handed to it.
    others: Vec<ThreadId>,
    projects: Vec<ProjectId>,
    outcomes: Vec<OutcomeId>,
    threads: Vec<ThreadId>,
    places: Vec<PlaceId>,
    /// Paired machines a turn its node began may name (`hub.turn_begun`).
    nodes: Vec<NodeId>,
    roles: Vec<RoleId>,
    models: Vec<String>,
    resources: Vec<ResourceId>,
    things: Vec<ThingId>,
    rules: Vec<RuleId>,
    items: Vec<ItemId>,
    asks: Vec<AskId>,
    holds: Vec<HoldId>,
    /// The member's sweep (project 0), Hive's accepted proposal (project
    /// 1), and a check of the workspace's in test.
    routines: Vec<RoutineId>,
    /// What a run did while the workspace was set up: one item filed.
    by_runs: Vec<u64>,
    /// Every command that was accepted, with its first result.
    accepted: Vec<(Envelope, Applied)>,
    /// How often each rule's use was accepted.
    rule_uses: HashMap<RuleId, u32>,
    /// The uses, by rule and seq, that lifted an item's gate: judged as they
    /// were logged, by the item ([`Lab::learn_lifts`]).
    lifts: BTreeSet<(RuleId, u32)>,
    /// How often each answer that acts was acted on.
    acted: HashMap<(AskId, String), u32>,
    /// A client that reads the change feed after every step.
    eager: Client,
    /// A client that reads it now and then.
    idle: Client,
}

impl Lab {
    fn new() -> Lab {
        let mut w = World::new();
        let owner = w.member();

        let places = vec![w.place("The office machine", 2), w.place("A rented box", 1)];
        // When the first place is full, a thread goes to the next.
        w.ok(
            owner.clone(),
            Command::PlaceUpdate(PlaceUpdate { region: None, 
                kind: None,
                place: places[0].clone(),
                name: None,
                keeps_idle: None,
                updates: None,
                clear_keeps_idle: false,
                at_once: None,
                when_full: Some(WhenFull::Next),
                state: None,
            }),
        );
        let models = vec!["careful".to_owned(), "quick".to_owned()];
        w.account("the main account");
        w.runs_on("the main account");
        for name in &models {
            w.ok(
                owner.clone(),
                Command::ModelAdd(ModelAdd {
                    name: name.clone(),
                    names: ModelNames::default(),
                    efforts: Vec::new(),
                    accounts: vec!["the main account".into()],
                }),
            );
        }
        let resources = vec![
            w.resource("The staging site", 1),
            w.resource("Seats in the review tool", 2),
        ];

        let projects = vec![w.project("Spring launch"), w.project("Supplier agreement")];
        let mut outcomes = Vec::new();
        for project in &projects {
            let first = w.outcome(project, "The first outcome");
            let part = w.part(project, Some(&first), "A part of the first");
            let second = w.outcome(project, "The second outcome");
            outcomes.extend([first, part, second]);
            w.ok(
                owner.clone(),
                Command::ProjectSetPlaces(ProjectSetPlaces {
                    project: project.clone(),
                    threads: Some(
                        places
                            .iter()
                            .map(|place| PlaceSwitch {
                                place: place.clone(),
                                on: true,
                            })
                            .collect(),
                    ),
                    jobs: None,
                    job_box: None,
                }),
            );
        }
        // A paired machine, its place made with it, offered to no project
        // and running one at once: a turn it begins for a project's thread
        // is kept out (weighed again off the machine), and the one thread
        // outside any project is let in at its place, so node-bound
        // `hub.turn_begun` is fuzzed both ways while the room the
        // projects' threads wait for is as it was.
        let nodes: Vec<NodeId> = vec![made(&w.ok(
            owner.clone(),
            Command::NodePair(NodePair {
                id: None,
                name: "The studio server".into(),
                public_key: format!("sha256:{}", "5c".repeat(32)),
            }),
        ))];
        let studio = w
            .store
            .all::<Place>()
            .expect("the store reads")
            .into_iter()
            .find(|p| p.node.as_ref() == Some(&nodes[0]))
            .expect("a paired machine is a place")
            .id;
        w.ok(
            owner.clone(),
            Command::PlaceUpdate(PlaceUpdate {
                region: None,
                kind: None,
                place: studio,
                name: None,
                keeps_idle: None,
                updates: None,
                clear_keeps_idle: false,
                at_once: Some(1),
                when_full: None,
                state: None,
            }),
        );

        // Three roles. Writers are everywhere, two at once, on the careful
        // model with the quick one to fall back on. Checkers have no limit
        // and no fallback. Reviewers belong to the first project, one at
        // once.
        //
        // What each may do differs. Writers do not say what they pick up,
        // and draft outward; they decide no gate and run anywhere. Checkers
        // pick up what closes on a check or an event and do not draft; they
        // may decide what goes outside and run only on the rented box.
        // Reviewers work in the first outcome of their project, and do not
        // draft; they may decide two gates and run only on the office
        // machine.
        let mut roles = Vec::new();
        for (name, scope, model, fallbacks, at_once, picks_up, drafts_outward, may_decide, place) in [
            (
                "writer",
                Scope::Workspace,
                0,
                vec![models[1].clone()],
                Some(2),
                PicksUp::default(),
                true,
                Vec::new(),
                None,
            ),
            (
                "checker",
                Scope::Workspace,
                1,
                Vec::new(),
                None,
                PicksUp {
                    outcomes: Vec::new(),
                    closes_on: vec![ClosesOnKind::Check, ClosesOnKind::Event],
                },
                false,
                vec!["outside"],
                Some(1),
            ),
            (
                "reviewer",
                Scope::Project {
                    project: projects[0].clone(),
                },
                0,
                Vec::new(),
                Some(1),
                PicksUp {
                    outcomes: vec![outcomes[0].clone()],
                    closes_on: Vec::new(),
                },
                false,
                vec!["outside", "spends"],
                Some(0),
            ),
        ] {
            roles.push(made::<RoleId>(
                &w.ok(
                    // A workspace role is one an older record brought over.
                    if matches!(scope, Scope::Workspace) { Actor::Hub } else { owner.clone() },
                    Command::RoleCreate(RoleCreate {
                        stuck_if_silent: None,
                        id: None,
                        scope,
                        name: name.into(),
                        model: Some(models[model].clone()),
                        harness: None,
                        effort: None,
                        fallbacks: fallbacks.into_iter().map(Fallback::from).collect(),
                        picks_up,
                        may_decide: may_decide.into_iter().map(str::to_owned).collect(),
                        may_use: MayUse {
                            connections: Vec::new(),
                            places: place
                                .map(|n: usize| places[n].clone())
                                .into_iter()
                                .collect(),
                        },
                        drafts_outward,
                        asks_first: None,
                        at_once,
                        compact: Compact::default(),
                        text: String::new(),
                        auto_dispatch: None,
                        reads_only: false,
                        target: None,
                        context_window: None,
                        auto_compact_cold_over: None,
                        auto_rotate_over: None,
                        prompt_cache_ttl: None,
                        speed: None,
                        source: None,
                    }),
                ),
            ));
        }

        // The member starts a discussion in each project: its Hive. Hive
        // starts the project's other threads, each in a role. The member
        // starts one thread outside any project, which has no role.
        let hives: Vec<ThreadId> = projects
            .iter()
            .map(|project| w.discussion(project, "Hive"))
            .collect();
        let others: Vec<ThreadId> = projects
            .iter()
            .map(|project| w.discussion(project, "The budget"))
            .collect();
        // No outcome is given a keeper since HM-1; one recorded before (here
        // handed over by the member, as `outcome.hand_over` still does) is
        // metadata the histories still hand over, forget and work beside.
        for (outcome, hive) in [(&outcomes[0], &hives[0]), (&outcomes[3], &hives[1])] {
            w.ok(
                owner.clone(),
                Command::OutcomeHandOver(OutcomeHandOver {
                    outcome: outcome.clone(),
                    to: hive.clone(),
                    why: "Kept from before".into(),
                }),
            );
        }
        let mut threads = Vec::new();
        let plan: [(usize, usize, Option<usize>); 6] = [
            (0, 0, Some(0)),
            (0, 0, None),
            (0, 2, Some(1)),
            (1, 0, Some(3)),
            (1, 0, None),
            (1, 1, None),
        ];
        for (n, (project, role, outcome)) in plan.into_iter().enumerate() {
            let mut thread = new_thread(Some(&projects[project]), &format!("Thread {}", n + 1));
            thread.role = Some(roles[role].clone());
            thread.outcomes = outcome.map(|o| outcomes[o].clone()).into_iter().collect();
            threads.push(made::<ThreadId>(
                &w.ok(World::agent(&hives[project]), Command::ThreadCreate(thread)),
            ));
        }
        threads.push(w.thread(None, "Thread 7"));
        threads.extend(hives.iter().cloned());
        threads.extend(others.iter().cloned());

        let mut things = Vec::new();
        for key in KEYS {
            things.push(made::<ThingId>(&w.ok(
                owner.clone(),
                Command::ThingUpsert(ThingUpsert {
                    id: None,
                    key: key.into(),
                    kind: "document".into(),
                    source: String::new(),
                    title: None,
                    url: None,
                    state: None,
                    version: Some(version(0)),
                    project: None,
                }),
            )));
        }

        let approvals = [
            (
                Scope::Workspace,
                "You may send the weekly note without asking me.",
                Standing {
                    gate: "outside".into(),
                    limits: Limits {
                        min_gap: Some(HOUR),
                        at_most: Some(AtMost {
                            count: 3,
                            period: 6 * HOUR,
                        }),
                        days: Vec::new(),
                        ends_at: None,
                    },
                    per_thing: false,
                    never: Vec::new(),
                    notice_after_use: false,
                },
            ),
            (
                Scope::Project {
                    project: projects[0].clone(),
                },
                "You may publish a corrected copy without asking me.",
                Standing {
                    gate: "outside".into(),
                    limits: Limits {
                        min_gap: Some(30 * MINUTE),
                        at_most: None,
                        days: Vec::new(),
                        ends_at: None,
                    },
                    per_thing: true,
                    never: vec![things[2].clone()],
                    notice_after_use: true,
                },
            ),
        ];
        let mut rules = Vec::new();
        for (scope, words, standing) in approvals {
            rules.push(made::<RuleId>(&w.ok(
                owner.clone(),
                Command::RuleAdd(RuleAdd {
                    id: None,
                    scope,
                    role: None,
                    text: words.into(),
                    origin: Some(Origin {
                        member: w.owner.clone(),
                        words: words.into(),
                        at: w.now,
                        said_in: None,
                        thread: None,
                    }),
                    kind: RuleKind::Standing { standing },
                    private: false,
                    answers: Vec::new(),
                    replaces: Vec::new(),
                }),
            )));
        }

        let mut items = Vec::new();
        for (n, outcome) in [0usize, 1, 4].into_iter().enumerate() {
            let mut file = item_under(&outcomes[outcome], TITLES[n]);
            file.things = vec![about(KEYS[n])];
            items.push(w.file(owner.clone(), file).0);
        }

        // A connection the member made (a reader is code, the member's to
        // say), which the hub found sound, and three routines.
        let chat: ConnectionId = made(&w.ok(
            w.member(),
            Command::ConnectionMake(ConnectionMake {
                id: None,
                name: "The team chat".into(),
                reader: "blob:reader".into(),
                runs_on: RunsOn::Kind { kind: "any".into() },
                declares: Declares::default(),
                credential: None,
                kind: None,
                backend: ConnectionBackend::Reader,
                summary: None,
                use_when: None,
                reach: None,
                reader_text: None,
            }),
        ));
        w.hub(Command::HubConnectionChecked(ConnectionChecked {
            connection: chat.clone(),
            version: 1,
            state: ConnectionState::Ok,
            reason: None,
        }))
        .expect("the hub finds it sound");
        let reads = Some(Reads {
            connection: chat,
            what: String::new(),
        });
        let routine =
            |scope: Scope, name: &str, reads: Option<Reads>, does: RoutineDoes| RoutineCreate {
                id: None,
                scope,
                name: name.into(),
                note: String::new(),
                reads,
                when: RoutineWhen::Every {
                    interval: 15 * MINUTE,
                },
                does,
                settings: RoutineSettings::default(),
                gate: None,
            };
        let mut routines: Vec<RoutineId> = Vec::new();
        routines.push(made(&w.ok(
            owner.clone(),
            Command::RoutineCreate(routine(
                Scope::Project {
                    project: projects[0].clone(),
                },
                "Sweep the chat",
                reads.clone(),
                RoutineDoes::File {
                    outcome: Some(outcomes[0].clone()),
                },
            )),
        )));
        let proposed: AskId = made(&w.ok(
            World::agent(&hives[1]),
            Command::RoutinePropose(routine(
                Scope::Project {
                    project: projects[1].clone(),
                },
                "Look at the terms each morning",
                None,
                RoutineDoes::turn("Look at the terms."),
            )),
        ));
        w.ok(
            owner.clone(),
            Command::AskAnswer(AskAnswer {
                retention_sources: Default::default(),
                note_files: Vec::new(),
                note_stored: Vec::new(),
                note_refs: Vec::new(),
                kept_files: Vec::new(),
                ask: proposed,
                part: "p1".into(),
                value: AnswerValue::Yes,
                through: "the app".into(),
                note: String::new(),
                expect_rev: None,
            }),
        );
        let check: RoutineId = made(&w.ok(
            owner.clone(),
            Command::RoutineCreate(routine(
                Scope::Workspace,
                "Check the build",
                reads,
                RoutineDoes::Check { name: CHECK.into() },
            )),
        ));
        w.ok(
            owner.clone(),
            Command::RoutineTest(OnRoutine {
                routine: check.clone(),
            }),
        );
        let accepted = w
            .store
            .all::<Routine>()
            .unwrap()
            .into_iter()
            .find(|r| r.name == "Look at the terms each morning")
            .expect("the member's yes makes the routine");
        routines.push(accepted.id);
        routines.push(check);
        // The sweep's first run files one item.
        let first: RunId = made(
            &w.hub(Command::HubRunStarted(RunStart {
                id: None,
                routine: routines[0].clone(),
                asked: false,
                cause: None,
            }))
            .expect("the sweep runs"),
        );
        let filed = w.ok(
            Actor::Routine {
                routine: routines[0].clone(),
            },
            Command::ItemFile(item_under(&outcomes[0], "Answer the printer")),
        );
        let by_runs: Vec<u64> = filed.events.iter().map(|e| e.seq).collect();
        if let Output::Filed { item, .. } = &filed.output {
            items.push(item.clone());
        }
        w.hub(Command::HubRunEnded(RunEnd {
            run: first,
            result: RunResult::Ok,
            counts: RunCounts::default(),
            summary: "Filed one.".into(),
            error: None,
            items: Vec::new(),
            position: Some("1".into()),
        }))
        .expect("the run ends");

        Lab {
            w,
            hives,
            others,
            projects,
            outcomes,
            threads,
            places,
            nodes,
            roles,
            models,
            resources,
            things,
            rules,
            items,
            asks: Vec::new(),
            holds: Vec::new(),
            routines,
            by_runs,
            accepted: Vec::new(),
            rule_uses: HashMap::new(),
            lifts: BTreeSet::new(),
            acted: HashMap::new(),
            eager: Client::new(),
            idle: Client::new(),
        }
    }

    /// Points a step at something it can act on, most of the time. Drawn
    /// blind, most steps would name an item nobody has claimed or an ask
    /// nobody has answered, and the histories would be mostly refusals.
    fn aim(&self, op: Op, seen: &Snap) -> Op {
        let an_item = |n: u8, good: &dyn Fn(&Item) -> bool| {
            index_where(&self.items, &seen.items, n, good).unwrap_or(n)
        };
        let an_ask = |n: u8, good: &dyn Fn(&Ask) -> bool| {
            index_where(&self.asks, &seen.asks, n, good).unwrap_or(n)
        };
        let a_thread = |n: u8, good: &dyn Fn(&Thread) -> bool| {
            index_where(&self.threads, &seen.threads, n, good).unwrap_or(n)
        };
        let thread_at = |id: &ThreadId| {
            self.threads
                .iter()
                .position(|thread| thread == id)
                .map(|at| at as u8)
        };
        let answered = |ask: &Ask| ask.parts[0].answer.is_some();
        let waiting_to_be_used = |ask: &Ask| {
            ask.parts[0]
                .answer
                .as_ref()
                .is_some_and(|given| given.used.is_none() && given.value != AnswerValue::No)
        };
        match op {
            Op::Claim {
                thread,
                item,
                minutes,
            } => Op::Claim {
                thread,
                item: an_item(item, &|i| i.state == ItemState::Open),
                minutes,
            },
            Op::Renew { thread, item } => {
                let item = an_item(item, &|i| i.claim.is_some());
                let holder = pick(&self.items, item)
                    .and_then(|id| seen.items.get(&id))
                    .and_then(|i| i.claim.as_ref())
                    .and_then(|claim| thread_at(&claim.thread));
                Op::Renew {
                    thread: holder.unwrap_or(thread),
                    item,
                }
            }
            Op::Release { item, member } => Op::Release {
                item: an_item(item, &|i| i.claim.is_some()),
                member,
            },
            Op::Close { item, by, version } => Op::Close {
                item: an_item(item, &|i| i.state.owed()),
                by,
                version,
            },
            Op::Reopen { item } => Op::Reopen {
                item: an_item(item, &|i| !i.state.owed()),
            },
            // A helper is wanted by a running thread, when there is one.
            Op::Helper { parent, role } => Op::Helper {
                parent: a_thread(parent, &|t| t.state == ThreadState::Running),
                role,
            },
            // One turn in four is wanted by a thread whose role no longer
            // lets it be where it is, when there is one.
            Op::WantTurn { thread, person } if thread % 4 == 0 => {
                let misplaced = |t: &Thread| {
                    matches!(t.state, ThreadState::Asleep | ThreadState::Warm)
                        && t.role
                            .as_ref()
                            .and_then(|role| seen.roles.get(role))
                            .is_some_and(|role| {
                                !role.may_use.places.is_empty()
                                    && t.pinned_place
                                        .as_ref()
                                        .or(t.place.as_ref())
                                        .is_some_and(|place| !role.may_use.places.contains(place))
                            })
                };
                Op::WantTurn {
                    thread: a_thread(thread, &misplaced),
                    person,
                }
            }
            // Keeping a role to one place is aimed at the role of a thread
            // that is somewhere else, when there is one.
            Op::Rights { role, what } if what % 6 < 2 => {
                let elsewhere = seen
                    .threads
                    .values()
                    .filter(|t| matches!(t.state, ThreadState::Asleep | ThreadState::Warm))
                    .find_map(|t| {
                        let role = self.roles.iter().position(|r| Some(r) == t.role.as_ref())?;
                        let here = t.place.as_ref()?;
                        let other = self.places.iter().position(|place| place != here)?;
                        Some((role as u8, other as u8))
                    });
                match elsewhere {
                    Some((role, other)) => Op::Rights {
                        role,
                        what: what % 6 + 6 * other,
                    },
                    None => Op::Rights { role, what },
                }
            }
            // Taking away what a role may decide is aimed at a role a
            // project hands a gate to, when there is one.
            Op::Rights { role, what } if what % 6 >= 4 => {
                let relied_on = seen
                    .projects
                    .values()
                    .flat_map(|project| project.settings.gates.iter())
                    .find_map(|gate| match &gate.decides {
                        Decides::Role { role } => self.roles.iter().position(|r| r == role),
                        _ => None,
                    });
                Op::Rights {
                    role: relied_on.map_or(role, |at| at as u8),
                    what,
                }
            }
            Op::Raise {
                thread,
                item: Some(item),
                kind,
                thing,
            } if kind % 3 == 0 => Op::Raise {
                thread,
                item: Some(an_item(item, &|i| {
                    i.state.owed() && matches!(i.closes_on, ClosesOn::Answer { .. })
                })),
                kind,
                thing,
            },
            Op::Answer { ask, yes } => Op::Answer {
                ask: an_ask(ask, &|a| a.state == AskState::Open),
                yes,
            },
            Op::TakeBack { ask } => Op::TakeBack {
                ask: an_ask(ask, &answered),
            },
            Op::UseAnswer { ask, altered } => Op::UseAnswer {
                ask: an_ask(ask, &waiting_to_be_used),
                altered,
            },
            // Half the new versions land on a thing an answer rests on, so
            // that answers do go stale before they are used. The rest, and
            // those with no such answer, land on a second thing of an item
            // that was proved on its first, so that a new version of one
            // thing meets an item proved on another.
            Op::Report {
                thing,
                version: Some(version),
                event,
                check,
                by,
            } => {
                let at = |id: &ThingId| {
                    self.things
                        .iter()
                        .position(|thing| thing == id)
                        .map(|at| at as u8)
                };
                let rests_on = seen
                    .asks
                    .values()
                    .filter(|ask| waiting_to_be_used(ask))
                    .filter_map(|ask| ask.parts[0].on.as_ref()?.thing.as_ref())
                    .filter_map(at)
                    .nth(thing as usize % 3)
                    .filter(|_| version % 2 == 0);
                let beside: Vec<u8> = seen
                    .items
                    .values()
                    .filter(|item| item.state == ItemState::Closed)
                    .filter_map(|item| match &item.proof.as_ref()?.what {
                        ProofOf::Check {
                            thing: Some(of), ..
                        }
                        | ProofOf::Event {
                            thing: Some(of), ..
                        } => Some((&item.id, of)),
                        _ => None,
                    })
                    .flat_map(|(id, of)| {
                        seen.links
                            .iter()
                            .filter(move |link| link.item == *id && link.thing != *of)
                            .map(|link| &link.thing)
                    })
                    .filter_map(at)
                    .collect();
                let beside = beside.get(thing as usize % beside.len().max(1)).copied();
                // One in six goes, with another version, onto the thing an
                // item was proved on, so that the item reopens.
                let proved_on: Vec<(u8, u8)> = seen
                    .items
                    .values()
                    .filter(|item| item.state == ItemState::Closed)
                    .filter_map(|item| {
                        let proof = item.proof.as_ref()?;
                        let made_for = proof.version.as_ref()?;
                        let of = match &proof.what {
                            ProofOf::Check {
                                thing: Some(of), ..
                            }
                            | ProofOf::Event {
                                thing: Some(of), ..
                            } => of,
                            _ => return None,
                        };
                        let other =
                            (0..VERSIONS.len() as u8).find(|&n| self::version(n) != *made_for)?;
                        Some((at(of)?, other))
                    })
                    .collect();
                let again = proved_on
                    .get(thing as usize % proved_on.len().max(1))
                    .copied()
                    .filter(|_| version % 6 == 1);
                match again {
                    Some((thing, other)) => Op::Report {
                        thing,
                        version: Some(other),
                        event,
                        check,
                        by,
                    },
                    None => Op::Report {
                        thing: rests_on.or(beside).unwrap_or(thing),
                        version: Some(version),
                        event,
                        check,
                        by,
                    },
                }
            }
            // Most handovers are of an outcome that has a keeper, to a Hive
            // thread of its project.
            Op::HandOver { outcome, to, by } => {
                let kept = index_where(&self.outcomes, &seen.outcomes, outcome, |o| {
                    o.keeper.is_some()
                });
                let project = kept
                    .and_then(|at| pick(&self.outcomes, at))
                    .and_then(|id| seen.outcomes.get(&id))
                    .map(|o| o.project.clone());
                let theirs: Vec<u8> = self
                    .discussions()
                    .iter()
                    .enumerate()
                    .filter(|(_, hive)| {
                        seen.threads
                            .get(*hive)
                            .is_some_and(|t| t.project.as_ref() == project.as_ref())
                    })
                    .map(|(at, _)| at as u8)
                    .collect();
                Op::HandOver {
                    outcome: kept.unwrap_or(outcome),
                    to: theirs
                        .get(to as usize % theirs.len().max(1))
                        .copied()
                        .filter(|_| project.is_some())
                        .unwrap_or(to),
                    by,
                }
            }
            // A link goes onto an item that closes on a check or an event,
            // so that some of those are about two things.
            Op::Link {
                item,
                thing,
                on: true,
            } => Op::Link {
                item: an_item(item, &|i| {
                    i.state.owed()
                        && matches!(i.closes_on, ClosesOn::Check { .. } | ClosesOn::Event { .. })
                }),
                thing,
                on: true,
            },
            Op::Resume { project } => Op::Resume {
                project: index_where(&self.projects, &seen.projects, project, |p| {
                    matches!(p.state, ProjectState::Paused | ProjectState::Stopped)
                })
                .unwrap_or(project),
            },
            Op::EndTurn { thread } => Op::EndTurn {
                thread: a_thread(thread, &|t| t.state == ThreadState::Running),
            },
            Op::RunNext { thread } => Op::RunNext {
                thread: a_thread(thread, &|t| t.state == ThreadState::Queued),
            },
            Op::LeaveQueue { thread } => Op::LeaveQueue {
                thread: a_thread(thread, &|t| t.state == ThreadState::Queued),
            },
            Op::GiveBack { thread, resource } => {
                let holder = pick(&self.resources, resource)
                    .and_then(|id| seen.resources.get(&id))
                    .and_then(|r| r.holders.first())
                    .and_then(|holder| match &holder.by {
                        Runner::Thread { thread } => thread_at(thread),
                        Runner::Job { .. } => None,
                    });
                Op::GiveBack {
                    thread: match holder {
                        Some(holder) if thread % 5 != 4 => holder,
                        _ => thread,
                    },
                    resource,
                }
            }
            other => other,
        }
    }

    /// The command a step stands for, given what exists now. `None` when
    /// there is nothing for it to act on.
    /// Every Hive discussion the history started: each project's first,
    /// then its second.
    fn discussions(&self) -> Vec<ThreadId> {
        self.hives.iter().chain(&self.others).cloned().collect()
    }

    /// The routines whose run is going, or is not, or all when none is.
    fn routines_where(&self, going: bool) -> Vec<RoutineId> {
        let these: Vec<RoutineId> = self
            .routines
            .iter()
            .filter(|id| {
                self.w
                    .store
                    .find::<Routine>(id.as_str())
                    .ok()
                    .flatten()
                    .is_some_and(|r| r.running.is_some() == going)
            })
            .cloned()
            .collect();
        if these.is_empty() {
            self.routines.clone()
        } else {
            these
        }
    }

    fn plan(&self, op: Op) -> Option<Plan> {
        let w = &self.w;
        let now = w.now;
        let member = w.member();
        let plain = |actor: Actor, command: Command| {
            Some(Plan {
                actor,
                command,
                expect: Vec::new(),
            })
        };
        match op {
            Op::Pass(_) | Op::Tick | Op::Again { .. } | Op::Sync => None,
            Op::File {
                by,
                outcome,
                thing,
                title,
                closes,
                claim,
                behind,
            } => {
                // One in three is filed by a discussion, under an outcome
                // that may be another discussion's to keep.
                let discussion = if by % 3 == 1 {
                    pick(&self.discussions(), by / 3)
                } else {
                    None
                };
                let thread = match &discussion {
                    Some(discussion) => discussion.clone(),
                    None => pick(&self.threads, by)?,
                };
                let by_member = by % 3 == 0;
                // A discussion files under an outcome of its project that
                // another keeps, where there is one.
                let kept_by_another: Vec<OutcomeId> = match &discussion {
                    Some(discussion) => {
                        let project = self
                            .w
                            .store
                            .find::<Thread>(discussion.as_str())
                            .ok()
                            .flatten()
                            .and_then(|t| t.project);
                        self.outcomes
                            .iter()
                            .filter(|o| {
                                self.w
                                    .store
                                    .find::<Outcome>(o.as_str())
                                    .ok()
                                    .flatten()
                                    .is_some_and(|o| {
                                        Some(&o.project) == project.as_ref()
                                            && o.keeper.as_ref().is_some_and(|k| k != discussion)
                                    })
                            })
                            .cloned()
                            .collect()
                    }
                    None => Vec::new(),
                };
                let under = match pick(&kept_by_another, outcome) {
                    Some(kept) => kept,
                    None => pick(&self.outcomes, outcome)?,
                };
                let mut file = item_under(
                    &under,
                    TITLES[title as usize % TITLES.len()],
                );
                if let Some(n) = thing {
                    file.things = vec![about(KEYS[n as usize % KEYS.len()])];
                }
                file.closes_on = match closes % 6 {
                    0 | 1 => ClosesOn::Manual,
                    2 => ClosesOn::Check {
                        name: CHECK.into(),
                        version: None,
                    },
                    3 => ClosesOn::Check {
                        name: CHECK.into(),
                        version: Some(version(closes / 6)),
                    },
                    4 => ClosesOn::Event {
                        pattern: EVENT.into(),
                    },
                    _ => ClosesOn::Answer { ask: None },
                };
                // Half the items that close on a check or an event are
                // about a second thing as well.
                let proved_on_a_thing = matches!(
                    file.closes_on,
                    ClosesOn::Check { .. } | ClosesOn::Event { .. }
                );
                if let (Some(n), true) = (thing, proved_on_a_thing && outcome % 2 == 0) {
                    file.things.push(about(KEYS[(n as usize + 1) % KEYS.len()]));
                }
                // One item in five takes an action that goes outside, and
                // half of those spend as well.
                if title % 5 == 0 {
                    file.gate.push("outside".into());
                    if closes % 2 == 0 {
                        file.gate.push("spends".into());
                    }
                }
                // One item in four is filed for a role: the reviewers when
                // it is in their project, else the writers or the checkers.
                if title % 4 == 0 {
                    let in_first = (outcome as usize % self.outcomes.len()) < 3;
                    let role = match closes % 3 {
                        2 if !in_first => 0,
                        n => n as usize,
                    };
                    file.holder = Some(Holder::Agent {
                        role: Some(self.roles[role].clone()),
                    });
                }
                if claim && !by_member && discussion.is_none() {
                    file.claim = Some(NewClaim {
                        thread: Some(thread.clone()),
                        lease: 10 * MINUTE,
                    });
                }
                if let Some(n) = behind {
                    file.waits_on = vec![waits_on_item(&pick(&self.items, n)?)];
                }
                let actor = if by_member {
                    member
                } else {
                    World::agent(&thread)
                };
                plain(actor, Command::ItemFile(file))
            }
            Op::Claim {
                thread,
                item,
                minutes,
            } => {
                let thread = pick(&self.threads, thread)?;
                plain(
                    World::agent(&thread),
                    Command::ItemClaim(ItemClaim {
                        item: pick(&self.items, item)?,
                        thread: Some(thread),
                        lease: (minutes as Millis % 40 + 1) * MINUTE,
                    }),
                )
            }
            Op::Renew { thread, item } => {
                let thread = pick(&self.threads, thread)?;
                plain(
                    World::agent(&thread),
                    Command::ItemRenew(ItemClaim {
                        item: pick(&self.items, item)?,
                        thread: Some(thread),
                        lease: 15 * MINUTE,
                    }),
                )
            }
            Op::Release {
                item,
                member: by_member,
            } => {
                let item = pick(&self.items, item)?;
                let actor = match (by_member, w.item(&item).claim) {
                    (false, Some(claim)) => World::agent(&claim.thread),
                    _ => member,
                };
                plain(
                    actor,
                    Command::ItemRelease(ItemRelease { item, note: None }),
                )
            }
            Op::Hold { item, to } => {
                let holder = match to % 8 {
                    0 => Holder::Member {
                        member: w.owner.clone(),
                    },
                    1 => Holder::Outside {
                        who: "their accountant".into(),
                    },
                    2 => Holder::Outside {
                        who: "their counsel".into(),
                    },
                    3 => Holder::System {
                        name: "the registry".into(),
                    },
                    4 => Holder::Time {
                        until: now + 45 * MINUTE,
                    },
                    5 => Holder::None,
                    6 => Holder::Agent { role: None },
                    _ => Holder::Agent {
                        role: Some(self.roles[to as usize / 8 % 2].clone()),
                    },
                };
                plain(
                    member,
                    Command::ItemHold(ItemHold {
                        retention_sources: Default::default(),
                        clear_target: false,
                        target: None,
                        item: pick(&self.items, item)?,
                        holder,
                        note: None,
                        epoch: None,
                        auto_dispatch: None,
                        handoff: None,
                        handoff_post: None,
                    }),
                )
            }
            Op::Wait { item, on, replace } => {
                let wait = match on % 5 {
                    0 | 1 => WaitOn::Item {
                        item: pick(&self.items, on / 5)?,
                    },
                    2 => WaitOn::Time {
                        at: now + (on as Millis / 5 + 1) * MINUTE,
                    },
                    3 => WaitOn::Event {
                        pattern: EVENT.into(),
                    },
                    _ => WaitOn::Capacity {
                        of: Capacity::Resource {
                            resource: pick(&self.resources, on / 5)?,
                        },
                    },
                };
                plain(
                    member,
                    Command::ItemWait(ItemWait {
                        item: pick(&self.items, item)?,
                        on: vec![NewWait {
                            on: wait,
                            stuck_after: (on % 2 == 0).then_some(now + 20 * MINUTE),
                            when: None,
                            on_skip: Default::default(),
                        }],
                        replace,
                    }),
                )
            }
            Op::Park { item, minutes } => {
                let by_event = minutes % 4 == 0;
                plain(
                    member,
                    Command::ItemPark(ItemPark {
                        item: pick(&self.items, item)?,
                        until: (!by_event).then_some(now + (minutes as Millis % 60 + 1) * MINUTE),
                        event: by_event.then(|| EVENT.to_owned()),
                        epoch: None,
                    }),
                )
            }
            Op::Close {
                item,
                by,
                version: v,
            } => {
                let id = pick(&self.items, item)?;
                let row = w.item(&id);
                let actor = if by % 2 == 0 {
                    member
                } else {
                    match &row.claim {
                        Some(claim) => World::agent(&claim.thread),
                        None => World::agent(&pick(&self.threads, by)?),
                    }
                };
                let linked = w
                    .store
                    .all::<ItemThing>()
                    .expect("the store reads")
                    .into_iter()
                    .find(|link| link.item == id)
                    .map(|link| link.thing);
                let made_for = match v % 5 {
                    0 => None,
                    n => Some(version(n)),
                };
                // Now and then a proof of the wrong kind is offered.
                let (proof, version) = match (&row.closes_on, v % 11 == 10) {
                    (_, true) | (ClosesOn::Manual, _) => (
                        ProofOf::Manual {
                            note: "It is done.".into(),
                        },
                        None,
                    ),
                    (ClosesOn::Check { name, .. }, _) => (
                        ProofOf::Check {
                            name: name.clone(),
                            thing: linked,
                        },
                        made_for,
                    ),
                    (ClosesOn::Event { pattern }, _) => (
                        ProofOf::Event {
                            name: pattern.clone(),
                            thing: None,
                        },
                        None,
                    ),
                    (ClosesOn::Answer { ask }, _) => (
                        ProofOf::Answer {
                            ask: ask.clone().or_else(|| pick(&self.asks, v))?,
                        },
                        None,
                    ),
                };
                plain(
                    actor,
                    Command::ItemClose(ItemClose {
                        retention_sources: Default::default(),
                        item: id,
                        proof,
                        version,
                        epoch: None,
                        result: None,
                        tags: Vec::new(),
                    }),
                )
            }
            Op::Reopen { item } => plain(
                member,
                Command::ItemReopen(ItemNote {
                    retention_sources: Default::default(),
                    item: pick(&self.items, item)?,
                    note: "It was not finished after all.".into(),
                }),
            ),
            Op::Drop { item } => plain(
                member,
                Command::ItemDrop(ItemNote {
                    retention_sources: Default::default(),
                    item: pick(&self.items, item)?,
                    note: "No longer needed.".into(),
                }),
            ),
            Op::Move { item, outcome } => plain(
                member,
                Command::ItemMove(ItemMove {
                    item: pick(&self.items, item)?,
                    outcome: Some(pick(&self.outcomes, outcome)?),
                    project: None,
                    rank: None,
                }),
            ),
            Op::Rank { item, stale } => {
                let id = pick(&self.items, item)?;
                let seen = if stale {
                    Revision::ZERO
                } else {
                    w.item(&id).rev
                };
                Some(Plan {
                    actor: member,
                    expect: vec![Expect {
                        row: RowRef::new(RowKind::Item, id.as_str()),
                        rev: seen,
                    }],
                    command: Command::ItemRank(ItemRank {
                        item: id,
                        rank: Rank::first(),
                    }),
                })
            }
            Op::Report {
                thing,
                version: v,
                event,
                check,
                by,
            } => plain(
                // Half the reports are the member's: a thread changes only
                // its own project's items by a report
                // (`itm_01M9N3DSBBERDH58M34RZKF6H9`,
                // `itm_01M9P2HPGC5ATWV60FP23B3X3N`), and a thread picked at
                // random is mostly of another project, so the member keeps
                // report closes, wakes and waits reached; the threads keep
                // the work they may not change passed over. Who reports is
                // its own choice (`by`), never the thing's.
                if by % 2 == 0 { member.clone() } else { World::agent(&pick(&self.threads, by / 2)?) },
                Command::ThingReport(ThingReport {
                    thing: pick(&self.things, thing)?,
                    state: None,
                    version: v.map(version),
                    event: event.then(|| EVENT.to_owned()),
                    check: check.map(|(passed, made_for)| CheckReport {
                        name: CHECK.into(),
                        passed,
                        version: made_for.map(version),
                    }),
                }),
            ),
            Op::Link { item, thing, on } => {
                let item = pick(&self.items, item)?;
                let thing = pick(&self.things, thing)?;
                if on {
                    plain(
                        member,
                        Command::ThingLink(ThingLink {
                            item,
                            thing,
                            relation: String::new(),
                        }),
                    )
                } else if w.item(&item).state.owed() {
                    plain(member, Command::ThingUnlink(ThingUnlink { item, thing }))
                } else {
                    None
                }
            }
            Op::Raise {
                thread,
                item,
                kind,
                thing,
            } => {
                let thread = pick(&self.threads, thread)?;
                let about_item = item.and_then(|n| pick(&self.items, n));
                let kinds = [
                    PartKind::Draft,
                    PartKind::Spend,
                    PartKind::Approve,
                    PartKind::Choice,
                    PartKind::Text,
                ];
                let mut part: NewPart =
                    serde_json::from_value(kinds[kind as usize % kinds.len()].example())
                        .expect("an example is a part");
                part.id = Some(PART.into());
                part.required = true;
                if let Some(n) = thing {
                    part.on = Some(PartOn {
                        thing: Some(pick(&self.things, n)?),
                        last_message: None,
                    });
                }
                if let (PartSpec::Draft { then, .. }, Some(item), true) =
                    (&mut part.spec, &about_item, kind % 2 == 0)
                {
                    *then = Some(item.clone());
                }
                // One raise in four names the member it is for.
                let to = (kind / 5 % 4 == 1).then(|| w.owner.clone());
                plain(
                    World::agent(&thread),
                    Command::AskRaise(AskRaise {
                        deliverables: Vec::new(),
                        retention_sources: Default::default(),
                        kept_media: Vec::new(),
                        project: None,
                        id: None,
                        item: about_item,
                        thread: None,
                        to,
                        title: "May this go ahead?".into(),
                        attachments: Vec::new(),
                        blocking: kind % 3 == 0,
                        gate: None,
                        gates: Vec::new(),
                        parts: vec![part],
                        together: false,
                        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
                        blocks: Vec::new(),
                    }),
                )
            }
            Op::Answer { ask, yes } => {
                let id = pick(&self.asks, ask)?;
                let row = w.ask(&id);
                // An ask raised to Hive is that Hive thread's to answer, or,
                // every other time, another live Hive thread of its project.
                let sibling = |hive: &ThreadId| {
                    let project = row.project.as_ref()?;
                    let role = w.project_role(project, ProjectRole::Hive);
                    self.threads.iter().find(|t| {
                        *t != hive
                            && w
                                .store
                                .find::<Thread>(t.as_str())
                                .ok()
                                .flatten()
                                .is_some_and(|t| {
                                    t.project.as_ref() == Some(project)
                                        && t.role.as_ref() == Some(&role)
                                        && t.state != ThreadState::Archived
                                })
                    })
                };
                let answerer = match &row.for_hive {
                    Some(hive) if ask % 2 == 1 => World::agent(sibling(hive).unwrap_or(hive)),
                    Some(hive) => World::agent(hive),
                    None => member.clone(),
                };
                let value = match &w.ask(&id).parts[0].spec {
                    PartSpec::Choice { options, .. } => AnswerValue::Chosen {
                        options: vec![options[0].id.clone()],
                    },
                    PartSpec::Text { .. } => AnswerValue::Text {
                        text: "Lead with the date.".into(),
                    },
                    _ if yes => AnswerValue::Yes,
                    _ => AnswerValue::No,
                };
                plain(
                    answerer,
                    Command::AskAnswer(AskAnswer {
                        retention_sources: Default::default(),
                        note_files: Vec::new(),
                        note_stored: Vec::new(),
                        note_refs: Vec::new(),
                        kept_files: Vec::new(),
                        ask: id,
                        part: PART.into(),
                        value,
                        through: "the desktop client".into(),
                        note: String::new(),
                        expect_rev: None,
                    }),
                )
            }
            Op::TakeBack { ask } => plain(
                member,
                Command::AskTakeBack(AskTakeBack {
                    ask: pick(&self.asks, ask)?,
                    part: PART.into(),
                }),
            ),
            Op::Withdraw { ask } => plain(
                member,
                Command::AskWithdraw(AskWithdraw {
                    note_files: Vec::new(),
                    note_stored: Vec::new(),
                    note_refs: Vec::new(),
                    kept_files: Vec::new(),
                    retention_sources: Default::default(),
                    ask: pick(&self.asks, ask)?,
                    note: "No longer needed.".into(),
                }),
            ),
            Op::UseAnswer { ask, altered } => {
                let id = pick(&self.asks, ask)?;
                let (draft, spend) = match &w.ask(&id).parts[0].spec {
                    PartSpec::Draft {
                        recipient, text, ..
                    } => (
                        Some(DraftSent {
                            recipient: recipient.clone(),
                            text: if altered {
                                format!("{text} And one more thing.")
                            } else {
                                text.clone()
                            },
                        }),
                        None,
                    ),
                    PartSpec::Spend {
                        vendor,
                        item,
                        amount,
                        currency,
                        ..
                    } => (
                        None,
                        Some(SpendMade {
                            vendor: vendor.clone(),
                            item: item.clone(),
                            amount: amount.unwrap_or(0) + altered as i64,
                            currency: currency.clone(),
                        }),
                    ),
                    _ => (None, None),
                };
                plain(
                    Actor::Hub,
                    Command::HubAnswerUsed(AnswerUse {
                        ask: id,
                        part: PART.into(),
                        draft,
                        spend,
                        last_message: None,
                        unapplied: None,
                    }),
                )
            }
            Op::UseRule {
                rule,
                thing,
                reason,
            } => plain(
                Actor::Hub,
                Command::RuleUsed(RuleUsed {
                    rule: pick(&self.rules, rule)?,
                    thread: Some(pick(&self.threads, rule / 2)?),
                    item: None,
                    thing: thing.and_then(|n| pick(&self.things, n)),
                    reason: reason.then(|| "They asked for it sooner than usual.".to_owned()),
                }),
            ),
            Op::Pause {
                project,
                stop,
                outcome,
                item,
            } => {
                let args = ProjectPause {
                    project: pick(&self.projects, project)?,
                    reason: "The budget is under review.".into(),
                    keep: Keep {
                        outcomes: outcome
                            .and_then(|n| pick(&self.outcomes, n))
                            .into_iter()
                            .collect(),
                        items: item
                            .and_then(|n| pick(&self.items, n))
                            .into_iter()
                            .collect(),
                        routines: Vec::new(),
                    },
                };
                let command = if stop {
                    Command::ProjectStop(args)
                } else {
                    Command::ProjectPause(args)
                };
                plain(member, command)
            }
            Op::Resume { project } => {
                let project = pick(&self.projects, project)?;
                let state = w
                    .store
                    .find::<Project>(project.as_str())
                    .expect("the store reads")?
                    .state;
                let command = if state == ProjectState::Stopped {
                    Command::ProjectStart(OnProject { project })
                } else {
                    Command::ProjectResume(OnProject { project })
                };
                plain(member, command)
            }
            Op::CloseOutcome { outcome } => plain(
                member,
                Command::OutcomeClose(OnOutcome {
                    outcome: pick(&self.outcomes, outcome)?,
                }),
            ),
            Op::MoveOutcome { outcome, under } => plain(
                member,
                Command::OutcomeMove(OutcomeMove {
                    outcome: pick(&self.outcomes, outcome)?,
                    parent: under.and_then(|n| pick(&self.outcomes, n)),
                    rank: None,
                }),
            ),
            Op::WantTurn { thread, person } => plain(
                Actor::Hub,
                Command::HubTurnWanted(TurnWanted {
                    thread: pick(&self.threads, thread)?,
                    person_waiting: person,
                    move_up_only_if_queued: false,
                }),
            ),
            Op::BeginTurn { thread, person, node } => plain(
                Actor::Hub,
                Command::HubTurnBegun(TurnBegun {
                    thread: pick(&self.threads, thread)?,
                    person_waiting: person,
                    node: match node {
                        Some(n) => Some(pick(&self.nodes, n)?),
                        None => None,
                    },
                    sandbox_provider: None,
                    sandbox_workspace: None,
                    in_vm: false,
                }),
            ),
            Op::EndTurn { thread } => plain(
                Actor::Hub,
                Command::HubTurnEnded(OnThread {
                    thread: pick(&self.threads, thread)?,
                }),
            ),
            Op::Take {
                thread,
                resource,
                minutes,
            } => plain(
                World::agent(&pick(&self.threads, thread)?),
                Command::ResourceTake(ResourceTake {
                    resource: pick(&self.resources, resource)?,
                    by: None,
                    lease: minutes.map(|m| (m as Millis % 30 + 1) * MINUTE),
                    amount: None,
                }),
            ),
            Op::GiveBack { thread, resource } => plain(
                World::agent(&pick(&self.threads, thread)?),
                Command::ResourceGiveBack(ResourceGiveBack {
                    resource: pick(&self.resources, resource)?,
                    by: None,
                }),
            ),
            Op::RunNext { thread } => plain(
                member,
                Command::QueueRunNext(OnQueued {
                    who: Runner::Thread {
                        thread: pick(&self.threads, thread)?,
                    },
                }),
            ),
            Op::LeaveQueue { thread } => plain(
                member,
                Command::QueueCancel(OnQueued {
                    who: Runner::Thread {
                        thread: pick(&self.threads, thread)?,
                    },
                }),
            ),
            Op::Limit { of, to } => {
                let to = to as u32 % 3 + 1;
                let command = match of % 6 {
                    0 | 1 => Command::PlaceUpdate(PlaceUpdate { region: None, 
                        kind: None,
                        place: pick(&self.places, of / 6)?,
                        name: None,
                        keeps_idle: None,
                        updates: None,
                        clear_keeps_idle: false,
                        at_once: Some(to),
                        when_full: None,
                        state: None,
                    }),
                    2 => Command::PlaceUpdate(PlaceUpdate { region: None, 
                        kind: None,
                        place: pick(&self.places, of / 6)?,
                        name: None,
                        keeps_idle: None,
                        updates: None,
                        clear_keeps_idle: false,
                        at_once: None,
                        when_full: None,
                        state: Some(if to == 1 {
                            PlaceState::Off
                        } else {
                            PlaceState::On
                        }),
                    }),
                    // Three lifts a role's limit.
                    3 => Command::RoleUpdate(RoleUpdate {
                        stuck_if_silent: None,
                        role: pick(&self.roles, of / 6)?,
                        name: None,
                        model: None,
                        harness: None,
                        effort: None,
                        fallbacks: None,
                        picks_up: None,
                        may_decide: None,
                        may_use: None,
                        drafts_outward: None,
                        asks_first: None,
                        at_once: (to < 3).then_some(to),
                        compact: None,
                        text: None,
                        clear: if to < 3 {
                            Vec::new()
                        } else {
                            vec![RoleField::AtOnce]
                        },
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
                    _ => Command::ResourceUpdate(ResourceUpdate {
                        resource: pick(&self.resources, of / 6)?,
                        name: None,
                        at_once: Some(to),
                        stock: None,
                    }),
                };
                plain(member, command)
            }
            Op::Wake { item, minutes } => {
                let on_thread = minutes % 5 == 0;
                // Most of a thread's wakes wait on the event, so a report
                // meets thread wakes it may and may not fire
                // (`itm_01M9P2HPGC5ATWV60FP23B3X3N`); chosen from the
                // minutes already drawn, so the histories take the same
                // steps.
                let on_event = on_thread && minutes % 4 != 0;
                let target = if on_thread {
                    WakeTarget::Thread {
                        thread: pick(&self.threads, item)?,
                    }
                } else {
                    WakeTarget::Item {
                        item: pick(&self.items, item)?,
                    }
                };
                plain(
                    member,
                    Command::WakeSet(WakeSet {
                        id: None,
                        target,
                        due_at: (!on_event).then_some(now + (minutes as Millis % 50 + 1) * MINUTE),
                        event: on_event.then(|| EVENT.to_owned()),
                    }),
                )
            }
            Op::HoldBack { item, until } => {
                let releases = match until % 3 {
                    0 => Releases::Item {
                        item: pick(&self.items, until / 3)?,
                    },
                    1 => Releases::Time {
                        at: now + (until as Millis / 3 + 1) * MINUTE,
                    },
                    _ => Releases::Go { member: None },
                };
                plain(
                    member,
                    Command::HoldSet(HoldSet {
                        retention_sources: Default::default(),
                        id: None,
                        reason: "Wait until the board has met.".into(),
                        releases,
                        items: vec![pick(&self.items, item)?],
                    }),
                )
            }
            Op::LetGo { hold } => plain(
                member,
                Command::HoldRelease(OnHold {
                    hold: pick(&self.holds, hold)?,
                }),
            ),
            Op::NewThread { project, role, by } => {
                let hive = pick(&self.hives, project)?;
                let project = pick(&self.projects, project)?;
                let mut thread = new_thread(Some(&project), "A helper");
                thread.role = Some(pick(&self.roles, role)?);
                // Half are started by the project's Hive, half by any
                // thread. The member picks no role.
                let by = if by % 2 == 0 {
                    hive
                } else {
                    pick(&self.threads, by / 2)?
                };
                plain(World::agent(&by), Command::ThreadCreate(thread))
            }
            Op::ModelState { model, state } => {
                let state = match state % 8 {
                    0 => ModelState::Down { since: w.now },
                    1 => ModelState::Limited {
                        until: (state % 16 < 8).then_some(w.now + 10 * MINUTE),
                    },
                    2 => ModelState::SignIn,
                    3 => ModelState::Off,
                    _ => ModelState::Up,
                };
                plain(
                    Actor::Hub,
                    Command::HubModelState(ModelStateSet {
                        model: pick(&self.models, model)?,
                        state,
                    }),
                )
            }
            Op::PinPlace { thread, place } => plain(
                member,
                Command::ThreadPinPlace(ThreadPinPlace {
                    thread: pick(&self.threads, thread)?,
                    place: match place {
                        Some(n) => Some(pick(&self.places, n)?),
                        None => None,
                    },
                }),
            ),
            Op::Gates { project, to } => {
                // What goes outside, or what spends, is handed to a
                // standing approval, to Hive, or to a role.
                let mut gates = default_gates();
                gates[to as usize % 2].decides = match to % 5 {
                    0 => Decides::Standing,
                    1 => Decides::Hive,
                    _ => Decides::Role {
                        role: pick(&self.roles, to / 5)?,
                    },
                };
                plain(
                    member,
                    Command::ProjectSetGates(ProjectSetGates {
                        project: pick(&self.projects, project)?,
                        gates,
                    }),
                )
            }
            Op::Rights { role, what } => {
                let mut update = RoleUpdate {
                    stuck_if_silent: None,
                    role: pick(&self.roles, role)?,
                    name: None,
                    model: None,
                    harness: None,
                    effort: None,
                    fallbacks: None,
                    picks_up: None,
                    may_decide: None,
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
                };
                match what % 6 {
                    0 | 1 => {
                        update.may_use = Some(MayUse {
                            connections: Vec::new(),
                            places: vec![pick(&self.places, what / 6)?],
                        })
                    }
                    2 => update.clear = vec![RoleField::MayUse],
                    3 => update.may_decide = Some(vec!["outside".into(), "spends".into()]),
                    4 => update.may_decide = Some(vec!["spends".into()]),
                    _ => update.clear = vec![RoleField::MayDecide],
                }
                plain(member, Command::RoleUpdate(update))
            }
            Op::Picks { role, what } => {
                let at = role as usize % self.roles.len();
                // The reviewers are their project's: they work in its
                // outcomes only.
                let outcomes = if at == 2 { 3 } else { self.outcomes.len() };
                let mut update = RoleUpdate {
                    stuck_if_silent: None,
                    role: self.roles[at].clone(),
                    name: None,
                    model: None,
                    harness: None,
                    effort: None,
                    fallbacks: None,
                    picks_up: None,
                    may_decide: None,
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
                };
                match what % 3 {
                    0 => {
                        update.picks_up = Some(PicksUp {
                            outcomes: Vec::new(),
                            closes_on: vec![ClosesOnKind::Manual, ClosesOnKind::Answer],
                        })
                    }
                    1 => {
                        update.picks_up = Some(PicksUp {
                            outcomes: vec![self.outcomes[what as usize / 3 % outcomes].clone()],
                            closes_on: Vec::new(),
                        })
                    }
                    _ => update.clear = vec![RoleField::PicksUp],
                }
                plain(member, Command::RoleUpdate(update))
            }
            Op::Helper { parent, role } => plain(
                Actor::Hub,
                Command::HubHelperWanted(HelperWanted {
                    id: None,
                    parent: pick(&self.threads, parent)?,
                    title: "A helper".into(),
                    role: role.and_then(|n| pick(&self.roles, n)),
                    role_name: None,
                    harness: None,
                    model: None,
                    item: None,
                    no_queue: false,
                    wait_mode: None,
                    caller_in_vm: None,
                    caller_node: None,
                }),
            ),
            Op::Archive { thread } => plain(
                member,
                Command::ThreadArchive(OnThread {
                    thread: pick(&self.threads, thread)?,
                }),
            ),
            Op::Steer { thread } => plain(
                member,
                Command::ThreadSteer(ThreadText {
                    thread: pick(&self.threads, thread)?,
                    text: "Use the March figures.".into(),
                    mentions: Vec::new(),
                    execution_target: None,
                    draft: None,
                }),
            ),
            Op::Interrupt { thread } => plain(
                member,
                Command::ThreadInterrupt(OnThread {
                    thread: pick(&self.threads, thread)?,
                }),
            ),
            Op::Remove { thread } => plain(
                member,
                Command::ThreadRemove(OnThread { thread: pick(&self.threads, thread)? }.into()),
            ),
            Op::Respond { ask, yes } => {
                let id = pick(&self.asks, ask)?;
                let row = w.ask(&id);
                let thread = row.thread.clone()?;
                let part = row.parts.iter().find(|part| part.answer.is_none())?;
                let value = match &part.spec {
                    PartSpec::Choice { options, .. } => AnswerValue::Chosen {
                        options: vec![options[0].id.clone()],
                    },
                    PartSpec::Text { .. } => AnswerValue::Text {
                        text: "Lead with the date.".into(),
                    },
                    _ if yes => AnswerValue::Yes,
                    _ => AnswerValue::No,
                };
                plain(
                    member,
                    Command::ThreadRespond(ThreadRespond {
                        kept_files: Vec::new(),
                        thread,
                        request: id.to_string(),
                        response: serde_json::to_value(value).expect("an answer is JSON"),
                    }),
                )
            }
            Op::Propose { project, title } => plain(
                World::agent(&pick(&self.hives, project)?),
                Command::OutcomePropose(OutcomePropose {
                    id: None,
                    title: ["The launch post", "A signed agreement", "The first outcome"]
                        [title as usize % 3]
                        .into(),
                    statement: "It is out and nobody has to ask about it.".into(),
                }),
            ),
            Op::HandOver { outcome, to, by } => plain(
                if by % 4 == 0 {
                    member
                } else {
                    World::agent(&pick(&self.discussions(), by)?)
                },
                Command::OutcomeHandOver(OutcomeHandOver {
                    outcome: pick(&self.outcomes, outcome)?,
                    to: pick(&self.discussions(), to)?,
                    why: "The other discussion has the budget.".into(),
                }),
            ),
            Op::HivePause { project } => plain(
                World::agent(&pick(&self.hives, project)?),
                Command::ProjectPause(ProjectPause {
                    project: pick(&self.projects, project)?,
                    reason: "Waiting for the member's word on the budget.".into(),
                    keep: Keep::default(),
                }),
            ),
            Op::RunStart { routine, cause } => {
                // Half the causes are what a run did, where there is any.
                let all = self
                    .accepted
                    .iter()
                    .flat_map(|(_, applied)| applied.events.iter());
                let mut by_runs: Vec<u64> = all
                    .clone()
                    .filter(|e| matches!(e.actor, Actor::Routine { .. }))
                    .map(|e| e.seq)
                    .collect();
                by_runs.extend(self.by_runs.iter().copied());
                let events: Vec<u64> = if cause % 4 == 0 && !by_runs.is_empty() {
                    by_runs
                } else {
                    all.map(|e| e.seq).collect()
                };
                let cause = (cause % 2 == 0 && !events.is_empty())
                    .then(|| events[(cause as usize / 3) % events.len()]);
                plain(
                    Actor::Hub,
                    Command::HubRunStarted(RunStart {
                        id: None,
                        routine: pick(&self.routines_where(false), routine)?,
                        asked: cause.is_none() && routine % 4 == 1,
                        cause,
                    }),
                )
            }
            Op::RunEnd { routine, ok } => {
                let routine = pick(&self.routines_where(true), routine)?;
                let run = w
                    .store
                    .all::<Run>()
                    .ok()?
                    .into_iter()
                    .filter(|r| r.routine == routine && r.result != Some(RunResult::Missed))
                    .max_by_key(|r| (r.started, r.id.clone()))?;
                plain(
                    Actor::Hub,
                    Command::HubRunEnded(RunEnd {
                        run: run.id,
                        result: if ok { RunResult::Ok } else { RunResult::Failed },
                        counts: RunCounts::default(),
                        summary: "Read what was new.".into(),
                        error: None,
                        items: Vec::new(),
                        position: Some(format!("at {now}")),
                    }),
                )
            }
            Op::RoutineAct {
                routine,
                what,
                target,
            } => {
                // Mostly a routine whose run is going.
                let going: Vec<RoutineId> = self
                    .routines
                    .iter()
                    .filter(|id| {
                        w.store
                            .find::<Routine>(id.as_str())
                            .ok()
                            .flatten()
                            .is_some_and(|r| r.running.is_some())
                    })
                    .cloned()
                    .collect();
                let id = if routine % 5 != 0 && !going.is_empty() {
                    pick(&going, routine)?
                } else {
                    pick(&self.routines, routine)?
                };
                let row: Routine = w.store.find(id.as_str()).ok()??;
                let project = match &row.scope {
                    Scope::Project { project } => Some(project.clone()),
                    Scope::Workspace => None,
                };
                let actor = Actor::Routine {
                    routine: id.clone(),
                };
                // Mostly what is inside its project, sometimes anything.
                let near = target % 4 != 0;
                let outcomes: Vec<OutcomeId> = match (&project, near) {
                    (Some(project), true) => self
                        .outcomes
                        .iter()
                        .filter(|o| {
                            w.store
                                .find::<Outcome>(o.as_str())
                                .ok()
                                .flatten()
                                .is_some_and(|o| o.project == *project)
                        })
                        .cloned()
                        .collect(),
                    _ => self.outcomes.clone(),
                };
                let threads: Vec<ThreadId> = match (&project, near) {
                    (Some(project), true) => self
                        .threads
                        .iter()
                        .filter(|t| {
                            w.store
                                .find::<Thread>(t.as_str())
                                .ok()
                                .flatten()
                                .is_some_and(|t| t.project.as_ref() == Some(project))
                        })
                        .cloned()
                        .collect(),
                    _ => self.threads.clone(),
                };
                let items: Vec<ItemId> = match (&project, near) {
                    (Some(project), true) => self
                        .items
                        .iter()
                        .filter(|i| {
                            w.store
                                .find::<Item>(i.as_str())
                                .ok()
                                .flatten()
                                .is_some_and(|i| i.project.as_ref() == Some(project))
                        })
                        .cloned()
                        .collect(),
                    _ => self.items.clone(),
                };
                let command = match what % 10 {
                    0 | 8 => Command::ItemFile(item_under(
                        &pick(&outcomes, target)?,
                        TITLES[target as usize % TITLES.len()],
                    )),
                    1 | 9 => Command::ThreadSend(ThreadText {
                        thread: pick(&threads, target)?,
                        text: "Something new came in.".into(),
                        mentions: Vec::new(),
                        execution_target: None,
                        draft: None,
                    }),
                    // A thread's wake or an item's, apart from `near`
                    // (`target % 4`), so both meet near and far targets.
                    2 => Command::WakeSet(WakeSet {
                        id: None,
                        target: if (target / 4) % 2 == 0 {
                            WakeTarget::Item {
                                item: pick(&items, target)?,
                            }
                        } else {
                            WakeTarget::Thread {
                                thread: pick(&threads, target)?,
                            }
                        },
                        due_at: Some(now + 60 * MINUTE),
                        event: None,
                    }),
                    3 => {
                        Command::ThreadCreate(new_thread(project.as_ref(), "Started by a routine"))
                    }
                    4 => Command::RoutineRunNow(OnRoutine {
                        routine: pick(&self.routines, target)?,
                    }),
                    5 => Command::ThreadPin(ThreadPin {
                        thread: pick(&self.threads, target)?,
                        on: true,
                    }),
                    6 => Command::ThingReport(ThingReport {
                        thing: pick(&self.things, target)?,
                        state: None,
                        version: None,
                        event: None,
                        check: Some(CheckReport {
                            name: CHECK.into(),
                            passed: target % 2 == 0,
                            version: None,
                        }),
                    }),
                    _ => Command::ThreadSnooze(ThreadSnooze {
                        thread: pick(&self.threads, target)?,
                        until: Some(now + 60 * MINUTE),
                    }),
                };
                plain(actor, command)
            }
            Op::RoutineSet { routine, what } => {
                let routine = pick(&self.routines, routine)?;
                let on = OnRoutine { routine };
                plain(
                    member,
                    match what % 3 {
                        0 => Command::RoutineTurnOn(on),
                        1 => Command::RoutineTurnOff(on),
                        _ => Command::RoutineTest(on),
                    },
                )
            }
            Op::Account { what, thread } => {
                let account = "the main account".to_owned();
                match what % 3 {
                    0 => plain(member, Command::AccountTurnOff(OnAccount { account })),
                    1 => plain(member, Command::AccountTurnOn(OnAccount { account })),
                    _ => plain(
                        Actor::Hub,
                        Command::HubThreadBound(ThreadBound {
                            thread: pick(&self.threads, thread)?,
                            account,
                            from: None,
                            why: "its model is served there".into(),
                        }),
                    ),
                }
            }
        }
    }

    /// Counts each use of a standing approval no command of its own made:
    /// one that lifted an item's gate as the item was claimed, started or
    /// asked about. Judged here, as the item then is: its gate is off it,
    /// and a project's rule is used on that project's items alone (as
    /// `rule.used` naming an item reads it, whoever claims it: a thread
    /// outside projects may), never on a routine's run's doing. The first
    /// use of a rule an `always` made is counted by its origin instead.
    fn learn_lifts(&mut self, events: &[Event]) {
        for event in events.iter().filter(|event| event.kind == EventKind::RuleUsed) {
            let id: RuleId = event.row.id.parse().expect("a rule's id");
            let seq = event.detail["seq"].as_u64().expect("a use's seq") as u32;
            let rule = self.w.store.find::<Rule>(id.as_str()).unwrap().expect("the rule used");
            if seq == 1 && matches!(rule.origin.said_in, Some(SaidIn::Ask { .. })) {
                continue;
            }
            let item: ItemId = event.detail["item"].as_str().expect("a lift names its item").parse().expect("an item's id");
            let item = self.w.item(&item);
            let gate = &rule.standing().expect("only a standing approval is used so").gate;
            assert!(!item.gate.contains(gate), "{id} was used on {}, still gated", item.id);
            assert!(item.from_routine.is_none(), "{id} was used on {}, a routine's", item.id);
            if let Scope::Project { project } = &rule.scope {
                assert_eq!(item.project.as_ref(), Some(project), "{id} was used on {}, another project's", item.id);
            }
            if let Some(role) = &rule.role {
                assert!(matches!(&item.holder, Holder::Agent { role: Some(held) } if held == role), "{id} was used on {}, held for another role", item.id);
            }
            *self.rule_uses.entry(id.clone()).or_default() += 1;
            self.lifts.insert((id, seq));
        }
    }

    /// Remembers what an accepted command made.
    fn learn(&mut self, envelope: &Envelope, applied: &Applied) {
        match &applied.output {
            Output::Filed { item, .. } if !self.items.contains(item) => {
                self.items.push(item.clone());
            }
            Output::Raised { ask } => self.asks.push(ask.id.clone()),
            Output::Created { row } => match row.kind {
                RowKind::Hold => self.holds.push(row.id.parse().expect("a hold's id")),
                RowKind::Thread => self.threads.push(row.id.parse().expect("a thread's id")),
                _ => {}
            },
            _ => {}
        }
        if !matches!(envelope.command, Command::RuleUsed(_)) {
            self.learn_lifts(&applied.events);
        }
        match (&envelope.command, &applied.output) {
            (Command::RuleUsed(used), Output::Done) => {
                *self.rule_uses.entry(used.rule.clone()).or_default() += 1;
            }
            (Command::HubAnswerUsed(used), Output::AnswerUsed) => {
                let acts = self
                    .w
                    .ask(&used.ask)
                    .parts
                    .iter()
                    .any(|part| part.id == used.part && part.spec.acts());
                if acts {
                    *self
                        .acted
                        .entry((used.ask.clone(), used.part.clone()))
                        .or_default() += 1;
                }
            }
            _ => {}
        }
        self.accepted.push((envelope.clone(), applied.clone()));
    }

    fn step(&mut self, op: Op, seen: &Snap) -> Did {
        match op {
            Op::Pass(minutes) => {
                self.w.pass(minutes as Millis * MINUTE);
                Did::Waited
            }
            Op::Tick => {
                let events = self.w.tick();
                self.learn_lifts(&events);
                Did::Ticked(events)
            }
            Op::Sync => {
                self.idle.catch_up(&self.w.store);
                Did::Waited
            }
            Op::Again { which, altered } => {
                if self.accepted.is_empty() {
                    return Did::Waited;
                }
                let (envelope, first) = self.accepted[which as usize % self.accepted.len()].clone();
                if altered {
                    let other = Envelope::new(
                        envelope.id.clone(),
                        envelope.actor.clone(),
                        Command::WorkspaceRename(Named {
                            name: "Another name".into(),
                        }),
                    );
                    Did::Reused(self.w.store.apply(&other, self.w.now))
                } else {
                    Did::Again(first, self.w.store.apply(&envelope, self.w.now))
                }
            }
            _ => {
                let Some(plan) = self.plan(self.aim(op, seen)) else {
                    return Did::Waited;
                };
                let mut envelope = self.w.envelope(plan.actor, plan.command);
                envelope.expect = plan.expect;
                let result = self.w.store.apply(&envelope, self.w.now);
                if let Ok(applied) = &result {
                    self.learn(&envelope, applied);
                }
                Did::Sent(envelope, result)
            }
        }
    }
}

// ---------------------------------------------------------------- the tally

/// What happened across one or more histories, so that it can be said the
/// histories are not idle.
#[derive(Default)]
struct Tally {
    steps: u32,
    /// By command: how often it was accepted, and how often refused.
    commands: BTreeMap<&'static str, (u32, u32)>,
    /// By event: how often it happened.
    events: BTreeMap<&'static str, u32>,
    /// What an event's name alone does not say.
    notable: BTreeMap<&'static str, u32>,
}

impl Tally {
    fn mark(&mut self, what: &'static str) {
        *self.notable.entry(what).or_default() += 1;
    }

    fn note(&mut self, did: &Did, after: &Snap) {
        self.steps += 1;
        let events: &[Event] = match did {
            Did::Sent(envelope, Ok(applied)) => {
                self.commands.entry(envelope.command.name()).or_default().0 += 1;
                if let (Command::ThreadCreate(_), Actor::Thread { .. }) =
                    (&envelope.command, &envelope.actor)
                {
                    self.mark("a thread started by a thread, in a role that may do no more");
                }
                // A turn a paired node began (`hub.turn_begun` naming it):
                // let in at that node's own place, or kept out there and
                // weighed again off it, entering the queue.
                if let Command::HubTurnBegun(TurnBegun { thread, node: Some(node), .. }) = &envelope.command {
                    let at_its_place = after
                        .threads
                        .get(thread)
                        .and_then(|t| t.place.as_ref())
                        .and_then(|p| after.places.get(p))
                        .is_some_and(|p| p.node.as_ref() == Some(node));
                    match &applied.output {
                        Output::Started if at_its_place => {
                            self.mark("a turn a paired node began let in at its place")
                        }
                        Output::Queued { .. }
                            if applied.events.iter().any(|e| e.kind == EventKind::QueueEntered) =>
                        {
                            self.mark("a turn a paired node began kept out there and queued off it")
                        }
                        _ => {}
                    }
                }
                if let Command::HubHelperWanted(_) = &envelope.command {
                    self.mark("a helper started under its parent");
                    if applied
                        .events
                        .iter()
                        .any(|e| e.kind == EventKind::ThreadHelperQueued)
                    {
                        self.mark("a helper queued: no room for it");
                    }
                }
                if applied
                    .events
                    .iter()
                    .any(|e| e.kind == EventKind::ThreadLinked && e.detail.get("works_on").is_some())
                {
                    self.mark("a Hive thread linked: another keeps the outcome");
                }
                let told = |kind: EventKind| applied.events.iter().any(|e| e.kind == kind);
                match (&envelope.command, &envelope.actor) {
                    (Command::ThreadSteer(_), _) => self.mark("a running turn steered"),
                    (Command::ThreadInterrupt(_), _) if told(EventKind::ThreadInterruptAsked) => {
                        self.mark("a running turn asked to stop")
                    }
                    (Command::ThreadInterrupt(_), _) if told(EventKind::TurnEnded) => {
                        self.mark("a waiting turn dropped")
                    }
                    (Command::ThreadRemove(_), _) => {
                        self.mark("a thread removed with what it held")
                    }
                    (Command::ThreadRespond(_), _) => self.mark("an ask answered in its thread"),
                    (Command::OutcomePropose(_), _) => self.mark("an outcome proposed by Hive"),
                    (Command::OutcomeHandOver(_), _) if told(EventKind::OutcomeHandedOver) => {
                        self.mark("an outcome handed to another keeper")
                    }
                    (Command::ProjectPause(_), Actor::Thread { .. }) => {
                        self.mark("a project paused by its Hive")
                    }
                    (Command::HubThreadBound(_), _) => self.mark("a thread put on an account"),
                    (Command::HubRunStarted(_), _) => self.mark("a routine's run started"),
                    (_, Actor::Routine { .. })
                        if matches!(applied.output, Output::Skipped { .. }) =>
                    {
                        self.mark("a test run changed nothing")
                    }
                    (_, Actor::Routine { .. }) => self.mark("a routine's run acted"),
                    _ => {}
                }
                match &applied.output {
                    Output::AnswerNotUsed {
                        asked_again: false, ..
                    } => self.mark("an answer not used: altered, a no, or used before"),
                    Output::Queued { waits_for, .. } => {
                        self.mark("a wait in the queue");
                        match waits_for {
                            // At its limit the thread waits for room in its
                            // role. Otherwise it waits because none of the
                            // places it is offered is one its role may use.
                            Capacity::Role { role } => {
                                let full = after.roles.get(role).is_some_and(|r| {
                                    r.at_once
                                        .is_some_and(|most| after.running_in(role) >= most as usize)
                                });
                                self.mark(if full {
                                    "a wait for a role's limit"
                                } else {
                                    "a wait for a place the thread's role may use"
                                })
                            }
                            // A turn a paired node began, kept out there
                            // and let in elsewhere, waits on its model
                            // while it is up: no model is down for it.
                            Capacity::Model { model } if !after.up(model) => {
                                self.mark("a wait for a model that is not up")
                            }
                            _ => {}
                        }
                    }
                    Output::Blocked { .. } => {
                        self.mark("a turn not taken: an ask of its own blocks the thread")
                    }
                    _ => {}
                }
                if let Command::ProjectSetGates(set) = &envelope.command {
                    if set
                        .gates
                        .iter()
                        .any(|gate| matches!(gate.decides, Decides::Role { .. }))
                    {
                        self.mark("a gate handed to a role that may decide it");
                    }
                }
                &applied.events
            }
            Did::Sent(envelope, Err(rejected)) => {
                self.commands.entry(envelope.command.name()).or_default().1 += 1;
                match rejected {
                    Rejected::ProjectHeld { .. } => {
                        self.mark("a claim refused: the project is held")
                    }
                    Rejected::Expect { .. } => self.mark("a command refused: a row had moved on"),
                    Rejected::Full { .. } => self.mark("a helper refused: no room for it"),
                    Rejected::NotAllowed { .. }
                        if matches!(envelope.command, Command::RuleUsed(_)) =>
                    {
                        self.mark("a use refused: the rule does not hold for the thread")
                    }
                    Rejected::RoleMayNot { .. } => match &envelope.command {
                        Command::ItemClaim(_) | Command::ItemRenew(_) | Command::ItemFile(_) => {
                            if rejected.to_string().contains("is for the role") {
                                self.mark("a claim refused: the item is for another role");
                            } else {
                                self.mark(
                                    "a claim refused: the thread's role does not pick the item up",
                                );
                            }
                        }
                        Command::AskRaise(_) => {
                            self.mark("a draft refused: the thread's role does not draft outward")
                        }
                        Command::ThreadPinPlace(_) => {
                            self.mark("a place refused: the thread's role may not use it")
                        }
                        Command::ThreadCreate(_) => {
                            self.mark("a thread refused: its role may do more than its starter's")
                        }
                        Command::HubHelperWanted(_) => {
                            self.mark("a helper refused: its role may do more than its parent's")
                        }
                        Command::ProjectSetGates(_) => {
                            self.mark("a gate refused to a role that may not decide it")
                        }
                        _ => {}
                    },
                    Rejected::Conflict { .. }
                        if matches!(envelope.command, Command::ThreadSteer(_)) =>
                    {
                        self.mark("a steer refused: no turn runs")
                    }
                    Rejected::NotAllowed { .. }
                        if matches!(envelope.actor, Actor::Routine { .. }) =>
                    {
                        self.mark("a routine refused what a run may not do")
                    }
                    Rejected::Conflict { .. }
                        if matches!(envelope.command, Command::HubRunStarted(_)) =>
                    {
                        self.mark("a run refused: one going, or within a minute of the last")
                    }
                    Rejected::NotAllowed { .. }
                        if matches!(envelope.command, Command::HubRunStarted(_)) =>
                    {
                        self.mark("a run refused: set off by what a run did")
                    }
                    Rejected::Conflict { .. } => {
                        if let Command::RoleUpdate(update) = &envelope.command {
                            if update.may_decide.is_some()
                                || update.clear.contains(&RoleField::MayDecide)
                            {
                                self.mark("a role kept a right a project relies on");
                            }
                        }
                    }
                    _ => {}
                }
                &[]
            }
            Did::Ticked(events) => {
                let now = after.now;
                let held = after
                    .wakes
                    .values()
                    .filter(|w| {
                        w.state == WakeState::Pending && w.due_at.is_some_and(|due| due <= now)
                    })
                    .count();
                for _ in 0..held {
                    self.mark("a due wake held back by its project");
                }
                events
            }
            Did::Again(..) => {
                self.mark("a command sent a second time");
                &[]
            }
            Did::Reused(..) => {
                self.mark("an id used for another command");
                &[]
            }
            Did::Waited => &[],
        };
        for event in events {
            *self.events.entry(event.kind.as_str()).or_default() += 1;
            let detail = &event.detail;
            let what = match event.kind {
                EventKind::ItemClaimed if !detail["took_over_from"].is_null() => {
                    Some("a claim taken over after its lease lapsed")
                }
                EventKind::ItemReopened if detail["why"] == "the thing has a new version" => {
                    Some("an item reopened by a new version of its thing")
                }
                EventKind::RuleUsed if detail["inside_gap"] == true => {
                    Some("an approval used inside its gap, with a reason")
                }
                EventKind::ItemClosed => match detail["proof"]["what"]["kind"].as_str() {
                    Some("check") => Some("an item closed by a check"),
                    Some("event") => Some("an item closed by an event"),
                    Some("answer") => Some("an item closed by an answer"),
                    Some("manual") => Some("an item closed by hand"),
                    _ => None,
                },
                EventKind::ItemFiled if detail["how"] == "queued" => {
                    Some("an item filed behind another on the same thing")
                }
                EventKind::TurnStarted
                    if after
                        .threads
                        .get(&event.row.id.parse::<ThreadId>().expect("a thread's id"))
                        .and_then(|t| t.role.as_ref())
                        .and_then(|r| after.roles.get(r))
                        .is_some_and(|r| {
                            !r.may_use.places.is_empty()
                                && (!detail["model"].is_string()
                                    || detail["model"].as_str() == r.model.as_deref())
                        }) =>
                {
                    Some("a turn started where the thread's role may run")
                }
                EventKind::ItemClaimed
                    if after
                        .items
                        .get(&event.row.id.parse::<ItemId>().expect("an item's id"))
                        .is_some_and(|item| {
                            matches!(item.holder, Holder::Agent { role: Some(_) })
                        }) =>
                {
                    Some("an item held for a role claimed by a thread of that role")
                }
                EventKind::AskRaised
                    if after
                        .asks
                        .get(&event.row.id.parse::<AskId>().expect("an ask's id"))
                        .is_some_and(|ask| {
                            matches!(ask.raised.by, Actor::Thread { .. })
                                && ask
                                    .parts
                                    .iter()
                                    .any(|part| matches!(part.spec, PartSpec::Draft { .. }))
                        }) =>
                {
                    Some("a draft raised by a thread whose role drafts outward")
                }
                EventKind::TurnStarted
                    if after
                        .threads
                        .get(&event.row.id.parse::<ThreadId>().expect("a thread's id"))
                        .and_then(|t| t.role.as_ref())
                        .and_then(|r| after.roles.get(r))
                        .is_some_and(|r| {
                            detail["model"].is_string()
                                && detail["model"].as_str() != r.model.as_deref()
                        }) =>
                {
                    Some("a turn on a fallback, its model not being up")
                }
                _ => None,
            };
            if let Some(what) = what {
                self.mark(what);
            }
        }
    }

    fn add(&mut self, other: Tally) {
        self.steps += other.steps;
        for (name, (accepted, refused)) in other.commands {
            let mine = self.commands.entry(name).or_default();
            mine.0 += accepted;
            mine.1 += refused;
        }
        for (name, count) in other.events {
            *self.events.entry(name).or_default() += count;
        }
        for (name, count) in other.notable {
            *self.notable.entry(name).or_default() += count;
        }
    }
}

// --------------------------------------------------------------- the checks

fn same(before: &Snap, after: &Snap, why: &str) {
    assert_eq!(before.rev, after.rev, "{why}, yet the revision moved");
    for (key, row) in &after.all {
        assert_eq!(before.all.get(key), Some(row), "{why}, yet {key:?} changed");
    }
    for key in before.all.keys() {
        assert!(after.all.contains_key(key), "{why}, yet {key:?} is gone");
    }
}

/// A refused command changes nothing, and a failed `expect` returns the
/// current rows.
fn refusals_change_nothing(before: &Snap, after: &Snap, did: &Did) {
    match did {
        Did::Waited => same(before, after, "nothing was sent"),
        Did::Sent(envelope, result) => {
            let name = envelope.command.name();
            let moved = envelope.expect.iter().any(|expect| {
                let rev = before
                    .all
                    .get(&expect.row)
                    .map(|row| row.rev())
                    .unwrap_or(Revision::ZERO);
                rev != expect.rev
            });
            match result {
                Ok(applied) => {
                    assert!(
                        !applied.replayed,
                        "`{name}` was new, yet it came back as a replay"
                    );
                    assert!(
                        !moved,
                        "`{name}` was applied though a row it expected had moved on"
                    );
                }
                Err(rejected) => {
                    assert!(
                        !matches!(rejected, Rejected::Failed { .. }),
                        "the store failed on `{name}`: {rejected}"
                    );
                    same(before, after, &format!("`{name}` was refused ({rejected})"));
                    match rejected {
                        Rejected::Expect { current } => {
                            assert!(moved, "`{name}` was refused for a row that had not moved");
                            for row in current {
                                let now = after.all.get(&row.row);
                                assert_eq!(
                                    row.now.as_ref(),
                                    now,
                                    "the row returned is not the current one"
                                );
                                assert_eq!(row.rev, now.map(|r| r.rev()).unwrap_or(Revision::ZERO));
                            }
                        }
                        _ => assert!(
                            !moved,
                            "`{name}` was judged though a row it expected had moved on"
                        ),
                    }
                }
            }
        }
        _ => {}
    }
}

/// Invariant 4: a command applied twice with the same id changes the
/// record once, and returns its first result.
fn twice_is_once(before: &Snap, after: &Snap, did: &Did) {
    match did {
        Did::Again(first, result) => {
            let again = match result {
                Ok(again) => again,
                Err(rejected) => panic!("a command sent a second time was refused: {rejected}"),
            };
            assert!(again.replayed);
            assert_eq!(again.revision, first.revision);
            assert_eq!(again.output, first.output);
            assert_eq!(again.events, first.events);
            same(before, after, "a command was sent a second time");
        }
        Did::Reused(result) => {
            assert!(
                matches!(result, Err(Rejected::IdReused { .. })),
                "an id was used for two commands: {result:?}"
            );
            same(before, after, "an id was used for another command");
        }
        _ => {}
    }
}

/// Invariant 5, first half: revisions are dense and strictly increasing,
/// and every row carries the revision that last changed it.
fn revisions(before: &Snap, after: &Snap, did: &Did) {
    let events = match did {
        Did::Sent(_, Ok(applied)) => {
            assert_eq!(applied.revision, after.rev);
            Some(&applied.events)
        }
        Did::Ticked(events) => Some(events),
        _ => None,
    };
    if let Some(events) = events {
        let step = u64::from(!events.is_empty());
        assert_eq!(
            after.rev.0,
            before.rev.0 + step,
            "a change takes exactly one revision, and no change takes none"
        );
        for event in events {
            assert_eq!(event.rev, after.rev);
        }
    }
    for (key, row) in &after.all {
        assert!(
            row.rev() <= after.rev,
            "{key:?} is at revision {}, ahead of the record at {}",
            row.rev(),
            after.rev
        );
        if before.all.get(key) != Some(row) {
            assert_eq!(
                row.rev(),
                after.rev,
                "{key:?} changed without carrying the revision that changed it"
            );
        }
    }
}

/// Invariant 5, over a whole history: every revision from one to the last
/// is there, in order.
fn history_is_dense(store: &SqliteStore) {
    let events = store
        .events_since(Revision::ZERO)
        .expect("the history reads");
    let mut last = Revision::ZERO;
    for (n, event) in events.iter().enumerate() {
        assert_eq!(
            event.seq,
            n as u64 + 1,
            "an event is missing from the history"
        );
        assert!(
            event.rev == last || event.rev == last.next(),
            "revision {} follows {}",
            event.rev,
            last
        );
        last = event.rev;
    }
    assert_eq!(last, store.revision());
}

/// Invariant 1: an item has exactly one holder. A thread has a claim on
/// an item only while the item is held for agents, and an item that is
/// owed is held for a role only while the role is there.
fn one_holder(after: &Snap) {
    for (id, item) in &after.items {
        match (&item.holder, &item.claim) {
            (Holder::Agent { role }, _) => {
                if let (Some(role), true) = (role, item.state.owed()) {
                    assert!(
                        after.roles.contains_key(role),
                        "{id} is held for a role that is gone"
                    );
                }
            }
            (holder, Some(claim)) => {
                panic!(
                    "{id} is claimed by {} and held by {}",
                    claim.thread,
                    holder.kind()
                )
            }
            (Holder::Member { member }, None) => {
                assert!(
                    after.members.contains(member),
                    "{id} is held by a member who is not there"
                )
            }
            _ => {}
        }
        if item.state != ItemState::Open {
            assert!(
                item.claim.is_none(),
                "{id} is {} and still claimed",
                item.state.as_str()
            );
        }
    }
}

/// Invariant 2: a closed item has a proof, and an outcome marked done has
/// nothing still owed under it, at any depth.
fn proofs_and_done_outcomes(after: &Snap) {
    for (id, item) in &after.items {
        assert_eq!(
            item.proof.is_some(),
            item.state == ItemState::Closed,
            "{id} is {} with proof {:?}",
            item.state.as_str(),
            item.proof
        );
        if item.state.owed() {
            for outcome in after.chain(item.outcome.as_ref()) {
                assert!(
                    after.outcomes[&outcome].state != OutcomeState::Done,
                    "{outcome} is done while {id} under it is still owed"
                );
            }
        }
    }
}

/// Invariant 3: a claim is held by at most one thread, and a lapsed lease
/// is never renewed. Until the hub's tick takes a lapsed claim, its thread
/// (or a helper of it) may still close the item by hand; after the tick it
/// claims the item again first.
fn leases(lab: &Lab, before: &Snap, after: &Snap, did: &Did) {
    let now = after.now;
    for (id, item) in &after.items {
        let was = before.items.get(id).and_then(|i| i.claim.as_ref());
        if let (Some(was), Some(is)) = (was, &item.claim) {
            if was.thread != is.thread {
                assert!(
                    was.lease_until <= now,
                    "{} took {id} from {} while its lease still ran",
                    is.thread,
                    was.thread
                );
            }
        }
    }
    if let Did::Sent(envelope, Ok(_)) = did {
        let live = |item: &ItemId, thread: &ThreadId| {
            before
                .items
                .get(item)
                .and_then(|i| i.claim.as_ref())
                .is_some_and(|c| &c.thread == thread && c.lease_until > now)
        };
        match (&envelope.command, &envelope.actor) {
            (Command::ItemRenew(renew), actor) => assert!(
                renew
                    .thread
                    .as_ref()
                    .or(match actor {
                        Actor::Thread { thread } => Some(thread),
                        _ => None,
                    })
                    .is_some_and(|thread| live(&renew.item, thread)),
                "a lapsed lease on {} was renewed",
                renew.item
            ),
            // By hand, a thread closes only an item whose claim is its own
            // or its parent's (a lapsed lease the hub's tick has not taken
            // yet is still its own), or one held for agents or no one in
            // the project it is the Hive of.
            (Command::ItemClose(close), Actor::Thread { thread })
                if matches!(close.proof, ProofOf::Manual { .. }) =>
            {
                let item = before.items.get(&close.item);
                let holds = item
                    .and_then(|i| i.claim.as_ref())
                    .is_some_and(|c| &c.thread == thread || helps_in(before, thread, &c.thread));
                let hive = item.is_some_and(|i| {
                    matches!(i.holder, Holder::None | Holder::Agent { .. })
                        && i.project.as_ref().is_some_and(|p| hive_of(before, thread, p))
                });
                assert!(
                    holds || hive,
                    "{thread} closed {} by hand, neither holding its claim, helping its holder, nor its project's Hive",
                    close.item
                )
            }
            _ => {}
        }
    }
    // The hub reopens what lapsed, so after a tick no lapsed claim is left.
    if let Did::Ticked(_) = did {
        for (id, item) in &after.items {
            if let Some(claim) = &item.claim {
                assert!(
                    claim.lease_until > now,
                    "{id} kept a lapsed claim through a tick"
                );
            }
        }
    }
    for (id, item) in &after.items {
        let status = lab.w.store.item_status(id, now).expect("the store reads");
        if item.state != ItemState::Open {
            assert_eq!(
                status,
                None,
                "{id} is {} and has a status",
                item.state.as_str()
            );
            continue;
        }
        let status = status.unwrap_or_else(|| panic!("{id} is open and has no status"));
        let live = item.claim.as_ref().is_some_and(|c| c.lease_until > now);
        if status.status == Status::Moving {
            assert!(live, "{id} shows as moving on a lapsed lease");
        }
        // Held for an agent, waiting on nothing, and no thread has it.
        let unclaimed = matches!(item.holder, Holder::Agent { .. })
            && item.claim.is_none()
            && item.open_waits().count() == 0;
        if matches!(item.holder, Holder::None) || (item.claim.is_some() && !live) || unclaimed {
            assert_eq!(
                status.status,
                Status::Stuck,
                "{id} has nobody working on it and is not stuck"
            );
        }
    }
}

/// Whether a thread helps another, directly or through helpers.
fn helps_in(snap: &Snap, helper: &ThreadId, parent: &ThreadId) -> bool {
    let mut at = helper.clone();
    for _ in 0..8 {
        match snap.threads.get(&at).and_then(|t| t.parent.as_ref()) {
            Some(up) if up.parent_as == ParentAs::Helper => {
                if up.thread == *parent {
                    return true;
                }
                at = up.thread.clone();
            }
            _ => return false,
        }
    }
    false
}

/// Whether a thread is the Hive of a project.
fn hive_of(snap: &Snap, thread: &ThreadId, project: &ProjectId) -> bool {
    snap.threads.get(thread).is_some_and(|t| {
        t.project.as_ref() == Some(project)
            && t.role.as_ref().and_then(|r| snap.roles.get(r)).is_some_and(|r| {
                r.project_role == Some(ProjectRole::Hive)
                    && matches!(&r.scope, Scope::Project { project: of } if of == project)
            })
    })
}

/// The threads a step let in over room: turns their nodes began by
/// themselves (`hub.turn_begun`), started though their role or place was
/// at its limit.
fn let_in_over_room(did: &Did) -> BTreeSet<String> {
    let events: &[Event] = match did {
        Did::Sent(_, Ok(applied)) => &applied.events,
        Did::Ticked(events) => events,
        _ => &[],
    };
    events
        .iter()
        .filter(|e| e.kind == EventKind::TurnStarted && e.detail["over_room"] == true)
        .map(|e| e.row.id.clone())
        .collect()
}

/// Invariant 6: nothing is admitted beyond a limit. A count may sit above
/// a limit only because the limit was lowered under it, or because a turn a
/// node began by itself was let in over room (`hub.turn_begun`, which only
/// a turn its node already runs is); then it rises by no other start, and
/// nothing else is let in until the count is under the limit again.
fn limits(before: &Snap, after: &Snap, did: &Did) {
    let over = let_in_over_room(did);
    if let Did::Sent(envelope, _) = did {
        assert!(
            over.is_empty() || matches!(envelope.command, Command::HubTurnBegun(_)),
            "only a turn its node began is let in over room: {:?}",
            envelope.command
        );
        assert!(over.len() <= 1, "one turn its node began lets in one thread: {over:?}");
    } else {
        assert!(over.is_empty(), "the queue lets nothing in over room: {over:?}");
    }
    let started = |t: &(&ThreadId, &Thread)| t.1.state == ThreadState::Running && before.threads.get(t.0).is_none_or(|was| was.state != ThreadState::Running);
    for (id, place) in &after.places {
        let over_here = after.threads.iter().filter(|(t, row)| over.contains(&t.to_string()) && row.place.as_ref() == Some(id)).count();
        let running = after.running_at(id) - over_here;
        assert!(
            running <= (place.at_once as usize).max(before.running_at(id)),
            "{} runs {running} at once; its limit is {}",
            place.name,
            place.at_once
        );
        let plain_start = after.threads.iter().filter(started).any(|(t, row)| row.place.as_ref() == Some(id) && !over.contains(&t.to_string()));
        assert!(
            !plain_start || running <= place.at_once as usize,
            "{} let a turn in while it runs {running}, at or over its limit of {}",
            place.name,
            place.at_once
        );
    }
    for (id, role) in &after.roles {
        if let Some(limit) = role.at_once {
            let over_here = after.threads.iter().filter(|(t, row)| over.contains(&t.to_string()) && row.role.as_ref() == Some(id)).count();
            let running = after.running_in(id) - over_here;
            assert!(
                running <= (limit as usize).max(before.running_in(id)),
                "{} runs {running} threads at once; its limit is {limit}",
                role.name
            );
            // A member talking with Hive takes none of its room, so is let
            // in whatever its count.
            if role.project_role != Some(ProjectRole::Hive) {
                let plain_start = after.threads.iter().filter(started).any(|(t, row)| row.role.as_ref() == Some(id) && !over.contains(&t.to_string()));
                assert!(
                    !plain_start || running <= limit as usize,
                    "{} let a turn in while it runs {running}, at or over its limit of {limit}",
                    role.name
                );
            }
        }
    }
    for (id, resource) in &after.resources {
        let holders: BTreeSet<String> = resource.holders.iter().map(|h| h.by.key()).collect();
        assert_eq!(
            holders.len(),
            resource.holders.len(),
            "{} is held twice by one",
            resource.name
        );
        let was = before.resources.get(id).map_or(0, |r| r.holders.len());
        assert!(
            resource.holders.len() <= (resource.at_once as usize).max(was),
            "{} is held by {}; its limit is {}",
            resource.name,
            resource.holders.len(),
            resource.at_once
        );
    }
}

/// Invariant 7: the queue's order is a function of the rows. Whatever
/// order the rows are read in, the order they are admitted in is the same.
/// A running thread at no place whose work is sealed runs in a cloud
/// sandbox of its own that the hub said it placed the turn in, wholly on
/// one wall: never on the hub's own machine, whose node names no
/// compartment, nor across a wall (#12793 L1).
fn no_place_sealed_only_in_its_sandbox(after: &Snap) {
    for thread in after.threads.values() {
        if thread.state != ThreadState::Running || thread.place.is_some() {
            continue;
        }
        let Ok(reaching) = reaching_of(thread, after);
        if !reaching.sealed() {
            continue;
        }
        assert!(
            thread.turn_in_sandbox && thread.node.is_none() && wall_of(&reaching) != Wall::Straddle,
            "{} runs at no place, sealed, outside a cloud sandbox of its own wholly on one wall (in sandbox: {}, node: {:?}, wall: {:?})",
            thread.id,
            thread.turn_in_sandbox,
            thread.node,
            wall_of(&reaching)
        );
    }
}

/// A thread lives on a machine (`node`) or in a cloud sandbox of its own
/// (`sandbox_provider`), never both: a turn on a machine, or at a place,
/// ends its sandbox binding (`turn_started`, `run_begun`).
fn a_thread_lives_on_a_machine_or_in_a_sandbox_never_both(after: &Snap) {
    for thread in after.threads.values() {
        assert!(
            thread.node.is_none() || thread.sandbox_provider.is_none(),
            "{} lives both on {:?} and in a sandbox of {:?}",
            thread.id,
            thread.node,
            thread.sandbox_provider
        );
    }
}

fn queue_order(lab: &Lab, after: &Snap) {
    let ordered = lab.w.store.queue_order().expect("the store reads");
    let mut rows = after.queue.clone();
    assert_eq!(order_queue(rows.clone()), ordered);
    rows.reverse();
    assert_eq!(order_queue(rows.clone()), ordered);
    if rows.len() > 2 {
        let half = rows.len() / 2;
        rows.rotate_left(half);
        rows.swap(0, 1);
        assert_eq!(order_queue(rows), ordered);
    }
    // Whoever waits is in the queue once.
    let who: BTreeSet<String> = ordered.iter().map(|e| e.who.key()).collect();
    assert_eq!(who.len(), ordered.len());
}

/// Whether an outcome is one of `within`, or a part of one.
fn under(after: &Snap, outcome: Option<&OutcomeId>, within: &[OutcomeId]) -> bool {
    let mut next = outcome;
    while let Some(id) = next {
        if within.contains(id) {
            return true;
        }
        next = after.outcomes.get(id).and_then(|row| row.parent.as_ref());
    }
    false
}

/// Whether `other` may do no more than `own`: it picks up no more, decides
/// no more, uses no more, and drafts outward only if `own` does.
fn does_no_more(after: &Snap, own: Option<&Role>, other: Option<&Role>) -> bool {
    if let (Some(own), Some(other)) = (own, other) {
        if own.id == other.id {
            return true;
        }
    }
    let picks = |role: Option<&Role>| role.map(|r| r.picks_up.clone()).unwrap_or_default();
    let places = |role: Option<&Role>| role.map(|r| r.may_use.places.clone()).unwrap_or_default();
    let (mine, theirs) = (picks(own), picks(other));
    let in_scope = match own.map(|r| &r.scope) {
        Some(Scope::Project { .. }) => other.map(|r| &r.scope) == own.map(|r| &r.scope),
        _ => true,
    };
    let outcomes = mine.outcomes.is_empty()
        || (!theirs.outcomes.is_empty()
            && theirs
                .outcomes
                .iter()
                .all(|outcome| under(after, Some(outcome), &mine.outcomes)));
    let closes = mine.closes_on.is_empty()
        || (!theirs.closes_on.is_empty()
            && theirs
                .closes_on
                .iter()
                .all(|kind| mine.closes_on.contains(kind)));
    let decides = other.is_none_or(|r| {
        r.may_decide
            .iter()
            .all(|gate| own.is_some_and(|o| o.may_decide.contains(gate)))
    });
    let (here, there) = (places(own), places(other));
    let uses = here.is_empty() || (!there.is_empty() && there.iter().all(|p| here.contains(p)));
    let drafts = !other.is_some_and(|r| r.drafts_outward) || own.is_some_and(|r| r.drafts_outward);
    in_scope && outcomes && closes && decides && uses && drafts
}

/// Not one of the twelve, but what the record says of roles: a role's
/// fields are enforced by the hub. A thread claims, and keeps by renewing,
/// only an item that is for its role or for none and is within what its
/// role picks up, and raises a draft only if its role drafts outward.
///
/// Only a claim taken or renewed in this step is weighed: one whose thread,
/// epoch or lease changed, or that the step said it claimed or renewed (a
/// renewal that leaves the lease where it was). The hub's own bookkeeping
/// on a claim (its last activity, a nudge, the check-ins it stayed
/// stalled) is neither, so a claim its role no longer picks up runs to its
/// lease and no further.
fn a_thread_does_only_what_its_role_may(before: &Snap, after: &Snap, did: &Did) {
    let role_of = |thread: &ThreadId| {
        after
            .threads
            .get(thread)
            .and_then(|t| t.role.as_ref())
            .and_then(|r| after.roles.get(r))
    };
    // A command sent again is answered from its first result and changes
    // nothing: what it said it did was weighed when it was first sent.
    let events: &[Event] = match did {
        Did::Ticked(events) => events,
        Did::Sent(_, Ok(applied)) => &applied.events,
        _ => &[],
    };
    let claimed_now = |id: &ItemId| {
        events.iter().any(|e| {
            matches!(e.kind, EventKind::ItemClaimed | EventKind::ItemRenewed)
                && e.row.id == id.as_str()
        })
    };
    for (id, item) in &after.items {
        let Some(claim) = &item.claim else { continue };
        let was = before.items.get(id).and_then(|i| i.claim.as_ref());
        let same = was.is_some_and(|was| {
            (&was.thread, was.epoch, was.lease_until)
                == (&claim.thread, claim.epoch, claim.lease_until)
        });
        if same && !claimed_now(id) {
            continue;
        }
        let by = &claim.thread;
        if let Holder::Agent { role: Some(wanted) } = &item.holder {
            assert_eq!(
                after.threads.get(by).and_then(|t| t.role.as_ref()),
                Some(wanted),
                "{by} claimed or renewed {id}, which is for another role"
            );
        }
        let Some(role) = role_of(by) else { continue };
        if let Scope::Project { project } = &role.scope {
            assert_eq!(
                item.project.as_ref(),
                Some(project),
                "{by} claimed or renewed {id}, outside its role's project"
            );
        }
        assert!(
            role.picks_up.closes_on.is_empty()
                || role.picks_up.closes_on.contains(&item.closes_on.kind()),
            "{by} claimed or renewed {id}; its role does not pick up what closes on {:?}",
            item.closes_on.kind()
        );
        assert!(
            role.picks_up.outcomes.is_empty()
                || under(after, item.outcome.as_ref(), &role.picks_up.outcomes),
            "{by} claimed or renewed {id}; its role does not work in that outcome"
        );
    }
    for (id, ask) in &after.asks {
        if before.asks.contains_key(id) {
            continue;
        }
        let Actor::Thread { thread } = &ask.raised.by else {
            continue;
        };
        let drafts = ask
            .parts
            .iter()
            .any(|part| matches!(part.spec, PartSpec::Draft { .. }));
        assert!(
            !drafts || role_of(thread).is_some_and(|role| role.drafts_outward),
            "{thread} raised a draft in {id}; its role does not draft outward"
        );
    }
    // A thread starts another only in its own project, and only in a role
    // that may do no more than its own, unless it is that project's Hive.
    // The member's own threads are in no role outside a project, and with
    // Hive in one.
    for (id, thread) in &after.threads {
        if before.threads.contains_key(id) {
            continue;
        }
        if let ThreadOrigin::Member { .. } = &thread.origin {
            let role = thread.role.as_ref().and_then(|r| after.roles.get(r));
            match &thread.project {
                None => assert!(role.is_none(), "{id} is the member's and has a role"),
                Some(_) => assert!(
                    role.is_some_and(|role| role.project_role == Some(ProjectRole::Hive)),
                    "{id} is the member's and is not with Hive"
                ),
            }
            continue;
        }
        let ThreadOrigin::Thread { thread: by } = &thread.origin else {
            continue;
        };
        // A starter removed since is not there to compare with.
        let Some(starter) = after.threads.get(by) else {
            continue;
        };
        assert_eq!(
            starter.project, thread.project,
            "{by} started {id} in another project"
        );
        let hive = thread
            .project
            .as_ref()
            .and_then(|project| after.projects.get(project))
            .is_some_and(|project| {
                role_of(by).is_some_and(|role| {
                    role.project_role == Some(ProjectRole::Hive)
                        && role.scope
                            == Scope::Project {
                                project: project.id.clone(),
                            }
                })
            });
        let other = thread.role.as_ref().and_then(|r| after.roles.get(r));
        assert!(
            hive || does_no_more(after, role_of(by), other),
            "{by} started {id} in a role that may do more than its own"
        );
    }
    // A running thread says since when it runs its turn: kept from the step
    // it started running, set no later than now; no other thread says it.
    for (id, thread) in &after.threads {
        let was = before.threads.get(id).filter(|t| t.state == ThreadState::Running);
        match (thread.state == ThreadState::Running, thread.running_since, was) {
            (false, since, _) => assert_eq!(since, None, "{id} is {:?} and says it runs since {since:?}", thread.state),
            (true, None, _) => panic!("{id} runs and says since when nowhere"),
            // (A turn that ended and another that started in the step: from the step.)
            (true, Some(since), Some(was)) => assert!(
                Some(since) == was.running_since || (since >= before.now && since <= after.now),
                "{id} ran on, and its start moved to {since}"
            ),
            (true, Some(since), None) => assert!(since <= after.now && since >= before.now, "{id} started running at {since}, outside the step"),
        }
    }
    // A thread starts a turn, and is pinned, only where its role may be.
    for (id, thread) in &after.threads {
        let Some(places) = role_of(id)
            .map(|role| &role.may_use.places)
            .filter(|places| !places.is_empty())
        else {
            continue;
        };
        let was = before.threads.get(id);
        if thread.state == ThreadState::Running
            && was.map(|t| t.state) != Some(ThreadState::Running)
        {
            assert!(
                thread
                    .place
                    .as_ref()
                    .is_some_and(|place| places.contains(place)),
                "{id} started a turn at {:?}; its role may not use that place",
                thread.place
            );
        }
        if thread.pinned_place != was.and_then(|t| t.pinned_place.clone()) {
            assert!(
                thread
                    .pinned_place
                    .as_ref()
                    .is_none_or(|place| places.contains(place)),
                "{id} was pinned to {:?}; its role may not use that place",
                thread.pinned_place
            );
        }
    }
    // A gate is with a role only if the role may decide it, and the role
    // is the workspace's or that project's.
    for project in after.projects.values() {
        for gate in &project.settings.gates {
            let Decides::Role { role } = &gate.decides else {
                continue;
            };
            let Some(role) = after.roles.get(role) else {
                panic!(
                    "{} hands `{}` to a role that is gone",
                    project.name, gate.name
                );
            };
            let here = Scope::Project {
                project: project.id.clone(),
            };
            assert!(
                role.scope == Scope::Workspace || role.scope == here,
                "{} hands `{}` to {}, another project's role",
                project.name,
                gate.name,
                role.name
            );
            assert!(
                role.may_decide.contains(&gate.name),
                "{} hands `{}` to {}, which may not decide it",
                project.name,
                gate.name,
                role.name
            );
        }
    }
}

/// A model's debounce (`off_since`) is kept only while it is off: up,
/// limited, down or signed out, it has none.
fn off_since_only_while_off(after: &Snap) {
    for (name, model) in &after.models {
        assert!(
            model.off_since.is_none() || model.state == ModelState::Off,
            "{name} has an off_since while {:?}",
            model.state
        );
    }
}

/// Not one of the twelve, but what the record says of asks and models: a
/// thread takes no turn while an open ask of its own blocks it, and none
/// while neither its model nor a fallback of its role is up.
fn turns_start_only_when_they_may(before: &Snap, after: &Snap) {
    for (id, thread) in &after.threads {
        let was = before.threads.get(id).map(|t| t.state);
        if thread.state != ThreadState::Running || was == Some(ThreadState::Running) {
            continue;
        }
        if let Some(ask) = after.blocks(id) {
            panic!("{id} started a turn while its own ask {} blocks it", ask.id);
        }
        // It runs on its role's model, or else on the first of the role's
        // fallbacks that is up, and its row says which.
        let role = thread.role.as_ref().and_then(|r| after.roles.get(r));
        if let Some(wanted) = role.and_then(|r| r.model.clone()) {
            let runs_on = if after.up(&wanted) {
                Some(wanted.clone())
            } else {
                role.and_then(|r| {
                    r.fallbacks
                        .iter()
                        .find(|f| after.models.contains_key(&f.model) && after.up(&f.model))
                        .map(|f| f.model.clone())
                })
            };
            assert!(
                runs_on.is_some(),
                "{id} started a turn on {wanted}, which is not up, with no fallback that is"
            );
            assert_eq!(
                thread.model, runs_on,
                "{id} started a turn, and its row does not say what it runs on"
            );
        }
    }
}

/// Invariant 8: a paused or stopped project starts nothing that is not
/// kept: no turn, no claim, no wake, no hold on a resource.
fn held_projects_start_nothing(before: &Snap, after: &Snap) {
    for (id, thread) in &after.threads {
        let was = before.threads.get(id).map(|t| t.state);
        if thread.state == ThreadState::Running && was != Some(ThreadState::Running) {
            if let Some(project) = after.held(thread.project.as_ref()) {
                assert!(
                    after.thread_kept(project, thread),
                    "{id} started a turn while {} is held and it is not kept",
                    project.name
                );
            }
        }
    }
    for (id, item) in &after.items {
        let Some(claim) = &item.claim else { continue };
        let was = before.items.get(id).and_then(|i| i.claim.as_ref());
        if was.is_some_and(|was| was.thread == claim.thread) {
            continue;
        }
        if let Some(project) = after.held(item.project.as_ref()) {
            assert!(
                after.item_kept(project, item),
                "{id} was claimed while {} is held and it is not kept",
                project.name
            );
        }
    }
    for (id, wake) in &after.wakes {
        let was = before.wakes.get(id).map(|w| w.state);
        if wake.state != WakeState::Fired || was == Some(WakeState::Fired) {
            continue;
        }
        match &wake.target {
            WakeTarget::Item { item } => {
                let item = &after.items[item];
                if let Some(project) = after.holds_item_wake(item) {
                    panic!("a wake fired on {} while {} is held and keeps it back", item.id, project.name);
                }
            }
            WakeTarget::Thread { thread } => {
                let thread = &after.threads[thread];
                if let Some(project) = after.held(thread.project.as_ref()) {
                    assert!(
                        after.thread_kept(project, thread),
                        "a wake fired on {} while {} is held and it is not kept",
                        thread.id,
                        project.name
                    );
                }
            }
        }
    }
    for (id, resource) in &after.resources {
        for holder in &resource.holders {
            let had = before
                .resources
                .get(id)
                .is_some_and(|r| r.holders.iter().any(|h| h.by == holder.by));
            let Runner::Thread { thread } = &holder.by else {
                continue;
            };
            let thread = &after.threads[thread];
            if had {
                continue;
            }
            if let Some(project) = after.held(thread.project.as_ref()) {
                assert!(
                    after.thread_kept(project, thread),
                    "{} took {} while {} is held and it is not kept",
                    thread.id,
                    resource.name,
                    project.name
                );
            }
        }
    }
}

/// What the hub does on a tick is done: nothing that was due is left
/// waiting, unless its project holds it back, or for an item's wake, that of
/// the thread at work on the item.
fn the_tick_left_nothing_due(after: &Snap, did: &Did) {
    let Did::Ticked(_) = did else { return };
    let now = after.now;
    for (id, wake) in &after.wakes {
        if wake.state != WakeState::Pending || !wake.due_at.is_some_and(|due| due <= now) {
            continue;
        }
        let held_back = match &wake.target {
            WakeTarget::Item { item } => after.holds_item_wake(&after.items[item]).is_some(),
            WakeTarget::Thread { thread } => after.holds_thread(&after.threads[thread]).is_some(),
        };
        assert!(held_back, "{id} was due and did not fire");
    }
    for (id, hold) in &after.holds {
        if let (HoldState::Active, Releases::Time { at }) = (hold.state, &hold.releases) {
            assert!(*at > now, "{id} was to release at {at} and did not");
        }
    }
    for resource in after.resources.values() {
        for holder in &resource.holders {
            assert!(
                !holder.lease_until.is_some_and(|until| until <= now),
                "{} is still held on a lapsed lease",
                resource.name
            );
        }
    }
}

/// Invariant 10: a draft is sent only with the text and recipient that
/// were answered; an answer that acts is used once; and an answer holds
/// only for the version it was given on.
fn answers(lab: &Lab, before: &Snap, after: &Snap, did: &Did) {
    if let Did::Sent(envelope, Ok(applied)) = did {
        if let (Command::HubAnswerUsed(used), Output::AnswerUsed) =
            (&envelope.command, &applied.output)
        {
            let part = before.asks[&used.ask]
                .parts
                .iter()
                .find(|part| part.id == used.part)
                .expect("the part that was used exists");
            let given = part
                .answer
                .as_ref()
                .expect("an answer was acted on that had not been given");
            if part.spec.acts() {
                assert_eq!(given.value, AnswerValue::Yes, "a no was acted on");
                assert!(
                    given.used.is_none(),
                    "an answer that is good once was used twice"
                );
            }
            match &part.spec {
                PartSpec::Draft {
                    recipient, text, ..
                } => {
                    let sent = used.draft.as_ref().expect("a draft was sent");
                    assert_eq!(
                        (&sent.recipient, &sent.text),
                        (recipient, text),
                        "a draft was sent with words or a recipient that were not answered"
                    );
                }
                PartSpec::Spend {
                    vendor,
                    item,
                    amount,
                    currency,
                    ..
                } => {
                    let paid = used.spend.as_ref().expect("a spend was made");
                    assert_eq!(
                        (&paid.vendor, &paid.item, Some(paid.amount), &paid.currency),
                        (vendor, item, *amount, currency),
                        "a spend was made that is not exactly what was answered"
                    );
                }
                _ => {}
            }
            let on = part.on.as_ref().and_then(|on| on.thing.as_ref());
            assert_eq!(
                on.and_then(|thing| before.version_of(thing)),
                given.on.version,
                "an answer given on one version was used on another"
            );
        }
    }
    // Once an answer that acts has been used it stays as it is: it cannot
    // be taken back, replaced or used again.
    for (id, ask) in &before.asks {
        for part in &ask.parts {
            let Some(given) = &part.answer else { continue };
            if !part.spec.acts() || given.used.is_none() {
                continue;
            }
            let now = after.asks[id]
                .parts
                .iter()
                .find(|p| p.id == part.id)
                .and_then(|p| p.answer.as_ref());
            assert_eq!(now, Some(given), "a used answer on {id} changed");
        }
    }
    for ((ask, part), times) in &lab.acted {
        assert!(
            *times <= 1,
            "the answer to `{part}` of {ask} was acted on {times} times"
        );
    }
}

/// Invariant 11: a proof made for one version never closes an item at
/// another, and a closed item does not keep a proof its thing has moved
/// on from.
fn versions(before: &Snap, after: &Snap) {
    for (id, item) in &after.items {
        let (ItemState::Closed, Some(proof)) = (item.state, &item.proof) else {
            continue;
        };
        let just_closed = before
            .items
            .get(id)
            .is_none_or(|was| was.state != ItemState::Closed);
        if just_closed {
            // The proof is what the item closes on. An answer also closes
            // the item its draft names.
            let fits = matches!(
                (&item.closes_on, &proof.what),
                (ClosesOn::Manual, ProofOf::Manual { .. })
                    | (ClosesOn::Check { .. }, ProofOf::Check { .. })
                    | (ClosesOn::Event { .. }, ProofOf::Event { .. })
                    | (_, ProofOf::Answer { .. })
            );
            assert!(
                fits,
                "{id} closes on {:?} and was closed by {:?}",
                item.closes_on, proof.what
            );
        }
        match (&item.closes_on, &proof.what) {
            (
                ClosesOn::Check {
                    name: wanted,
                    version: named,
                },
                ProofOf::Check { name, thing },
            ) => {
                assert_eq!(wanted, name, "{id} was closed by another check");
                let of_thing = thing.as_ref().and_then(|thing| after.version_of(thing));
                if just_closed {
                    let needed = named.clone().or_else(|| of_thing.clone());
                    if needed.is_some() {
                        assert_eq!(
                            proof.version, needed,
                            "{id} needed a proof for {needed:?} and was closed by one for {:?}",
                            proof.version
                        );
                    }
                }
                match (named, &proof.version, &of_thing) {
                    (Some(named), made_for, _) => assert_eq!(
                        made_for.as_ref(),
                        Some(named),
                        "{id} names version {named} and holds a proof for {made_for:?}"
                    ),
                    (None, Some(made_for), Some(now)) => assert_eq!(
                        made_for, now,
                        "{id} stays closed on a proof for {made_for} while its thing is at {now}"
                    ),
                    _ => {}
                }
            }
            (
                _,
                ProofOf::Event {
                    thing: Some(thing), ..
                },
            ) => {
                if let (Some(made_for), Some(now)) = (&proof.version, after.version_of(thing)) {
                    assert_eq!(
                        made_for, &now,
                        "{id} stays closed on an event at {made_for} while its thing is at {now}"
                    );
                }
            }
            _ => {}
        }
    }
}

/// Invariant 11, the other way round: a new version of one thing leaves
/// alone an item that was proved on another. A proof that names its thing
/// speaks for that thing only. Returns how many such items a report passed
/// by, so the histories can be seen to reach the case.
fn a_report_reopens_only_what_was_proved_on_its_thing(
    before: &Snap,
    after: &Snap,
    did: &Did,
) -> u32 {
    let Did::Sent(envelope, Ok(_)) = did else {
        return 0;
    };
    let Command::ThingReport(report) = &envelope.command else {
        return 0;
    };
    let version = after.version_of(&report.thing);
    let moved = before.version_of(&report.thing) != version;
    let mut passed_by = 0;
    for (id, was) in &before.items {
        let (ItemState::Closed, Some(proof)) = (was.state, &was.proof) else {
            continue;
        };
        let of = match &proof.what {
            ProofOf::Check {
                thing: Some(of), ..
            }
            | ProofOf::Event {
                thing: Some(of), ..
            } => of,
            _ => continue,
        };
        if *of == report.thing {
            continue;
        }
        assert_eq!(
            after.items[id].state,
            ItemState::Closed,
            "{id} was proved on {of} and was reopened by a report on {}",
            report.thing
        );
        let about_it = before
            .links
            .iter()
            .any(|link| link.item == *id && link.thing == report.thing);
        if moved && about_it && proof.version.is_some() && proof.version != version {
            passed_by += 1;
        }
    }
    passed_by
}

/// The rows of a snapshot, for `reaching_of`.
impl ReachLookup for Snap {
    type Error = std::convert::Infallible;
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, Self::Error> {
        Ok(self.threads.get(id).cloned())
    }
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, Self::Error> {
        Ok(self.projects.get(id).cloned())
    }
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, Self::Error> {
        Ok(match self.all.get(&RowRef::new(RowKind::Compartment, id.as_str())) {
            Some(AnyRow::Compartment(row)) => Some(row.clone()),
            _ => None,
        })
    }
}

/// The project a thread's work is of (`Reaching::own`), as the record reads
/// a thread's project when it holds it to its own project's items: a
/// helper outside projects started under a project's thread is that
/// project's. None: outside projects.
fn work_project_in(snap: &Snap, thread: &Thread) -> Option<ProjectId> {
    let Ok(reaching) = reaching_of(thread, snap);
    reaching.own.project
}

/// Whether `actor` may change `item` by a thing's report, as the record's
/// `reporter_owns` holds it: a thread owes it, holds its claim or helps
/// the thread that does, is outside projects, or the item is of its own
/// work's project (an item in no project is its owing thread's work's); a
/// routine scoped to a project that project's items; a workspace routine,
/// the member, the hub, someone outside and a sidebar page any item.
fn reporter_owns_in(snap: &Snap, actor: &Actor, item: &Item) -> bool {
    match actor {
        Actor::Thread { thread } => {
            let Some(by) = snap.threads.get(thread) else {
                return false;
            };
            if item.thread.as_ref() == Some(thread) {
                return true;
            }
            if item
                .claim
                .as_ref()
                .is_some_and(|claim| claim.thread == *thread || helps_in(snap, thread, &claim.thread))
            {
                return true;
            }
            let Some(own) = work_project_in(snap, by) else {
                return true;
            };
            let theirs = match (&item.project, &item.thread) {
                (Some(project), _) => Some(project.clone()),
                (None, Some(owner)) => snap.threads.get(owner).and_then(|owner| work_project_in(snap, owner)),
                (None, None) => None,
            };
            theirs.as_ref() == Some(&own)
        }
        Actor::Routine { routine } => match snap.routines.get(routine).map(|r| &r.scope) {
            Some(Scope::Project { project }) => item.project.as_ref() == Some(project),
            Some(Scope::Workspace) => true,
            None => false,
        },
        // A sidebar page as the record's `reporter_owns*` has it (it sends
        // no `thing.*` today).
        Actor::Member { .. } | Actor::Hub | Actor::Outside { .. } | Actor::Page { .. } => true,
    }
}

/// Whether `actor` may wake `target` by a thing's report, as the record's
/// `reporter_owns_thread` holds it: a thread itself, a helper under it or
/// a thread it helps, threads whose work is of its own work's project, or
/// any for a thread outside projects (never from a contact's
/// conversation); a routine scoped to a project that project's threads; a
/// workspace routine, the member, the hub, someone outside and a sidebar
/// page any thread.
fn reporter_owns_thread_in(snap: &Snap, actor: &Actor, target: &Thread) -> bool {
    match actor {
        Actor::Thread { thread } => {
            let Some(by) = snap.threads.get(thread) else {
                return false;
            };
            if by.contact_conversation() {
                return false;
            }
            if *thread == target.id
                || helps_in(snap, thread, &target.id)
                || helps_in(snap, &target.id, thread)
            {
                return true;
            }
            let Some(own) = work_project_in(snap, by) else {
                return true;
            };
            work_project_in(snap, target).as_ref() == Some(&own)
        }
        Actor::Routine { routine } => match snap.routines.get(routine).map(|r| &r.scope) {
            Some(Scope::Project { project }) => work_project_in(snap, target).as_ref() == Some(project),
            Some(Scope::Workspace) => true,
            None => false,
        },
        // A sidebar page as the record's `reporter_owns*` has it (it sends
        // no `thing.*` today).
        Actor::Member { .. } | Actor::Hub | Actor::Outside { .. } | Actor::Page { .. } => true,
    }
}

/// The pending wakes on `target` that an event fires.
fn event_wakes_on<'a>(snap: &'a Snap, target: &'a WakeTarget) -> impl Iterator<Item = &'a Wake> + 'a {
    snap.wakes.values().filter(move |wake| {
        wake.state == WakeState::Pending && wake.event.is_some() && wake.target == *target
    })
}

fn waits_on_event(item: &Item, name: &str) -> bool {
    item.open_waits()
        .any(|wait| matches!(&wait.on, WaitOn::Event { pattern } if pattern == name))
}

/// `itm_01M9P2HPGC5ATWV60FP23B3X3N`: a thing's report (`thing.report`, or
/// a new version by `thing.upsert`) changes only the work its reporter may
/// change. Every item it closes, every check pinned to a version it
/// re-pins, every item wake it fires and every event wait it resolves is
/// of an item the reporter may change (`reporter_owns`), and every thread
/// wake it fires is of a thread the reporter may wake
/// (`reporter_owns_thread`). An item the reporter may not change is never
/// reopened from a pinned check, nor is its Hive told it was sent back,
/// woken or closed.
/// Returns how many items, and how many threads, a report passed over
/// that it would otherwise have changed, so the histories can be seen to
/// reach both cases.
fn a_report_changes_only_what_its_reporter_may(before: &Snap, after: &Snap, did: &Did) -> (u32, u32) {
    let Did::Sent(envelope, Ok(applied)) = did else {
        return (0, 0);
    };
    let actor = &envelope.actor;
    let (event, check, thing) = match &envelope.command {
        Command::ThingReport(report) => (
            report.event.as_deref(),
            report.check.as_ref().filter(|c| c.passed).map(|c| c.name.as_str()),
            Some(&report.thing),
        ),
        Command::ThingUpsert(_) => (None, None, None),
        _ => return (0, 0),
    };
    let owns = |item: &Item| reporter_owns_in(before, actor, item);
    let mut passed_over = 0;
    let mut threads_passed_over = 0;
    for (id, was) in &before.items {
        let Some(now) = after.items.get(id) else {
            continue;
        };
        let pinned = |item: &Item| match &item.closes_on {
            ClosesOn::Check { version, .. } => version.clone(),
            _ => None,
        };
        let closed = was.state != ItemState::Closed && now.state == ItemState::Closed;
        let by_report = now.proof.as_ref().is_some_and(|proof| {
            matches!(
                &proof.what,
                ProofOf::Check { thing: Some(_), .. } | ProofOf::Event { thing: Some(_), .. }
            )
        });
        let repinned = pinned(was).is_some() && pinned(was) != pinned(now);
        let item_target = WakeTarget::Item { item: id.clone() };
        let woke = event_wakes_on(before, &item_target).any(|wake| {
            after.wakes.get(&wake.id).is_some_and(|w| w.state == WakeState::Fired)
        });
        let resolved = event.is_some_and(|name| waits_on_event(was, name) && !waits_on_event(now, name));
        if owns(was) {
            continue;
        }
        assert!(!closed || !by_report, "{id} was closed by the report of {actor:?}, who may not change it");
        assert!(!repinned, "{id}'s pinned check was re-pinned by {actor:?}, who may not change it");
        assert!(!woke, "{id}'s event wake was fired by {actor:?}, who may not change it");
        assert!(!resolved, "{id}'s event wait was resolved by {actor:?}, who may not change it");
        assert!(
            !(was.state == ItemState::Closed && now.state == ItemState::Open && pinned(was).is_some()),
            "{id}'s pinned check was reopened by {actor:?}, who may not change it"
        );
        // What the report itself would tell the item's Hive: sent back by a
        // new version, woken by its event, or closed. (A close of an item
        // the reporter does own may still resolve this one's wait on it,
        // and that is told, rightly, as a wait resolved or ready.)
        let told: Vec<&Event> = applied
            .events
            .iter()
            .filter(|e| {
                e.kind == EventKind::HiveTold
                    && e.row.id == id.as_str()
                    && e.detail["why"].as_str().is_some_and(|why| {
                        ["Sent back: ", "Woken: ", "Closed: "].iter().any(|of| why.starts_with(of))
                    })
            })
            .collect();
        assert!(told.is_empty(), "{id}'s Hive was told by the report of {actor:?}, who may not change it: {told:?}");
        let linked = thing.is_some_and(|thing| {
            before.links.iter().any(|link| link.item == *id && link.thing == *thing)
        });
        let would_close = linked
            && was.state.owed()
            && match &was.closes_on {
                ClosesOn::Event { pattern } => event == Some(pattern.as_str()),
                ClosesOn::Check { name, .. } => check == Some(name.as_str()),
                _ => false,
            };
        let would_wake = event.is_some_and(|name| {
            waits_on_event(was, name)
                || event_wakes_on(before, &item_target).any(|wake| wake.event.as_deref() == Some(name))
        });
        if would_close || would_wake {
            passed_over += 1;
        }
    }
    for (id, wake) in &before.wakes {
        let WakeTarget::Thread { thread } = &wake.target else {
            continue;
        };
        if wake.state != WakeState::Pending || wake.event.is_none() {
            continue;
        }
        let Some(target) = before.threads.get(thread) else {
            continue;
        };
        if reporter_owns_thread_in(before, actor, target) {
            continue;
        }
        let fired = after.wakes.get(id).is_some_and(|w| w.state == WakeState::Fired);
        assert!(!fired, "{id} on {thread} was fired by {actor:?}, who may not wake it");
        if event.is_some() && wake.event.as_deref() == event {
            threads_passed_over += 1;
        }
    }
    (passed_over, threads_passed_over)
}

/// Invariant 12: a standing approval is never used inside its minimum gap
/// without a written reason, and every use is in its log.
fn standing_approvals(lab: &Lab, after: &Snap) {
    for (id, rule) in &after.rules {
        let mut log: Vec<&RuleUse> = after.uses.iter().filter(|u| u.rule == *id).collect();
        log.sort_by_key(|u| u.seq);
        // The action that goes ahead on an `always` is its rule's first
        // use, with no command of its own.
        let by_always =
            rule.standing().is_some() && matches!(rule.origin.said_in, Some(SaidIn::Ask { .. }));
        let accepted = lab.rule_uses.get(id).copied().unwrap_or(0) + u32::from(by_always);
        assert_eq!(
            log.len() as u32,
            accepted,
            "{id} was used {accepted} times; its log has {}",
            log.len()
        );
        assert_eq!(rule.uses, accepted);
        for (n, entry) in log.iter().enumerate() {
            assert_eq!(entry.seq as usize, n + 1, "the log of {id} skips a use");
        }
        let Some(standing) = rule.standing() else {
            continue;
        };
        let group = |entry: &RuleUse| {
            if standing.per_thing {
                entry.thing.clone()
            } else {
                None
            }
        };
        let mut last: HashMap<Option<ThingId>, Millis> = HashMap::new();
        for (n, entry) in log.iter().enumerate() {
            let of = group(entry);
            let inside = match (standing.limits.min_gap, last.get(&of)) {
                (Some(gap), Some(previous)) => entry.at - previous < gap,
                _ => false,
            };
            assert_eq!(
                entry.inside_gap, inside,
                "use {} of {id} is marked wrongly",
                entry.seq
            );
            if inside {
                assert!(
                    entry
                        .reason
                        .as_deref()
                        .is_some_and(|r| !r.trim().is_empty()),
                    "use {} of {id} fell inside its minimum gap without a written reason",
                    entry.seq
                );
            }
            if let Some(most) = &standing.limits.at_most {
                let earlier = log[..n]
                    .iter()
                    .filter(|e| group(e) == of && e.at > entry.at - most.period)
                    .count();
                assert!(
                    earlier < most.count as usize,
                    "use {} of {id} is one more than its limit allows",
                    entry.seq
                );
            }
            if let Some(thing) = &entry.thing {
                assert!(
                    !standing.never.contains(thing),
                    "{id} was used on a thing it never covers"
                );
            }
            // A use is logged by the hub, for a thread the rule holds for.
            // The Lab's threads keep their project and their role.
            match &entry.by {
                Actor::Hub => {}
                // One that lifted an item's gate was judged by the item, as
                // it was made (`Lab::learn_lifts`).
                Actor::Thread { .. } | Actor::Member { .. } if lab.lifts.contains(&(id.clone(), entry.seq)) => {}
                // A use by a thread removed since was checked when it was
                // made.
                Actor::Thread { thread } if !after.threads.contains_key(thread) => {}
                Actor::Thread { thread } => {
                    let thread = after.threads.get(thread);
                    let project = thread.and_then(|t| t.project.as_ref());
                    let role = thread.and_then(|t| t.role.as_ref());
                    assert!(
                        rule.role.as_ref().is_none_or(|only| Some(only) == role),
                        "use {} of {id} is by a thread in another role",
                        entry.seq
                    );
                    assert!(
                        match &rule.scope {
                            Scope::Workspace => true,
                            Scope::Project { project: of } => Some(of) == project,
                        },
                        "use {} of {id} is by a thread of another project",
                        entry.seq
                    );
                }
                other => panic!("use {} of {id} was logged by {other:?}", entry.seq),
            }
            last.insert(of, entry.at);
        }
    }
}

/// The derived values agree with the rows they are derived from.
fn derived_values(lab: &Lab, after: &Snap) {
    let store = &lab.w.store;
    for id in after.outcomes.keys() {
        let counts = store
            .outcome_counts(id, after.now)
            .expect("the store reads");
        let under: Vec<&Item> = after
            .items
            .values()
            .filter(|item| after.chain(item.outcome.as_ref()).contains(id))
            .collect();
        let count = |state: ItemState| under.iter().filter(|i| i.state == state).count() as u32;
        assert_eq!(counts.open, count(ItemState::Open), "open under {id}");
        assert_eq!(counts.later, count(ItemState::Later), "later under {id}");
        assert_eq!(counts.closed, count(ItemState::Closed), "closed under {id}");
        assert_eq!(
            counts.dropped,
            count(ItemState::Dropped),
            "dropped under {id}"
        );
        assert_eq!(
            counts.you + counts.moving + counts.waiting + counts.stuck,
            counts.open,
            "every open item under {id} has one status"
        );
    }
    for id in after.items.keys() {
        let behind = store.behind(id).expect("the store reads");
        let found: BTreeSet<ItemId> = behind.items.iter().cloned().collect();
        assert_eq!(found, after.behind(id), "what waits behind {id}");
        assert_eq!(behind.count as usize, found.len());
    }
    for (id, item) in &after.items {
        let kept = if item.state.owed() {
            after.behind(id).len()
        } else {
            0
        };
        assert_eq!(
            item.behind as usize, kept,
            "the count the hub keeps on {id}"
        );
    }
}

/// An answer a thread gives to an ask raised to Hive comes, as it is given,
/// from the Hive thread it was raised to or from another thread in its
/// project's Hive role: never another project's Hive, nor a thread that is
/// not Hive. It is checked once, in the step that gives it: the same answer
/// later marked used, its thread since removed, is not checked again.
fn hive_answers_are_the_asks_projects(before: &Snap, after: &Snap) {
    for ask in after.asks.values() {
        let Some(hive) = &ask.for_hive else { continue };
        let was = before.asks.get(&ask.id);
        let project = was.map_or(&ask.project, |was| &was.project);
        for part in &ask.parts {
            let Some(answer) = &part.answer else { continue };
            let Some(by) = &answer.hive else { continue };
            let given_before = was
                .and_then(|was| was.parts.iter().find(|p| p.id == part.id))
                .and_then(|p| p.answer.as_ref())
                .is_some_and(|old| old.hive == answer.hive && old.at == answer.at);
            if given_before || by == hive {
                continue;
            }
            let Some(thread) = before.threads.get(by) else {
                panic!(
                    "{} was answered by {by}, a thread that was not in the record when it answered",
                    ask.id
                );
            };
            let role = thread.role.as_ref().and_then(|r| before.roles.get(r));
            assert!(
                project.is_some()
                    && thread.project == *project
                    && role.is_some_and(|r| r.project_role == Some(ProjectRole::Hive)),
                "{} was raised to {hive} in {project:?} and answered by {by}, not a Hive thread of it",
                ask.id
            );
        }
    }
}

/// A removed thread is held by nothing: no claim, open ask, pending wake,
/// queue entry, resource, `seen` row, project or helper names it.
fn nothing_names_a_removed_thread(after: &Snap) {
    let here = |thread: &ThreadId, what: &str| {
        assert!(
            after.threads.contains_key(thread),
            "{what} names {thread}, which is not in the record"
        );
    };
    for item in after.items.values() {
        if let Some(claim) = &item.claim {
            here(&claim.thread, &format!("the claim on {}", item.id));
        }
    }
    for ask in after.asks.values() {
        if let (AskState::Open, Some(thread)) = (&ask.state, &ask.thread) {
            here(thread, &format!("the open ask {}", ask.id));
        }
        // An open ask raised to Hive waits on a live thread: one whose Hive
        // thread was archived or removed was handed on (`reroute_for_hive`),
        // and an archived thread is never raised to.
        if let (AskState::Open, Some(hive)) = (&ask.state, &ask.for_hive) {
            assert!(
                after.threads.get(hive).is_some_and(|row| row.state != ThreadState::Archived),
                "the open ask {} waits on {hive}, which is archived or not in the record",
                ask.id
            );
        }
        // Only Hive asks the member: an ask raised to Hive is answered by
        // a Hive thread of that project alone; a draft, a spend or an ask
        // naming a member is never raised to it.
        if ask.for_hive.is_some() {
            assert!(
                ask.gate.is_none()
                    && ask.to.is_none()
                    && !ask.parts.iter().any(|part| matches!(
                        part.spec,
                        PartSpec::Draft { .. } | PartSpec::Spend { .. }
                    )),
                "{} is the member's and was raised to Hive",
                ask.id
            );
        }
        for part in &ask.parts {
            let Some(answer) = &part.answer else { continue };
            match &ask.for_hive {
                Some(hive) => {
                    // Which Hive thread may answer is checked as it answers
                    // (`hive_answers_are_the_asks_projects`).
                    assert!(
                        answer.by.is_none() && answer.hive.is_some(),
                        "{} was raised to {hive} and answered by someone else",
                        ask.id
                    );
                    assert!(
                        !matches!(part.spec, PartSpec::Draft { .. } | PartSpec::Spend { .. })
                            && !matches!(answer.value, AnswerValue::Always { .. }),
                        "Hive answered a draft, a spend or an always in {}",
                        ask.id
                    );
                }
                None => assert!(
                    answer.by.is_some() && answer.hive.is_none(),
                    "{} is the member's and was answered by Hive",
                    ask.id
                ),
            }
        }
    }
    for wake in after.wakes.values() {
        if let (WakeState::Pending, WakeTarget::Thread { thread }) = (&wake.state, &wake.target) {
            here(thread, &format!("the pending wake {}", wake.id));
        }
    }
    for entry in &after.queue {
        if let Runner::Thread { thread } = &entry.who {
            here(thread, "a queue entry");
        }
    }
    for resource in after.resources.values() {
        for holder in &resource.holders {
            if let Runner::Thread { thread } = &holder.by {
                here(thread, &format!("a hold on {}", resource.name));
            }
        }
    }
    for row in after.all.values() {
        if let AnyRow::Seen(seen) = row {
            if seen.row.kind == RowKind::Thread {
                here(&seen.row.id.parse().expect("a thread's id"), "a seen row");
            }
        }
    }
    for thread in after.threads.values() {
        if let Some(parent) = &thread.parent {
            if parent.parent_as == ParentAs::Helper {
                here(
                    &parent.thread,
                    &format!("the parent of the helper {}", thread.id),
                );
            }
        }
    }
}

/// Hive is every discussion of a project: a thread in a project's Hive
/// role is in that project, and every thread the member or the hub
/// started in a project is in its Hive role.
/// The thread that keeps an outcome: its top outcome's keeper.
fn keeper_in(snap: &Snap, outcome: &OutcomeId) -> Option<ThreadId> {
    let mut at = snap.outcomes.get(outcome)?;
    for _ in 0..32 {
        match &at.parent {
            Some(parent) => at = snap.outcomes.get(parent)?,
            None => return at.keeper.clone(),
        }
    }
    None
}

/// Whether a thread was started by another, directly or through others.
fn descends_from(snap: &Snap, thread: &ThreadId, ancestor: &ThreadId) -> bool {
    let up = |t: &Thread| match (&t.parent, &t.origin) {
        (Some(parent), _) => Some(parent.thread.clone()),
        (None, ThreadOrigin::Thread { thread }) => Some(thread.clone()),
        _ => None,
    };
    let mut at = snap.threads.get(thread).and_then(up);
    for _ in 0..8 {
        let Some(id) = at.take() else { return false };
        if id == *ancestor {
            return true;
        }
        at = snap.threads.get(&id).and_then(up);
    }
    false
}

/// One keeper per outcome at most: a part has none of its own, and a keeper
/// is an open Hive thread of the outcome's project (one archived or removed
/// is forgotten, HM-1). A Hive thread that takes up
/// (files under, claims in, starts a thread on, starts from a playbook)
/// an outcome another keeps is linked to it.
fn one_keeper_per_outcome(before: &Snap, after: &Snap, did: &Did) {
    for outcome in after.outcomes.values() {
        let Some(keeper) = &outcome.keeper else {
            continue;
        };
        assert!(
            outcome.parent.is_none(),
            "the part {} has a keeper",
            outcome.id
        );
        let thread = after.threads.get(keeper).unwrap_or_else(|| {
            panic!(
                "{} is kept by {keeper}, which is not in the record",
                outcome.id
            )
        });
        assert!(
            thread.state != ThreadState::Archived
                && thread.project.as_ref() == Some(&outcome.project),
            "{} is kept by {keeper}, archived or of another project",
            outcome.id
        );
        let role = thread.role.as_ref().and_then(|r| after.roles.get(r));
        assert!(
            role.is_some_and(|r| r.project_role == Some(ProjectRole::Hive)),
            "{} is kept by {keeper}, which is not Hive",
            outcome.id
        );
    }
    for (thread, outcome, keeper) in taken_from_a_keeper(before, did) {
        // Routing advice, not a lock: the thread goes ahead and is linked
        // to the outcome it works on, beside its keeper.
        let by = &after.threads[&thread];
        let same = after
            .outcomes
            .get(&outcome)
            .is_some_and(|o| by.project.as_ref() == Some(&o.project));
        assert!(
            !same || by.outcomes.contains(&outcome),
            "{thread} took up {outcome}, which {keeper} keeps, and is not linked to it"
        );
    }
}

/// What an accepted step had a Hive thread take up (file under, claim in,
/// start a thread on, start from a playbook) that another live thread
/// keeps, one the thread was not started by: the thread, the outcome and
/// its keeper.
fn taken_from_a_keeper(before: &Snap, did: &Did) -> Vec<(ThreadId, OutcomeId, ThreadId)> {
    let Did::Sent(envelope, Ok(_)) = did else {
        return Vec::new();
    };
    let Actor::Thread { thread } = &envelope.actor else {
        return Vec::new();
    };
    let hive = before
        .threads
        .get(thread)
        .and_then(|t| t.role.as_ref())
        .and_then(|r| before.roles.get(r))
        .is_some_and(|r| r.project_role == Some(ProjectRole::Hive));
    if !hive {
        return Vec::new();
    }
    let taken: Vec<OutcomeId> = match &envelope.command {
        Command::ItemFile(file) => file.outcome.iter().cloned().collect(),
        Command::ItemClaim(claim) => before
            .items
            .get(&claim.item)
            .and_then(|i| i.outcome.clone())
            .into_iter()
            .collect(),
        Command::ThreadCreate(create) => create.outcomes.clone(),
        Command::PlaybookFile(file) => vec![file.outcome.clone()],
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    for outcome in taken {
        let Some(keeper) = keeper_in(before, &outcome) else {
            continue;
        };
        let live = before
            .threads
            .get(&keeper)
            .is_some_and(|t| t.state != ThreadState::Archived);
        if live && keeper != *thread && !descends_from(before, thread, &keeper) {
            out.push((thread.clone(), outcome, keeper));
        }
    }
    out
}

fn each_hive_is_its_projects(after: &Snap) {
    for thread in after.threads.values() {
        let role = thread.role.as_ref().and_then(|role| after.roles.get(role));
        if let Some(role) = role.filter(|role| role.project_role == Some(ProjectRole::Hive)) {
            assert_eq!(
                Some(&role.scope),
                thread
                    .project
                    .as_ref()
                    .map(|project| Scope::Project {
                        project: project.clone()
                    })
                    .as_ref(),
                "{} is in another project's Hive role",
                thread.id
            );
        }
        // A worker the hub started on an item (hub-direct dispatch) is a
        // task in that item's role, no discussion.
        if thread.project.is_some()
            && matches!(
                thread.origin,
                ThreadOrigin::Member { .. } | ThreadOrigin::Hub { .. }
            )
            && !thread.origin.is_dispatched_worker()
        {
            assert!(
                role.is_some_and(|role| role.project_role == Some(ProjectRole::Hive)),
                "{}, a discussion of its project, is not in its Hive role",
                thread.id
            );
        }
    }
    // A hidden check-in is one-shot: it never keeps an outcome.
    for outcome in after.outcomes.values() {
        if let Some(keeper) = outcome.keeper.as_ref().and_then(|k| after.threads.get(k)) {
            assert!(
                !keeper.origin.is_hidden_hub(),
                "{} is kept by the hidden check-in {}",
                outcome.id,
                keeper.id
            );
        }
    }
}

/// A steer goes only to a turn that runs, and changes no row but its
/// thread's, and of that only: that a person wrote in it (`joined_at`, set
/// once, G15) and when one last did (`last_member_at`), the direct
/// instruction its turn acts on (`directed_by`), that the turn let go of the
/// member's word (`let_go_turn`, cleared as he says it anew), and its
/// revision. An interrupt asks a running turn to stop and changes no row, or
/// drops a turn that had not started.
fn steers_and_interrupts(before: &Snap, after: &Snap, did: &Did) {
    let Did::Sent(envelope, Ok(applied)) = did else {
        return;
    };
    let ran = |thread: &ThreadId| {
        before
            .threads
            .get(thread)
            .is_some_and(|t| t.state == ThreadState::Running)
    };
    let rows_kept = |what: &str| {
        for (key, row) in &after.all {
            assert_eq!(before.all.get(key), Some(row), "{what} changed {key:?}");
        }
        assert_eq!(
            before.all.len(),
            after.all.len(),
            "{what} added or took a row"
        );
    };
    match &envelope.command {
        Command::ThreadSteer(steer) => {
            assert!(ran(&steer.thread), "a steer was taken with no turn running");
            let by_member = matches!(envelope.actor, Actor::Member { .. });
            if by_member && !before.threads[&steer.thread].pinned {
                assert_ne!(before.threads[&steer.thread], after.threads[&steer.thread], "a member's steer moved nothing");
            }
            for (key, row) in &after.all {
                let was = before.all.get(key);
                if let (AnyRow::Thread(now), Some(AnyRow::Thread(then))) = (row, was) {
                    if now.id == steer.thread && now != then {
                        // A person writing in it is marked, once, by a member's steer.
                        if now.joined_at != then.joined_at {
                            assert!(by_member && then.joined_at.is_none() && now.joined_at.is_some(), "a steer changed {key:?} past marking that a person wrote in it");
                        }
                        // The direct instruction the turn acts on: given only by
                        // the member steering (his own, on this thread) or the
                        // thread's own parent; anyone else's steer only takes it away.
                        if now.directed_by != then.directed_by {
                            if let Some(auth) = &now.directed_by {
                                let by_parent = matches!(&envelope.actor, Actor::Thread { thread } if now.parent.as_ref().is_some_and(|p| &p.thread == thread));
                                let his = matches!(&envelope.actor, Actor::Member { member } if *member == auth.member && auth.depth == 0 && auth.root_thread.as_ref() == Some(&now.id));
                                assert!(his || by_parent, "a steer gave {key:?} a direct instruction no one gave it: {auth:?} by {:?}", envelope.actor);
                            }
                        }
                        // When a person last wrote in it moves on, never back,
                        // by a member's steer alone.
                        if now.last_member_at != then.last_member_at {
                            assert!(by_member && now.last_member_at.is_some() && now.last_member_at >= then.last_member_at, "a steer changed {key:?} past marking when a person last wrote in it");
                        }
                        // That the running turn let go of the member's word is
                        // only ever cleared, by his own word said anew: on a turn
                        // a member started, that same member's (`direct::steered`).
                        if now.let_go_turn != then.let_go_turn {
                            assert!(then.let_go_turn.is_some() && then.let_go_turn == then.turn && now.let_go_turn.is_none(), "a steer changed {key:?} past clearing that its running turn let go: {:?} to {:?}", then.let_go_turn, now.let_go_turn);
                            let his = matches!((&envelope.actor, &now.directed_by), (Actor::Member { member }, Some(auth)) if *member == auth.member && auth.depth == 0 && auth.root_thread.as_ref() == Some(&now.id));
                            let anothers = matches!((&then.turn_by, &envelope.actor), (Some(Actor::Member { member: starter }), Actor::Member { member }) if starter != member);
                            assert!(his && !anothers, "a steer by {:?} gave {key:?} back a word that is not his: {:?}, its turn by {:?}", envelope.actor, now.directed_by, then.turn_by);
                        }
                        // Its place in its list: a member's steer puts an
                        // unpinned one on top; no other steer moves it, nor
                        // his a pinned one.
                        if by_member && !then.pinned {
                            assert_eq!((&now.rank, now.bumped_rev), (&None, Some(now.rev)), "a member's steer left {key:?} below the top of its list");
                        } else {
                            assert_eq!((&now.rank, now.bumped_rev), (&then.rank, then.bumped_rev), "a steer by {:?} moved {key:?} in its list", envelope.actor);
                        }
                        let mut kept = now.clone();
                        kept.rank = then.rank.clone();
                        kept.bumped_rev = then.bumped_rev;
                        kept.joined_at = then.joined_at;
                        kept.last_member_at = then.last_member_at;
                        kept.directed_by = then.directed_by.clone();
                        kept.let_go_turn = then.let_go_turn.clone();
                        kept.rev = then.rev;
                        assert_eq!(&kept, then, "a steer changed {key:?} past its place in its list, that a person wrote in it, its direct instruction and that its turn let go");
                        continue;
                    }
                }
                assert_eq!(was, Some(row), "a steer changed {key:?}");
            }
            assert_eq!(before.all.len(), after.all.len(), "a steer added or took a row");
        }
        Command::ThreadInterrupt(on) => {
            let asked = applied
                .events
                .iter()
                .any(|e| e.kind == EventKind::ThreadInterruptAsked);
            let dropped = applied
                .events
                .iter()
                .any(|e| e.kind == EventKind::TurnEnded);
            if asked {
                assert!(
                    ran(&on.thread),
                    "a stop was asked of a turn that does not run"
                );
                rows_kept("asking a turn to stop");
            }
            if dropped {
                assert!(!ran(&on.thread), "a running turn was dropped by the record");
                assert_eq!(after.threads[&on.thread].turn, None);
            }
        }
        _ => {}
    }
}

/// A thread is put only on an account the record has.
fn bound_accounts_exist(after: &Snap) {
    for thread in after.threads.values() {
        if let Some(bound) = &thread.account {
            assert!(
                after
                    .all
                    .contains_key(&RowRef::new(RowKind::Account, bound.name.as_str())),
                "{} is on {}, which the record does not have",
                thread.id,
                bound.name
            );
        }
    }
}

/// Invariant 9, read from the rows and from what each step sent.
fn invariant_nine(lab: &Lab, before: &Snap, after: &Snap, did: &Did) {
    for routine in after.routines.values() {
        let mine: Vec<&Run> = after
            .runs
            .values()
            .filter(|run| run.routine == routine.id)
            .collect();
        // One run at a time, and the routine names it.
        let open: Vec<&RunId> = mine
            .iter()
            .filter(|run| run.ended.is_none())
            .map(|run| &run.id)
            .collect();
        assert!(open.len() <= 1, "{} has runs {open:?} going", routine.name);
        assert_eq!(
            open.first().copied(),
            routine.running.as_ref().map(|o| &o.run),
            "{}: the run going is the one the routine names",
            routine.name
        );
        // Starts at least a minute apart; set off by events, at least its
        // debounce apart.
        let floor = if routine.when.by_event() { routine.when.start_floor() } else { MINUTE };
        let mut starts: Vec<Millis> = mine
            .iter()
            .filter(|run| run.result != Some(RunResult::Missed))
            .map(|run| run.started)
            .collect();
        starts.sort();
        for pair in starts.windows(2) {
            assert!(
                pair[1] - pair[0] >= floor,
                "{} started twice within {floor} ms",
                routine.name
            );
        }
        // A run that ended well took at most ten minutes.
        for run in &mine {
            if let (Some(RunResult::Ok), Some(ended)) = (run.result, run.ended) {
                assert!(
                    ended - run.started <= 10 * MINUTE,
                    "{} ran past its cut",
                    run.id
                );
            }
        }
    }
    let Did::Sent(envelope, Ok(applied)) = did else {
        return;
    };
    if let Actor::Routine { routine } = &envelope.actor {
        let open = before.routines[routine]
            .running
            .clone()
            .expect("a routine acts only during a run");
        assert!(
            before.now <= open.started + 10 * MINUTE,
            "a run acted past its cut"
        );
        let name = envelope.command.name();
        assert!(
            [
                "item.file",
                "thread.send",
                "wake.set",
                "thread.create",
                "thing.report"
            ]
            .contains(&name),
            "a routine sent `{name}`"
        );
        if open.test {
            assert_eq!(after.rev, before.rev, "a test run changed the record");
        }
        // What it filed says which run it came from.
        for item in after.items.values() {
            if !before.items.contains_key(&item.id) {
                assert!(item.sources.iter().any(|s| s.from
                    == SourceOf::Run {
                        run: open.run.clone()
                    }));
            }
        }
        // Inside its project.
        if let Scope::Project { project } = &before.routines[routine].scope {
            for thread in after.threads.values() {
                if !before.threads.contains_key(&thread.id) {
                    assert_eq!(thread.project.as_ref(), Some(project));
                }
            }
            for wake in after.wakes.values() {
                if !before.wakes.contains_key(&wake.id) {
                    let on = match &wake.target {
                        WakeTarget::Thread { thread } => after.threads.get(thread).and_then(|t| t.project.as_ref()),
                        WakeTarget::Item { item } => after.items.get(item).and_then(|i| i.project.as_ref()),
                    };
                    assert_eq!(on, Some(project), "a project's routine set a wake outside its project");
                }
            }
        }
    }
    if let Command::HubRunStarted(start) = &envelope.command {
        let routine = &before.routines[&start.routine];
        assert!(routine.running.is_none(), "a second run started");
        assert!(routine.state != RoutineState::Proposed);
        assert!(
            routine.state != RoutineState::Off || start.asked,
            "an off routine ran unasked"
        );
        if let Some(seq) = start.cause {
            let by = lab
                .accepted
                .iter()
                .flat_map(|(_, a)| a.events.iter())
                .find(|e| e.seq == seq)
                .map(|e| e.actor.clone());
            assert!(
                !matches!(by, Some(Actor::Routine { .. })) && !lab.by_runs.contains(&seq),
                "a run was set off by what a run did"
            );
        }
        let _ = applied;
    }
}

fn check(lab: &Lab, before: &Snap, after: &Snap, did: &Did) {
    refusals_change_nothing(before, after, did);
    twice_is_once(before, after, did);
    revisions(before, after, did);
    one_holder(after);
    proofs_and_done_outcomes(after);
    leases(lab, before, after, did);
    limits(before, after, did);
    queue_order(lab, after);
    no_place_sealed_only_in_its_sandbox(after);
    a_thread_lives_on_a_machine_or_in_a_sandbox_never_both(after);
    held_projects_start_nothing(before, after);
    turns_start_only_when_they_may(before, after);
    off_since_only_while_off(after);
    a_thread_does_only_what_its_role_may(before, after, did);
    the_tick_left_nothing_due(after, did);
    answers(lab, before, after, did);
    versions(before, after);
    standing_approvals(lab, after);
    derived_values(lab, after);
    nothing_names_a_removed_thread(after);
    hive_answers_are_the_asks_projects(before, after);
    each_hive_is_its_projects(after);
    one_keeper_per_outcome(before, after, did);
    steers_and_interrupts(before, after, did);
    bound_accounts_exist(after);
    invariant_nine(lab, before, after, did);
}

/// A sibling Hive thread answers an ask raised to Hive, is removed, and the
/// answer is then used: who answered is checked once, as the answer is
/// given, and never again against a thread that is gone.
#[test]
fn an_answer_from_a_removed_sibling_hive_is_used_without_a_second_check() {
    let mut lab = Lab::new();
    // Raised to Hive in a hidden check-in (HM-1), so the sibling that
    // answers is the first discussion of its project: Hive 0, thread 7.
    let sibling = lab.hives[0].clone();
    // Thread 0 is a plan thread Hive 0 started; thread 7 is `hives[0]`.
    assert_eq!(lab.threads.iter().position(|t| *t == sibling), Some(7));
    let text = 4; // `PartKind::Text`, no `to`, not blocking.
    let ops = [
        Op::Raise { thread: 0, item: None, kind: text, thing: None },
        Op::Raise { thread: 0, item: None, kind: text, thing: None },
        // The second ask (an odd one) is answered by the sibling.
        Op::Answer { ask: 1, yes: true },
        Op::Remove { thread: 7 },
        Op::UseAnswer { ask: 1, altered: false },
    ];
    let mut before = Snap::of(&lab.w);
    for op in ops {
        let did = lab.step(op, &before);
        assert!(
            matches!(&did, Did::Sent(_, Ok(_))),
            "{op:?} was not accepted: {}",
            match &did {
                Did::Sent(_, Err(why)) => why.to_string(),
                _ => "nothing was sent".into(),
            }
        );
        let after = Snap::of(&lab.w);
        check(&lab, &before, &after, &did);
        before = after;
    }
    let ask = lab.w.ask(&lab.asks[1]);
    // Raised to Hive in a hidden check-in, never Hive 0's discussion (HM-1).
    let hive = ask.for_hive.clone().expect("raised to Hive");
    assert_ne!(hive, sibling);
    assert!(lab.w.store.find::<Thread>(hive.as_str()).unwrap().unwrap().origin.is_hidden_hub());
    let answer = ask.parts[0].answer.as_ref().expect("the sibling answered");
    assert_eq!(answer.hive.as_ref(), Some(&sibling));
    assert!(answer.used.is_some(), "the answer was used");
    assert!(lab.w.store.find::<Thread>(sibling.as_str()).unwrap().is_none());
}

fn run(ops: &[Op]) -> Tally {
    let mut lab = Lab::new();
    let mut tally = Tally::default();
    let mut before = Snap::of(&lab.w);
    lab.eager.catch_up(&lab.w.store);
    lab.eager.has_the_hubs_rows(&before, "a new client");
    for op in ops {
        let did = lab.step(*op, &before);
        let after = Snap::of(&lab.w);
        check(&lab, &before, &after, &did);
        if !taken_from_a_keeper(&before, &did).is_empty() {
            tally.mark("a Hive thread took up an outcome another keeps");
        }
        for _ in 0..a_report_reopens_only_what_was_proved_on_its_thing(&before, &after, &did) {
            tally.mark("a new version of one thing left alone an item proved on another");
        }
        let (items_passed, threads_passed) = a_report_changes_only_what_its_reporter_may(&before, &after, &did);
        for _ in 0..items_passed {
            tally.mark("a report passed over an item its reporter may not change");
        }
        for _ in 0..threads_passed {
            tally.mark("a report passed over a thread its reporter may not wake");
        }
        tally.note(&did, &after);
        lab.eager.catch_up(&lab.w.store);
        lab.eager
            .has_the_hubs_rows(&after, "the client that reads every change");
        if matches!(op, Op::Sync) {
            lab.idle
                .has_the_hubs_rows(&after, "the client that reads now and then");
        }
        before = after;
    }
    lab.idle.catch_up(&lab.w.store);
    lab.idle
        .has_the_hubs_rows(&before, "the client that reads at the end");
    // A client that starts from nothing ends with the same rows.
    let mut late = Client::new();
    late.catch_up(&lab.w.store);
    late.has_the_hubs_rows(&before, "a client that starts from nothing");
    history_is_dense(&lab.w.store);
    tally
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        max_shrink_iters: 3000,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// Invariants 1 to 12, after every step of a random history.
    #[test]
    fn the_invariants_hold_after_every_step_of_any_history(
        ops in proptest::collection::vec(op(), 1..150)
    ) {
        run(&ops);
    }
}

/// A history the random ones found: a hold set and released, then a tick
/// that only clears a project's `dispatch_pending`. The project's row moved
/// past the record's revision, as nothing was said of it.
#[test]
fn a_tick_that_only_clears_a_projects_mark_takes_a_revision() {
    run(&[
        Op::HoldBack { item: 43, until: 0 },
        Op::LetGo { hold: 0 },
        Op::Tick,
    ]);
}

/// Histories the random ones found: a member's answer taken back while the
/// turn it went to runs, so that turn let go of his word, then his steer,
/// which says it anew. The steer clears `let_go_turn`, which was read as a
/// change no steer may make. That each clears it is asserted, so a change to
/// the `Lab` cannot leave one passing by doing nothing.
#[test]
fn a_members_steer_gives_back_the_word_a_turn_let_go_of() {
    let raise = |thread, kind| Op::Raise { thread, item: None, kind, thing: None };
    let want = |thread| Op::WantTurn { thread, person: false };
    let begin = |thread| Op::BeginTurn { thread, person: false, node: None };
    let (answer, respond) = (Op::Answer { ask: 0, yes: true }, Op::Respond { ask: 0, yes: true });
    let histories: [(&[Op], u8); 4] = [
        (&[raise(206, 82), want(118), answer], 85),
        (&[raise(146, 5), respond, want(146)], 135),
        (&[Op::Pass(1), begin(82), raise(27, 86), respond], 192),
        (&[begin(73), Op::Take { thread: 0, resource: 0, minutes: None }, Op::Helper { parent: 5, role: None }, raise(59, 1), answer], 11),
    ];
    for (ops, thread) in histories {
        let mut lab = Lab::new();
        let mut before = Snap::of(&lab.w);
        for op in ops.iter().copied().chain([Op::TakeBack { ask: 0 }]) {
            let did = lab.step(op, &before);
            let after = Snap::of(&lab.w);
            check(&lab, &before, &after, &did);
            before = after;
        }
        let did = lab.step(Op::Steer { thread }, &before);
        let after = Snap::of(&lab.w);
        check(&lab, &before, &after, &did);
        let Did::Sent(Envelope { command: Command::ThreadSteer(steer), .. }, Ok(_)) = &did else {
            panic!("{ops:?}: the steer was not taken");
        };
        let (then, now) = (&before.threads[&steer.thread], &after.threads[&steer.thread]);
        assert!(then.let_go_turn.is_some() && then.let_go_turn == then.turn, "{ops:?}: the premise: its running turn let go");
        assert!(now.let_go_turn.is_none() && now.directed_by.is_some(), "{ops:?}: his word again");
    }
}

/// A history the random ones found: an item moved to another project keeps
/// its claimer, whose own project is then paused. Its due wake waits for that
/// project, and fires as it resumes.
#[test]
fn a_due_item_wake_waits_for_its_claimers_paused_project() {
    let file = |behind| Op::File { by: 0, outcome: 0, thing: None, title: 0, closes: 0, claim: false, behind };
    let mut lab = Lab::new();
    let mut before = Snap::of(&lab.w);
    for op in [
        Op::Wake { item: 27, minutes: 121 },
        Op::Pass(22),
        Op::Close { item: 0, by: 94, version: 0 },
        file(Some(12)),
        Op::Claim { thread: 29, item: 68, minutes: 0 },
        file(None),
        Op::Move { item: 233, outcome: 39 },
        Op::Pause { project: 12, stop: false, outcome: None, item: None },
        Op::Tick,
        Op::Resume { project: 12 },
    ] {
        let did = lab.step(op, &before);
        let after = Snap::of(&lab.w);
        check(&lab, &before, &after, &did);
        if matches!(op, Op::Resume { .. }) {
            let waited = before.wakes.values().find(|wake| {
                let WakeTarget::Item { item } = &wake.target else { return false };
                let item = &before.items[item];
                let claimer = item.claim.as_ref().map(|claim| &before.threads[&claim.thread]);
                wake.state == WakeState::Pending
                    && wake.due_at.is_some_and(|due| due <= before.now)
                    && before.held(item.project.as_ref()).is_none()
                    && claimer.is_some_and(|claimer| before.holds_thread(claimer).is_some())
            });
            let waited = waited.expect("the premise: a due wake only its item's claimer's project holds back");
            assert_eq!(after.wakes[&waited.id].state, WakeState::Fired, "it fires on resume");
        }
        before = after;
    }
}

/// One step of a pinned history, sent as the histories send it, with
/// `check()` run after it. Only `check()`: none of what `run()` adds
/// around it (the clients catching up, `a_report_reopens_only_what_was_proved_on_its_thing`,
/// `history_is_dense`).
fn pinned(
    lab: &mut Lab,
    before: &mut Snap,
    actor: Actor,
    command: Command,
) -> Result<Applied, Rejected> {
    let envelope = lab.w.envelope(actor, command);
    let result = lab.w.store.apply(&envelope, lab.w.now);
    if let Ok(applied) = &result {
        lab.learn(&envelope, applied);
    }
    let did = Did::Sent(envelope, result.clone());
    let after = Snap::of(&lab.w);
    check(lab, before, &after, &did);
    *before = after;
    result
}

/// Time passes and the hub ticks, with `check()` run after it.
fn pinned_tick(lab: &mut Lab, before: &mut Snap, minutes: Millis) {
    lab.w.pass(minutes * MINUTE);
    let did = Did::Ticked(lab.w.tick());
    let after = Snap::of(&lab.w);
    check(lab, before, &after, &did);
    *before = after;
}

fn thread_state(lab: &Lab, thread: &ThreadId) -> ThreadState {
    lab.w
        .store
        .find::<Thread>(thread.as_str())
        .unwrap()
        .expect("the thread")
        .state
}

/// The reviewer of the pinned histories: thread 3, of the first project, in
/// the reviewer role (a role of the first project that works in its first
/// outcome only).
fn the_reviewer(lab: &Lab) -> ThreadId {
    let reviewer = lab.threads[2].clone();
    let row = lab
        .w
        .store
        .find::<Thread>(reviewer.as_str())
        .unwrap()
        .expect("the reviewer");
    assert_eq!(
        row.role.as_ref(),
        Some(&lab.roles[2]),
        "the premise: thread 3 is a reviewer"
    );
    assert_eq!(
        row.project.as_ref(),
        Some(&lab.projects[0]),
        "the premise: of the first project"
    );
    reviewer
}

fn claim_it(lab: &mut Lab, before: &mut Snap, thread: &ThreadId, item: &ItemId) -> Claim {
    let claim = Command::ItemClaim(ItemClaim {
        item: item.clone(),
        thread: Some(thread.clone()),
        lease: 40 * MINUTE,
    });
    pinned(lab, before, World::agent(thread), claim).expect("the reviewer claims it");
    lab.w.item(item).claim.expect("claimed")
}

fn give_a_turn(lab: &mut Lab, before: &mut Snap, thread: &ThreadId) {
    let wanted = Command::HubTurnWanted(TurnWanted {
        thread: thread.clone(),
        person_waiting: false,
        move_up_only_if_queued: false,
    });
    pinned(lab, before, Actor::Hub, wanted).expect("the reviewer wants a turn");
    assert_eq!(thread_state(lab, thread), ThreadState::Running);
}

fn move_item_to(lab: &mut Lab, before: &mut Snap, item: &ItemId, outcome: usize) {
    let moved = Command::ItemMove(ItemMove {
        item: item.clone(),
        outcome: Some(lab.outcomes[outcome].clone()),
        project: None,
        rank: None,
    });
    let member = lab.w.member();
    pinned(lab, before, member, moved).expect("the member moves it");
}

fn end_turn(lab: &mut Lab, before: &mut Snap, thread: &ThreadId) {
    let ended = Command::HubTurnEnded(OnThread {
        thread: thread.clone(),
    });
    pinned(lab, before, Actor::Hub, ended).expect("the turn ends");
}

/// A command the reviewer's role refuses it, saying why.
fn refused_by_its_role(
    lab: &mut Lab,
    before: &mut Snap,
    thread: &ThreadId,
    command: Command,
    why: &str,
) {
    match pinned(lab, before, World::agent(thread), command) {
        Err(Rejected::RoleMayNot { reason, .. }) => assert!(reason.contains(why), "{reason}"),
        other => panic!("{other:?}, not refused by its role ({why})"),
    }
}

fn renew_it(item: &ItemId, thread: &ThreadId) -> Command {
    Command::ItemRenew(ItemClaim {
        item: item.clone(),
        thread: Some(thread.clone()),
        lease: 15 * MINUTE,
    })
}

fn claim_again(item: &ItemId, thread: &ThreadId) -> Command {
    Command::ItemClaim(ItemClaim {
        item: item.clone(),
        thread: Some(thread.clone()),
        lease: 40 * MINUTE,
    })
}

/// #9129 N6 (`PROPTEST_RNG_SEED=2`): a reviewer (a role of the first
/// project) claims an item, and the member moves it into the second
/// project. `item.move` keeps the claim (`item_own_project_guard`): it is
/// still the reviewer's work there, never renewed, so it runs to its lease
/// and no further. The reviewer's turn ending marks the claim active: the
/// hub's bookkeeping on it, never a claim or renewal outside the role's
/// project. (Whether the second project's idle sweep should nudge the
/// first project's thread is open: `itm_01M9SF2DTTCQX8Z82WRVFTC604`; this
/// project's default policy nudges no claim this young.)
#[test]
fn a_claim_moved_into_another_project_runs_to_its_lease() {
    let mut lab = Lab::new();
    let mut before = Snap::of(&lab.w);
    let reviewer = the_reviewer(&lab);
    // The first item is in the first outcome, which reviewers work in.
    let item = lab.items[0].clone();
    assert_eq!(lab.w.item(&item).project.as_ref(), Some(&lab.projects[0]));

    let claimed = claim_it(&mut lab, &mut before, &reviewer, &item);
    give_a_turn(&mut lab, &mut before, &reviewer);
    move_item_to(&mut lab, &mut before, &item, 3);
    let row = lab.w.item(&item);
    assert_eq!(row.project.as_ref(), Some(&lab.projects[1]));
    let kept = row.claim.expect("the move keeps the claim");
    assert_eq!(
        (&kept.thread, kept.epoch, kept.lease_until),
        (&reviewer, claimed.epoch, claimed.lease_until)
    );

    // The reviewer's turn ends: activity on its claim, which the role
    // check must not read as a claim in the second project.
    lab.w.pass(5 * MINUTE);
    end_turn(&mut lab, &mut before, &reviewer);
    let active = lab.w.item(&item).claim.expect("the claim runs on");
    assert_eq!(
        active.active_at,
        Some(lab.w.now),
        "the turn was activity on the claim"
    );
    assert_eq!(
        (active.epoch, active.lease_until),
        (claimed.epoch, claimed.lease_until)
    );

    let renewal = renew_it(&item, &reviewer);
    refused_by_its_role(
        &mut lab,
        &mut before,
        &reviewer,
        renewal,
        "works in its own project only",
    );
    // To its lease (40 minutes from the claim) and no further.
    pinned_tick(&mut lab, &mut before, 15);
    pinned_tick(&mut lab, &mut before, 15);
    let alive = lab
        .w
        .item(&item)
        .claim
        .expect("its lease still runs 35 minutes on");
    assert_eq!(
        (alive.epoch, alive.lease_until),
        (claimed.epoch, claimed.lease_until)
    );
    pinned_tick(&mut lab, &mut before, 15);
    assert!(
        lab.w.item(&item).claim.is_none(),
        "it ran to its lease and no further"
    );
    let again = claim_again(&item, &reviewer);
    refused_by_its_role(
        &mut lab,
        &mut before,
        &reviewer,
        again,
        "works in its own project only",
    );
}

/// #9129 N6, within a project: a claim its role no longer picks up runs to
/// its lease and no further. The item moves, within its project, to an
/// outcome reviewers do not work in. The reviewer's turn ending (activity
/// on its claim) and the idle sweep's nudge are the hub's bookkeeping on
/// the claim, never a claim or renewal; a renewal is refused.
#[test]
fn a_claim_its_role_no_longer_picks_up_runs_to_its_lease() {
    let mut lab = Lab::new();
    let mut before = Snap::of(&lab.w);
    let reviewer = the_reviewer(&lab);
    let item = lab.items[0].clone();
    assert_eq!(lab.w.item(&item).project.as_ref(), Some(&lab.projects[0]));
    // A claim idle ten minutes is nudged.
    let policy = Command::ProjectSetCheckInPolicy(ProjectSetCheckInPolicy {
        project: Some(lab.projects[0].clone()),
        nudge_idle_mins: Some(10),
        ..Default::default()
    });
    let member = lab.w.member();
    pinned(&mut lab, &mut before, member, policy).expect("the member sets the policy");

    let claimed = claim_it(&mut lab, &mut before, &reviewer, &item);
    give_a_turn(&mut lab, &mut before, &reviewer);
    // The second outcome of the same project: not one reviewers work in.
    move_item_to(&mut lab, &mut before, &item, 2);
    let row = lab.w.item(&item);
    assert_eq!(
        row.project.as_ref(),
        Some(&lab.projects[0]),
        "moved within its project"
    );
    let kept = row.claim.expect("the claim runs on");
    assert_eq!(
        (&kept.thread, kept.epoch, kept.lease_until),
        (&reviewer, claimed.epoch, claimed.lease_until)
    );

    lab.w.pass(5 * MINUTE);
    end_turn(&mut lab, &mut before, &reviewer);
    let active = lab.w.item(&item).claim.expect("the claim runs on");
    assert_eq!(
        active.active_at,
        Some(lab.w.now),
        "the turn was activity on the claim"
    );
    assert_eq!(active.lease_until, claimed.lease_until);
    assert!(active.nudged_at.is_none());

    let renewal = renew_it(&item, &reviewer);
    refused_by_its_role(
        &mut lab,
        &mut before,
        &reviewer,
        renewal,
        "does not work in this item's outcome",
    );
    // Idle 15 minutes at the 20th: nudged, the claim's bookkeeping alone.
    pinned_tick(&mut lab, &mut before, 15);
    let nudged = lab.w.item(&item).claim.expect("a nudge leaves the claim");
    assert!(
        nudged.nudged_at.is_some(),
        "the idle sweep nudged the claim"
    );
    assert_eq!(
        (nudged.epoch, nudged.lease_until),
        (claimed.epoch, claimed.lease_until)
    );
    // To its lease (40 minutes from the claim) and no further.
    pinned_tick(&mut lab, &mut before, 15);
    let alive = lab
        .w
        .item(&item)
        .claim
        .expect("its lease still runs 35 minutes on");
    assert_eq!(
        (alive.epoch, alive.lease_until),
        (claimed.epoch, claimed.lease_until)
    );
    pinned_tick(&mut lab, &mut before, 15);
    assert!(
        lab.w.item(&item).claim.is_none(),
        "it ran to its lease and no further"
    );
    assert_eq!(lab.w.item(&item).project.as_ref(), Some(&lab.projects[0]));
}

/// The two histories proptest shrank #9129 N6 to (`PROPTEST_RNG_SEED` 2
/// and 6 on `f80689f67`): a claim of a role of the first project, its item
/// moved into the second project, a turn of its thread ending; and a claim,
/// its role narrowed to pick it up no more, a turn ending. Each turn end
/// only marked the claim active, and was read as a claim or renewal. What
/// each did is asserted, so a change to the `Lab` cannot leave either
/// passing by doing nothing.
#[test]
fn the_histories_9129_n6_shrank_to_hold() {
    let happened = |tally: &Tally, kinds: &[EventKind]| {
        for kind in kinds {
            assert!(
                tally.events.get(kind.as_str()).is_some_and(|n| *n > 0),
                "the history never did {}",
                kind.as_str()
            );
        }
    };
    let moved = run(&[
        Op::WantTurn {
            thread: 0,
            person: false,
        },
        Op::File {
            by: 9,
            outcome: 0,
            thing: None,
            title: 0,
            closes: 0,
            claim: false,
            behind: None,
        },
        Op::WantTurn {
            thread: 9,
            person: false,
        },
        Op::EndTurn { thread: 188 },
        Op::Park {
            item: 80,
            minutes: 0,
        },
        Op::Claim {
            thread: 196,
            item: 250,
            minutes: 0,
        },
        Op::EndTurn { thread: 199 },
        Op::Move {
            item: 3,
            outcome: 93,
        },
        Op::Pass(1),
        Op::Resume { project: 0 },
        Op::Pass(1),
        Op::EndTurn { thread: 0 },
    ]);
    happened(
        &moved,
        &[
            EventKind::ItemClaimed,
            EventKind::ItemMoved,
            EventKind::TurnEnded,
        ],
    );
    let narrowed = run(&[
        Op::File {
            by: 0,
            outcome: 0,
            thing: None,
            title: 0,
            closes: 0,
            claim: false,
            behind: None,
        },
        Op::File {
            by: 0,
            outcome: 0,
            thing: None,
            title: 0,
            closes: 0,
            claim: false,
            behind: None,
        },
        Op::WantTurn {
            thread: 101,
            person: false,
        },
        Op::Park {
            item: 16,
            minutes: 0,
        },
        Op::Drop { item: 30 },
        Op::Claim {
            thread: 57,
            item: 46,
            minutes: 0,
        },
        Op::Picks { role: 8, what: 112 },
        Op::Pass(1),
        Op::EndTurn { thread: 0 },
    ]);
    happened(
        &narrowed,
        &[
            EventKind::ItemClaimed,
            EventKind::RoleUpdated,
            EventKind::TurnEnded,
        ],
    );
}

/// The histories are not idle. Across a fixed set of them, everything the
/// invariants are about happens many times, and is refused many times.
#[test]
fn the_histories_reach_what_the_invariants_are_about() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let histories = proptest::collection::vec(op(), 100..150);
    let mut total = Tally::default();
    // Enough for the rarest of them (a claim taken over after its lease
    // lapsed) to come up as often as is asked below.
    let count = 200;
    for _ in 0..count {
        let ops = histories
            .new_tree(&mut runner)
            .expect("a history is drawn")
            .current();
        total.add(run(&ops));
    }

    println!("{count} histories, {} steps", total.steps);
    println!("commands (accepted / refused):");
    for (name, (accepted, refused)) in &total.commands {
        println!("  {name:<22} {accepted:>5} / {refused:>5}");
    }
    println!("events:");
    for (name, times) in &total.events {
        println!("  {name:<26} {times:>5}");
    }
    println!("of note:");
    for (name, times) in &total.notable {
        println!("  {times:>5}  {name}");
    }

    for kind in [
        EventKind::ItemClaimed,
        EventKind::ItemRenewed,
        EventKind::ItemLeaseLapsed,
        EventKind::ItemJoined,
        EventKind::ItemOverlap,
        EventKind::ItemWaitResolved,
        EventKind::ItemWoken,
        EventKind::ItemReopened,
        EventKind::ItemDropped,
        EventKind::SourceTold,
        EventKind::OutcomeOffered,
        EventKind::OutcomeClosed,
        EventKind::OutcomeReopened,
        EventKind::HoldReleased,
        EventKind::AskAnswered,
        EventKind::AskTakenBack,
        EventKind::AnswerUsed,
        EventKind::AnswerNotUsed,
        EventKind::RuleUsed,
        EventKind::ProjectPaused,
        EventKind::ProjectStopped,
        EventKind::ProjectResumed,
        EventKind::ProjectStarted,
        EventKind::TurnStarted,
        EventKind::ThreadQueued,
        EventKind::QueueAdmitted,
        EventKind::WakeFired,
        EventKind::ResourceTaken,
        EventKind::ResourceLeaseLapsed,
        EventKind::ThreadRemoved,
        EventKind::OutcomeAccepted,
        EventKind::AccountUpdated,
    ] {
        let times = total.events.get(kind.as_str()).copied().unwrap_or(0);
        assert!(
            times >= 5,
            "`{}` happened {times} times in {count} histories",
            kind.as_str()
        );
    }
    for what in [
        "a claim taken over after its lease lapsed",
        "an item reopened by a new version of its thing",
        "a new version of one thing left alone an item proved on another",
        "a report passed over an item its reporter may not change",
        "a report passed over a thread its reporter may not wake",
        "an approval used inside its gap, with a reason",
        "a use refused: the rule does not hold for the thread",
        "an item closed by a check",
        "an item closed by an event",
        "an item closed by an answer",
        "an item closed by hand",
        "an answer not used: altered, a no, or used before",
        "a wait in the queue",
        "a wait for a role's limit",
        "a wait for a model that is not up",
        "a turn not taken: an ask of its own blocks the thread",
        "a turn on a fallback, its model not being up",
        "a turn a paired node began let in at its place",
        "a turn a paired node began kept out there and queued off it",
        "a claim refused: the project is held",
        "a claim refused: the thread's role does not pick the item up",
        "a claim refused: the item is for another role",
        "an item held for a role claimed by a thread of that role",
        "a draft refused: the thread's role does not draft outward",
        "a draft raised by a thread whose role drafts outward",
        "a place refused: the thread's role may not use it",
        "a thread refused: its role may do more than its starter's",
        "an outcome handed to another keeper",
        "a Hive thread took up an outcome another keeps",
        "a thread started by a thread, in a role that may do no more",
        "a helper started under its parent",
        "a helper refused: its role may do more than its parent's",
        "a helper queued: no room for it",
        "a turn started where the thread's role may run",
        "a wait for a place the thread's role may use",
        "a gate refused to a role that may not decide it",
        "a gate handed to a role that may decide it",
        "a role kept a right a project relies on",
        "a command refused: a row had moved on",
        "a due wake held back by its project",
        "a command sent a second time",
        "an id used for another command",
        "a running turn steered",
        "a steer refused: no turn runs",
        "a running turn asked to stop",
        "a waiting turn dropped",
        "a thread removed with what it held",
        "an ask answered in its thread",
        "an outcome proposed by Hive",
        "a project paused by its Hive",
        "a thread put on an account",
        "a routine's run started",
        "a routine's run acted",
        "a test run changed nothing",
        "a routine refused what a run may not do",
        "a run refused: one going, or within a minute of the last",
        "a run refused: set off by what a run did",
    ] {
        let times = total.notable.get(what).copied().unwrap_or(0);
        assert!(times >= 5, "{what}: {times} times in {count} histories");
    }
    // Refusals are part of the test: each of these is refused as well as
    // accepted.
    for name in [
        "item.claim",
        "item.renew",
        "item.close",
        "rule.used",
        "outcome.close",
    ] {
        let (accepted, refused) = total.commands.get(name).copied().unwrap_or((0, 0));
        assert!(
            accepted >= 5 && refused >= 5,
            "`{name}`: {accepted} accepted, {refused} refused"
        );
    }
}

// ----------------------------------------------------- the queue, by itself

#[derive(Clone, Debug)]
struct Waiting {
    project: Option<u8>,
    rank: Option<u8>,
    entered: u16,
    person: bool,
    run_next: Option<u16>,
}

fn waiting() -> impl Strategy<Value = Waiting> {
    (
        proptest::option::weighted(0.8, 0u8..3),
        proptest::option::weighted(0.7, 0u8..4),
        0u16..50,
        proptest::bool::weighted(0.3),
        proptest::option::weighted(0.2, 0u16..50),
    )
        .prop_map(|(project, rank, entered, person, run_next)| Waiting {
            project,
            rank,
            entered,
            person,
            run_next,
        })
}

fn entries(waiting: &[Waiting]) -> Vec<QueueEntry> {
    let mut ids = IdGen::new();
    let projects: Vec<ProjectId> = (0..3).map(|_| ids.id(START)).collect();
    let mut ranks = vec![Rank::first()];
    for n in 0..3 {
        ranks.push(Rank::after(&ranks[n]));
    }
    waiting
        .iter()
        .map(|w| QueueEntry {
            who: Runner::Thread {
                thread: ids.id(START),
            },
            waits_for: Capacity::Model {
                model: "careful".into(),
            },
            project: w.project.map(|p| projects[p as usize].clone()),
            outcome_rank: w.rank.map(|r| ranks[r as usize].clone()),
            priority: None,
            entered_at: START + w.entered as Millis,
            person_waiting: w.person,
            run_next: w.run_next.map(|at| START + at as Millis),
            lease: None,
            turn: None,
            resuming: false,
            why: None,
            held: None,
            moved: false,
            stranded: Vec::new(),
            rev: Revision(1),
            created_rev: Revision(1),
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 512,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// Invariant 7: two hubs given the same rows, in whatever order they
    /// read them, admit in the same order; and that order is the one the
    /// record describes.
    #[test]
    fn the_queues_order_is_a_function_of_its_rows(
        (rows, shuffled) in proptest::collection::vec(waiting(), 0..14)
            .prop_map(|waiting| entries(&waiting))
            .prop_flat_map(|rows| (Just(rows.clone()), Just(rows).prop_shuffle()))
    ) {
        let order = order_queue(rows.clone());
        prop_assert_eq!(&order, &order_queue(shuffled));
        prop_assert_eq!(order.len(), rows.len());

        let tier = |e: &QueueEntry| if e.run_next.is_some() { 0 } else if e.person_waiting { 1 } else { 2 };
        // What was told to run next goes first, then what a person waits
        // on, then the rest.
        for pair in order.windows(2) {
            prop_assert!(tier(&pair[0]) <= tier(&pair[1]));
            if tier(&pair[0]) == 0 && tier(&pair[1]) == 0 {
                // The latest word goes first.
                prop_assert!(pair[0].run_next >= pair[1].run_next);
            }
        }
        for t in [1, 2] {
            let of_tier: Vec<&QueueEntry> = order.iter().filter(|e| tier(e) == t).collect();
            // Within a project: by the rank of its outcome, none last, then
            // by age.
            let place = |e: &QueueEntry| (e.outcome_rank.is_none(), e.outcome_rank.clone(), e.entered_at);
            let mut turn: HashMap<Option<ProjectId>, usize> = HashMap::new();
            let mut turns = Vec::new();
            for (n, entry) in of_tier.iter().enumerate() {
                for earlier in &of_tier[..n] {
                    if earlier.project == entry.project {
                        prop_assert!(place(earlier) <= place(entry));
                    }
                }
                let mine = turn.entry(entry.project.clone()).or_default();
                turns.push(*mine);
                *mine += 1;
            }
            // Fair across projects: every project's first comes before any
            // project's second.
            for pair in turns.windows(2) {
                prop_assert!(pair[0] <= pair[1]);
            }
        }
    }
}

// ------------------------------------------------------------ what is left

// ------------------------------------------------------------ reach (R4)
//
// Who may use a resource. A personal account never serves a sealed
// compartment, a sealed project never lands on a place out of its reach, a
// new project of a compartment gets what reaches the compartment, a helper
// never escapes its root, and narrowing a reach is refused or forced the
// same way every time. Checked against rows read back from the store, by
// `covered`, which does not share the record's reasoning.

const CAREFUL: &str = "careful";

fn reach_set(target: ReachTarget, reach: Reach, force: bool) -> Command {
    Command::ReachSet(ReachSet { inherit: false, target, reach: Some(reach), force })
}

fn names_compartment(compartment: &CompartmentId) -> Reach {
    Reach {
        projects: ProjectReach::Compartments { compartments: vec![compartment.clone()] },
        threads: ThreadReach::None,
        lines: Vec::new(),
        except: Vec::new(),
    }
}

fn names_projects(projects: &[&ProjectId]) -> Reach {
    Reach {
        projects: ProjectReach::Only { projects: projects.iter().map(|p| (*p).clone()).collect() },
        threads: ThreadReach::None,
        lines: Vec::new(),
        except: Vec::new(),
    }
}

fn compartment(w: &mut World, name: &str, sealed: bool) -> CompartmentId {
    made(&w.ok(
        w.member(),
        Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed }),
    ))
}

fn put_in(w: &mut World, project: &ProjectId, compartment: Option<&CompartmentId>) -> Result<Applied, Rejected> {
    w.send(
        w.member(),
        Command::ProjectSetCompartment(ProjectSetCompartment {
            project: project.clone(),
            compartment: compartment.cloned(),
        }),
    )
}

fn place_for(w: &mut World, name: &str, reach: Reach) -> PlaceId {
    let place = w.place(name, 4);
    w.ok(w.member(), reach_set(ReachTarget::Place { place: place.clone() }, reach, false));
    place
}

fn account_for(w: &mut World, name: &str, reach: Reach) {
    w.ok(
        w.member(),
        Command::AccountAdd(AccountAdd {
            name: name.into(),
            provider: "a provider".into(),
            kind: AccountKind::Key,
            plan: String::new(),
            format: "messages".into(),
            address: "https://models.example".into(),
            credential: format!("the key of {name}"),
            key_in: None,
            models: [(CAREFUL.to_owned(), String::new())].into_iter().collect(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }),
    );
    w.ok(w.member(), reach_set(ReachTarget::Account { account: name.into() }, reach, false));
}

/// The model every reach check runs on. A harness has a name for it, so
/// which accounts serve it (each with its own reach) never decides where it
/// runs: reach alone does here.
fn careful_model(w: &mut World) {
    w.harness("a harness");
    let names = ModelNames { harnesses: vec![HarnessName { harness: "a harness".into(), name: CAREFUL.into() }], providers: Vec::new() };
    w.ok(w.member(), Command::ModelAdd(ModelAdd { name: CAREFUL.into(), names, efforts: Vec::new(), accounts: Vec::new() }));
}

/// A thread the member starts, on a model when one is named.
fn started(w: &mut World, project: Option<&ProjectId>, title: &str, model: Option<&str>) -> ThreadId {
    let mut thread = new_thread(project, title);
    thread.model = model.map(str::to_owned);
    made(&w.ok(w.member(), Command::ThreadCreate(thread)))
}

fn turn(w: &mut World, thread: &ThreadId) -> Output {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false }))
        .expect("a turn may be wanted")
        .output
}

fn row_of(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// Whether a reach covers work of a project, read from the rows alone: a
/// sealed compartment's projects only by naming, `except` always out.
fn covered(snap: &BTreeMap<RowRef, AnyRow>, reach: &Reach, project: Option<&ProjectId>, root: &ThreadId) -> bool {
    let Some(project) = project else {
        return match &reach.threads {
            ThreadReach::AllOutside => true,
            ThreadReach::Only { threads } => threads.contains(root),
            ThreadReach::None => false,
        };
    };
    if reach.except.contains(project) {
        return false;
    }
    let compartment = match snap.get(&RowRef::new(RowKind::Project, project.as_str())) {
        Some(AnyRow::Project(p)) => p.compartment.clone(),
        _ => None,
    };
    let sealed = compartment.as_ref().is_some_and(|c| {
        matches!(snap.get(&RowRef::new(RowKind::Compartment, c.as_str())), Some(AnyRow::Compartment(c)) if c.sealed)
    });
    let named = match &reach.projects {
        ProjectReach::Only { projects } => projects.contains(project),
        ProjectReach::Compartments { compartments } => compartment.as_ref().is_some_and(|c| compartments.contains(c)),
        _ => false,
    };
    named || (!sealed && (reach.projects == ProjectReach::All || matches!(&reach.threads, ThreadReach::Only { threads } if threads.contains(root))))
}

fn rows(w: &World) -> BTreeMap<RowRef, AnyRow> {
    let mut all = BTreeMap::new();
    for kind in RowKind::ALL {
        for row in w.store.rows(*kind).unwrap() {
            all.insert(row.row_ref(), row);
        }
    }
    all
}

/// The root of a thread, through its parents, read from the rows.
fn root_in(all: &BTreeMap<RowRef, AnyRow>, thread: &Thread) -> Thread {
    let mut at = thread.clone();
    while let Some(parent) = at.parent.clone() {
        match all.get(&RowRef::new(RowKind::Thread, parent.thread.as_str())) {
            Some(AnyRow::Thread(up)) if up.id != at.id => at = up.clone(),
            _ => break,
        }
    }
    at
}

/// Every running thread runs at a place whose reach covers it as itself
/// and as its root.
fn placed_within_reach(w: &World) {
    let all = rows(w);
    for row in all.values() {
        let AnyRow::Thread(thread) = row else { continue };
        if thread.state != ThreadState::Running {
            continue;
        }
        let Some(place) = &thread.place else { continue };
        let Some(AnyRow::Place(place)) = all.get(&RowRef::new(RowKind::Place, place.as_str())) else { continue };
        let root = root_in(&all, thread);
        // A helper outside projects is its root's project's work.
        let own = thread.project.as_ref().or(root.project.as_ref());
        assert!(
            covered(&all, &place.reach, own, &root.id) && covered(&all, &place.reach, root.project.as_ref(), &root.id),
            "{} runs at {}, whose reach does not cover it",
            thread.id,
            place.name
        );
    }
}

#[test]
fn a_personal_account_never_serves_a_sealed_compartment() {
    let mut w = World::new();
    careful_model(&mut w);
    account_for(&mut w, "personal", Reach::everywhere());
    let cbp = compartment(&mut w, "CBP", true);
    // A place for each, so only the account is wanting.
    place_for(&mut w, "The shared box", Reach::everywhere());
    place_for(&mut w, "CBP's box", names_compartment(&cbp));
    let audit = w.project("CBP audit");
    put_in(&mut w, &audit, Some(&cbp)).unwrap();
    let home = w.project("Home");

    // Outside the compartment the personal account serves.
    let mine = started(&mut w, Some(&home), "Plan the trip", Some(CAREFUL));
    assert_eq!(turn(&mut w, &mine), Output::Started);

    // In it, nothing reaches: it waits, saying which reach blocks it.
    let work = started(&mut w, Some(&audit), "Review the ledger", Some(CAREFUL));
    match turn(&mut w, &work) {
        Output::Queued { waits_for, .. } => assert_eq!(
            waits_for,
            Capacity::Reach { needs: ReachNeeds::Account, project: Some(audit.clone()), compartment: Some(cbp.clone()) }
        ),
        other => panic!("a sealed thread with only a personal account gave {other:?}"),
    }
    let queued = w.store.events_since(Revision::ZERO).unwrap();
    let why = events_of(&queued, EventKind::ThreadQueued)
        .iter()
        .rev()
        .find(|e| e.row.id == work.as_str())
        .map(|e| e.detail["why"].as_str().unwrap_or_default().to_owned())
        .unwrap_or_default();
    assert_eq!(why, "no account reaches CBP");
    // `All` does not reach in either.
    w.ok(
        w.member(),
        reach_set(ReachTarget::Account { account: "personal".into() }, Reach { threads: ThreadReach::None, ..Reach::everywhere() }, false),
    );
    assert_eq!(row_of(&w, &work).state, ThreadState::Queued);

    // An account that names the compartment lets it start.
    account_for(&mut w, "CBP key", names_compartment(&cbp));
    assert_eq!(row_of(&w, &work).state, ThreadState::Running);
    // Unsealed, the personal account reaches the project again.
    w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: cbp.clone(), name: None, sealed: Some(false) }));
    assert!(w.store.find::<Account>("personal").unwrap().unwrap().reach.covers(&ReachCtx {
        project: Some(audit.clone()),
        compartment: Some(cbp.clone()),
        ..ReachCtx::default()
    }));
}

/// A turn its node began by itself (`hub.turn_begun`) goes over room
/// only, never over reach: a sealed project no place reaches still waits
/// on its reach, placed nowhere.
#[test]
fn a_turn_its_node_began_out_of_reach_is_not_let_in() {
    let mut w = World::new();
    let cbp = compartment(&mut w, "CBP", true);
    place_for(&mut w, "The shared box", Reach::everywhere());
    let audit = w.project("CBP audit");
    put_in(&mut w, &audit, Some(&cbp)).unwrap();
    let work = started(&mut w, Some(&audit), "Review the ledger", None);
    let began = w.hub(Command::HubTurnBegun(TurnBegun { thread: work.clone(), person_waiting: false, node: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false })).expect("asked").output;
    match began {
        Output::Queued { waits_for, .. } => assert!(matches!(waits_for, Capacity::Reach { needs: ReachNeeds::Place, .. }), "{waits_for:?}"),
        other => panic!("a turn begun out of reach gave {other:?}"),
    }
    assert_eq!(row_of(&w, &work).state, ThreadState::Queued);
    assert_eq!(row_of(&w, &work).place, None);
}

/// A turn a paired node began is bound to that node's places, never let
/// in at another's: a sealed project only the lab's place reaches is not
/// let in at the lab for a turn the studio (whose place reaches everywhere
/// else) runs, and is let in there for one the lab runs.
#[test]
fn a_sealed_turn_begun_on_a_node_out_of_its_reach_is_not_let_in_at_another_nodes_place() {
    let mut w = World::new();
    let pair = |w: &mut World, name: &str, key: &str| -> NodeId {
        made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) })))
    };
    let studio = pair(&mut w, "Studio server", "3c");
    let lab = pair(&mut w, "Lab server", "4d");
    let place_of = |w: &World, node: &NodeId| w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("a paired machine is a place").id;
    let (at_studio, at_lab) = (place_of(&w, &studio), place_of(&w, &lab));
    let cbp = compartment(&mut w, "CBP", true);
    w.ok(w.member(), reach_set(ReachTarget::Place { place: at_studio.clone() }, Reach::everywhere(), false));
    w.ok(w.member(), reach_set(ReachTarget::Place { place: at_lab.clone() }, names_compartment(&cbp), false));
    let audit = w.project("CBP audit");
    put_in(&mut w, &audit, Some(&cbp)).unwrap();
    let work = started(&mut w, Some(&audit), "Review the ledger", None);

    let begun = |w: &mut World, node: &NodeId| w.hub(Command::HubTurnBegun(TurnBegun { thread: work.clone(), person_waiting: false, node: Some(node.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false })).expect("asked");
    let on_studio = begun(&mut w, &studio);
    assert!(!matches!(on_studio.output, Output::Started), "the studio reaches it nowhere: {:?}", on_studio.output);
    assert!(events_of(&on_studio.events, EventKind::TurnStarted).is_empty());
    assert_ne!(row_of(&w, &work).state, ThreadState::Running);
    assert_ne!(row_of(&w, &work).place, Some(at_lab.clone()), "never at the lab for the studio's turn");

    assert_eq!(begun(&mut w, &lab).output, Output::Started, "the lab's own turn is let in at the lab");
    assert_eq!(row_of(&w, &work).place, Some(at_lab));
    assert_eq!(row_of(&w, &work).node, Some(lab));
}

#[test]
fn a_sealed_project_never_lands_on_a_place_out_of_its_reach() {
    let mut w = World::new();
    let daybreak = compartment(&mut w, "Daybreak", false);
    let cbp = compartment(&mut w, "CBP", true);
    let shared = place_for(&mut w, "The shared box", Reach::everywhere());
    let daybreak_box = place_for(&mut w, "Daybreak's box", names_compartment(&daybreak));
    let audit = w.project("CBP audit");
    put_in(&mut w, &audit, Some(&cbp)).unwrap();
    let site = w.project("Daybreak site");
    put_in(&mut w, &site, Some(&daybreak)).unwrap();
    let home = w.project("Home");

    // The sealed project waits: no place reaches it, and none is borrowed.
    let work = started(&mut w, Some(&audit), "Review the ledger", None);
    match turn(&mut w, &work) {
        Output::Queued { waits_for, .. } => assert_eq!(
            waits_for,
            Capacity::Reach { needs: ReachNeeds::Place, project: Some(audit.clone()), compartment: Some(cbp.clone()) }
        ),
        other => panic!("a sealed thread with no place of its own gave {other:?}"),
    }
    assert_eq!(row_of(&w, &work).place, None);
    // A project may not list a place that does not reach it.
    let listed = w.refused(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: audit.clone(),
            threads: Some(vec![PlaceSwitch { place: shared.clone(), on: true }]),
            jobs: None,
            job_box: None,
        }),
    );
    assert!(listed.to_string().contains("does not reach CBP"), "{listed}");
    // Nor may a thread be pinned there.
    let pinned = w.refused(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: work.clone(), place: Some(daybreak_box.clone()) }));
    assert!(matches!(pinned, Rejected::Invalid { .. }), "{pinned:?}");

    // Daybreak's project may use its own box or the shared one; one outside
    // compartments never lands on Daybreak's.
    let build = started(&mut w, Some(&site), "Build the page", None);
    assert_eq!(turn(&mut w, &build), Output::Started);
    assert!([shared.clone(), daybreak_box.clone()].contains(&row_of(&w, &build).place.unwrap()));
    for n in 0..6 {
        let errand = started(&mut w, Some(&home), &format!("Errand {n}"), None);
        turn(&mut w, &errand);
        if let Some(place) = row_of(&w, &errand).place {
            assert_eq!(place, shared, "a thread outside compartments landed on Daybreak's box");
        }
    }

    // CBP's own box takes it at once.
    let cbp_box = place_for(&mut w, "CBP's box", names_compartment(&cbp));
    let row = row_of(&w, &work);
    assert_eq!((row.state, row.place), (ThreadState::Running, Some(cbp_box.clone())));
    placed_within_reach(&w);
}

#[test]
fn a_new_project_in_a_compartment_gets_what_reaches_it() {
    let mut w = World::new();
    careful_model(&mut w);
    let daybreak = compartment(&mut w, "Daybreak", true);
    let own_box = place_for(&mut w, "Daybreak's box", names_compartment(&daybreak));
    place_for(&mut w, "The shared box", Reach::everywhere());
    account_for(&mut w, "personal", Reach::everywhere());
    account_for(&mut w, "Daybreak key", names_compartment(&daybreak));

    let later = w.project("Daybreak's next site");
    put_in(&mut w, &later, Some(&daybreak)).unwrap();
    let thread = started(&mut w, Some(&later), "Sketch the page", Some(CAREFUL));
    assert_eq!(turn(&mut w, &thread), Output::Started);
    assert_eq!(row_of(&w, &thread).place, Some(own_box));
    let reaching = Reaching::work(ReachCtx { project: Some(later.clone()), compartment: Some(daybreak.clone()), sealed: true, ..ReachCtx::default() });
    let serving: Vec<String> = w
        .store
        .all::<Account>()
        .unwrap()
        .into_iter()
        .filter(|a| reaching.covers(&a.reach))
        .map(|a| a.name)
        .collect();
    assert_eq!(serving, ["Daybreak key"]);
    placed_within_reach(&w);
}

#[test]
fn a_helper_never_escapes_its_root() {
    let mut w = World::new();
    let cbp = compartment(&mut w, "CBP", true);
    let shared = place_for(&mut w, "The shared box", Reach::everywhere());
    let audit = w.project("CBP audit");
    put_in(&mut w, &audit, Some(&cbp)).unwrap();
    let cbp_box = place_for(&mut w, "CBP's box", names_compartment(&cbp));
    let root = started(&mut w, Some(&audit), "Review the ledger", None);

    // A helper outside projects, under a sealed root, is its root's work:
    // the shared box does not reach it, so it lands only on CBP's box.
    let mut helper = new_thread(None, "Sum the columns");
    helper.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(helper)));
    assert_eq!(turn(&mut w, &helper), Output::Started);
    assert_eq!(row_of(&w, &helper).place, Some(cbp_box.clone()));
    let pinned = w.refused(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: helper.clone(), place: Some(shared.clone()) }));
    assert!(matches!(pinned, Rejected::Invalid { .. }), "{pinned:?}");
    placed_within_reach(&w);

    // A helper of a helper is held to the same root.
    let mut deeper = new_thread(None, "Check one column");
    deeper.parent = Some(ThreadParent { thread: helper.clone(), parent_as: ParentAs::Helper });
    let deeper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(deeper)));
    // Named by the project instead of the compartment, the box still
    // reaches the root, so it reaches the helpers.
    w.ok(w.member(), reach_set(ReachTarget::Place { place: cbp_box.clone() }, names_projects(&[&audit]), true));
    turn(&mut w, &deeper);
    if let Some(place) = row_of(&w, &deeper).place {
        assert_ne!(place, shared, "a helper's helper landed outside its root's reach");
    }
    placed_within_reach(&w);
}

#[test]
fn narrowing_a_reach_is_refused_or_forced_the_same_way_every_time() {
    for _ in 0..2 {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let office = w.project("The office move");
        let shared = place_for(&mut w, "The shared box", Reach::everywhere());
        let pinned = started(&mut w, Some(&launch), "Pinned there", None);
        w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: pinned.clone(), place: Some(shared.clone()) }));
        let to_office = || reach_set(ReachTarget::Place { place: shared.clone() }, names_projects(&[&office]), false);

        // Refused, naming the thread that stands on it; nothing changes.
        let before = w.store.find::<Place>(shared.as_str()).unwrap().unwrap().reach;
        let refused = w.refused(w.member(), to_office());
        assert!(refused.to_string().contains("Pinned there"), "{refused}");
        // Said as such, so a client offers to force it.
        assert!(matches!(&refused, Rejected::Stranded { threads, .. } if threads == &vec![pinned.clone()]), "{refused:?}");
        assert_eq!(w.store.find::<Place>(shared.as_str()).unwrap().unwrap().reach, before);

        // A thread running there is never moved under itself, even forced.
        let running = started(&mut w, Some(&launch), "Running there", None);
        assert_eq!(turn(&mut w, &running), Output::Started);
        assert_eq!(row_of(&w, &running).place, Some(shared.clone()));
        let forced = match to_office() {
            Command::ReachSet(set) => Command::ReachSet(ReachSet { force: true, ..set }),
            other => other,
        };
        let refused = w.refused(w.member(), forced.clone());
        assert!(refused.to_string().contains("running there now"), "{refused}");
        w.hub(Command::HubTurnEnd(TurnEnd { thread: running.clone(), turn: None, how: HowEnded::Completed, reason: None }))
            .unwrap();
        assert_ne!(row_of(&w, &running).state, ThreadState::Running);

        // Forced past bound threads alone: each is unbound and told.
        let applied = w.ok(w.member(), forced);
        let moved = events_of(&applied.events, EventKind::ThreadReachMoved);
        assert!(moved.iter().any(|e| e.row.id == pinned.as_str()), "{moved:?}");
        assert_eq!(row_of(&w, &pinned).pinned_place, None);
        // Its next turn finds no place reaching the launch.
        match turn(&mut w, &pinned) {
            Output::Queued { waits_for, .. } => {
                assert!(matches!(waits_for, Capacity::Reach { needs: ReachNeeds::Place, .. }), "{waits_for:?}")
            }
            other => panic!("{other:?}"),
        }
        // A project that lists the place is never left out, even forced.
        w.ok(
            w.member(),
            reach_set(ReachTarget::Place { place: shared.clone() }, Reach::everywhere(), false),
        );
        w.ok(
            w.member(),
            Command::ProjectSetPlaces(ProjectSetPlaces {
                project: launch.clone(),
                threads: Some(vec![PlaceSwitch { place: shared.clone(), on: true }]),
                jobs: None,
                job_box: None,
            }),
        );
        let listed = w.refused(
            w.member(),
            reach_set(ReachTarget::Place { place: shared.clone() }, names_projects(&[&office]), true),
        );
        assert!(listed.to_string().contains("Spring launch's places for threads"), "{listed}");
    }
}

#[test]
fn compartments_are_named_once_and_removed_only_when_empty() {
    let mut w = World::new();
    let cbp = compartment(&mut w, "CBP", false);
    assert!(matches!(
        w.refused(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "cbp".into(), sealed: false })),
        Rejected::Conflict { .. }
    ));
    let audit = w.project("CBP audit");
    put_in(&mut w, &audit, Some(&cbp)).unwrap();
    let held = w.refused(w.member(), Command::CompartmentRemove(OnCompartment { compartment: cbp.clone() }));
    assert!(held.to_string().contains("CBP audit"), "{held}");
    put_in(&mut w, &audit, None).unwrap();
    let place = place_for(&mut w, "CBP's box", names_compartment(&cbp));
    let named = w.refused(w.member(), Command::CompartmentRemove(OnCompartment { compartment: cbp.clone() }));
    assert!(named.to_string().contains("CBP's box"), "{named}");
    w.ok(w.member(), reach_set(ReachTarget::Place { place }, Reach::everywhere(), false));
    w.ok(w.member(), Command::CompartmentRemove(OnCompartment { compartment: cbp.clone() }));
    assert!(w.store.find::<Compartment>(cbp.as_str()).unwrap().is_none());

    // Sealing is refused while a project of it lists a place that does
    // not name it; moving a project in, the same.
    let daybreak = compartment(&mut w, "Daybreak", false);
    let site = w.project("Daybreak site");
    let shared = place_for(&mut w, "The shared box", Reach::everywhere());
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: site.clone(),
            threads: Some(vec![PlaceSwitch { place: shared.clone(), on: true }]),
            jobs: None,
            job_box: None,
        }),
    );
    put_in(&mut w, &site, Some(&daybreak)).unwrap();
    let seal = w.refused(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: daybreak.clone(), name: None, sealed: Some(true) }));
    assert!(seal.to_string().contains("The shared box"), "{seal}");
    let sealed = compartment(&mut w, "Sealed", true);
    let moving = put_in(&mut w, &site, Some(&sealed)).unwrap_err();
    assert!(moving.to_string().contains("The shared box"), "{moving}");
}

fn move_to(thread: &ThreadId, project: Option<&ProjectId>) -> Command {
    Command::ThreadMove(ThreadMove { thread: thread.clone(), project: project.cloned() })
}

fn pin(w: &mut World, thread: &ThreadId, place: &PlaceId) {
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: thread.clone(), place: Some(place.clone()) }));
}

fn helper_of(w: &mut World, parent: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut helper = new_thread(project, title);
    helper.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(helper)))
}

fn reach_moved(applied: &Applied) -> Vec<String> {
    events_of(&applied.events, EventKind::ThreadReachMoved).iter().map(|e| e.row.id.clone()).collect()
}

/// Every running thread runs at a place whose reach covers it as itself,
/// as every parent of it in a project, and as its root.
fn placed_within_every_side(w: &World) {
    let all = rows(w);
    for row in all.values() {
        let AnyRow::Thread(thread) = row else { continue };
        let Some(place) = thread.place.as_ref().filter(|_| thread.state == ThreadState::Running) else { continue };
        let Some(AnyRow::Place(place)) = all.get(&RowRef::new(RowKind::Place, place.as_str())) else { continue };
        let root = root_in(&all, thread);
        let mut at = Some(thread.clone());
        while let Some(t) = at {
            if let Some(project) = &t.project {
                assert!(covered(&all, &place.reach, Some(project), &root.id), "{} runs at {}, which leaves out {project}", thread.id, place.name);
            }
            at = t.parent.as_ref().and_then(|p| match all.get(&RowRef::new(RowKind::Thread, p.thread.as_str())) {
                Some(AnyRow::Thread(up)) if up.id != t.id => Some(up.clone()),
                _ => None,
            });
        }
    }
}

#[test]
fn moving_a_thread_into_a_sealed_compartment_moves_those_under_it_or_is_refused_while_one_runs() {
    let mut w = World::new();
    let cbp = compartment(&mut w, "CBP", true);
    let shared = place_for(&mut w, "The shared box", Reach::everywhere());
    let audit = w.project("CBP audit");
    put_in(&mut w, &audit, Some(&cbp)).unwrap();
    let cbp_box = place_for(&mut w, "CBP's box", names_compartment(&cbp));

    // Running at the shared box, it is never moved in under itself.
    let running = started(&mut w, None, "Running there", None);
    assert_eq!(turn(&mut w, &running), Output::Started);
    assert_eq!(row_of(&w, &running).place, Some(shared.clone()));
    let refused = w.refused(w.member(), move_to(&running, Some(&audit)));
    assert!(refused.to_string().contains("running there now") && refused.to_string().contains("Running there"), "{refused}");
    assert_eq!(row_of(&w, &running).project, None, "nothing changed");

    // Nor is an idle thread whose helper runs there.
    let busy = started(&mut w, None, "Plan the week", None);
    let busy_helper = helper_of(&mut w, &busy, None, "Busy helper");
    assert_eq!(turn(&mut w, &busy_helper), Output::Started);
    assert_eq!(row_of(&w, &busy_helper).place, Some(shared.clone()));
    let refused = w.refused(w.member(), move_to(&busy, Some(&audit)));
    assert!(refused.to_string().contains("Busy helper"), "{refused}");
    assert_eq!(row_of(&w, &busy).project, None);

    // Idle, with helpers pinned where the compartment is not reached: it
    // moves, and it and every thread under it are unbound and told.
    let root = started(&mut w, None, "Plan the audit", None);
    let helper = helper_of(&mut w, &root, None, "Sum the columns");
    let deeper = helper_of(&mut w, &helper, None, "Check one column");
    for thread in [&root, &helper, &deeper] {
        pin(&mut w, thread, &shared);
    }
    let applied = w.ok(w.member(), move_to(&root, Some(&audit)));
    let moved = reach_moved(&applied);
    for thread in [&root, &helper, &deeper] {
        assert!(moved.contains(&thread.to_string()), "{thread} was not told: {moved:?}");
        assert_eq!(row_of(&w, thread).pinned_place, None);
    }
    // Their next turns land only where the compartment is reached.
    assert_eq!(turn(&mut w, &deeper), Output::Started);
    assert_eq!(row_of(&w, &deeper).place, Some(cbp_box.clone()));
    placed_within_reach(&w);
    placed_within_every_side(&w);
}

#[test]
fn a_thread_the_hubs_own_node_runs_is_never_sealed_under_itself() {
    // No place takes threads: the hub's own node runs them, at no place.
    let mut w = World::new();
    assert!(w.store.all::<Place>().unwrap().iter().all(|p| !p.kind.takes_threads()));
    let cbp = compartment(&mut w, "CBP", true);
    let audit = w.project("CBP audit");
    put_in(&mut w, &audit, Some(&cbp)).unwrap();
    let running = started(&mut w, None, "Running on the hub", None);
    assert_eq!(turn(&mut w, &running), Output::Started);
    assert_eq!(row_of(&w, &running).place, None);
    let refused = w.refused(w.member(), move_to(&running, Some(&audit)));
    let said = refused.to_string();
    assert!(said.contains("running there now") && said.contains("the hub's own machine"), "{said}");
    assert_eq!(row_of(&w, &running).project, None, "nothing changed");

    // Sealing the compartment of a project it runs in, the same.
    let daybreak = compartment(&mut w, "Daybreak", false);
    let site = w.project("Daybreak site");
    put_in(&mut w, &site, Some(&daybreak)).unwrap();
    let building = started(&mut w, Some(&site), "Build the page", None);
    assert_eq!(turn(&mut w, &building), Output::Started);
    let seal = || Command::CompartmentUpdate(CompartmentUpdate { compartment: daybreak.clone(), name: None, sealed: Some(true) });
    let refused = w.refused(w.member(), seal());
    assert!(refused.to_string().contains("Build the page"), "{refused}");
    assert!(!w.store.find::<Compartment>(daybreak.as_str()).unwrap().unwrap().sealed);

    // Its turn over, it moves, and its next turn waits for a place that
    // names the compartment.
    w.hub(Command::HubTurnEnd(TurnEnd { thread: running.clone(), turn: None, how: HowEnded::Completed, reason: None })).unwrap();
    w.ok(w.member(), move_to(&running, Some(&audit)));
    match turn(&mut w, &running) {
        Output::Queued { waits_for, .. } => {
            assert!(matches!(waits_for, Capacity::Reach { needs: ReachNeeds::Place, .. }), "{waits_for:?}")
        }
        other => panic!("{other:?}"),
    }
    w.hub(Command::HubTurnEnd(TurnEnd { thread: building.clone(), turn: None, how: HowEnded::Completed, reason: None })).unwrap();
    w.ok(w.member(), seal());
}

#[test]
fn sealing_finds_every_thread_under_the_project_wherever_it_sits() {
    let mut w = World::new();
    let daybreak = compartment(&mut w, "Daybreak", false);
    let shared = place_for(&mut w, "The shared box", Reach::everywhere());
    let site = w.project("Daybreak site");
    let home = w.project("Home");
    let root = started(&mut w, Some(&site), "Build the page", None);
    // A helper made outside projects, and one that sits in another project:
    // both are the site's work through their parent.
    let outside = helper_of(&mut w, &root, None, "Resize the pictures");
    let elsewhere = helper_of(&mut w, &root, Some(&home), "Check the budget");
    let under = helper_of(&mut w, &elsewhere, None, "Add up the receipts");
    for thread in [&outside, &elsewhere, &under] {
        pin(&mut w, thread, &shared);
    }
    put_in(&mut w, &site, Some(&daybreak)).unwrap();
    let sealed = w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: daybreak.clone(), name: None, sealed: Some(true) }));
    let moved = reach_moved(&sealed);
    for thread in [&outside, &elsewhere, &under] {
        assert!(moved.contains(&thread.to_string()), "{thread} was missed: {moved:?}");
        assert_eq!(row_of(&w, thread).pinned_place, None);
    }
    // A thread of another project, with no parent in the site, is left be.
    let errand = started(&mut w, Some(&home), "An errand", None);
    pin(&mut w, &errand, &shared);
    w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: daybreak.clone(), name: None, sealed: Some(false) }));
    let again = w.ok(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: daybreak.clone(), name: None, sealed: Some(true) }));
    assert!(!reach_moved(&again).contains(&errand.to_string()));
    assert_eq!(row_of(&w, &errand).pinned_place, Some(shared));
}

#[test]
fn sealing_is_refused_while_a_thread_runs_on_an_account_it_leaves_out() {
    let mut w = World::new();
    careful_model(&mut w);
    let daybreak = compartment(&mut w, "Daybreak", false);
    account_for(&mut w, "personal", Reach::everywhere());
    let site = w.project("Daybreak site");
    put_in(&mut w, &site, Some(&daybreak)).unwrap();
    // Its place names the compartment: only the account is left out.
    let own_box = place_for(&mut w, "Daybreak's box", names_compartment(&daybreak));
    let thread = started(&mut w, Some(&site), "Build the page", Some(CAREFUL));
    assert_eq!(turn(&mut w, &thread), Output::Started);
    assert_eq!(row_of(&w, &thread).place, Some(own_box));
    w.hub(Command::HubThreadBound(ThreadBound { thread: thread.clone(), account: "personal".into(), from: None, why: "first".into() })).unwrap();
    let seal = || Command::CompartmentUpdate(CompartmentUpdate { compartment: daybreak.clone(), name: None, sealed: Some(true) });
    let refused = w.refused(w.member(), seal());
    assert!(refused.to_string().contains("running there now") && refused.to_string().contains("Build the page"), "{refused}");
    assert!(!w.store.find::<Compartment>(daybreak.as_str()).unwrap().unwrap().sealed);

    // Its turn over, sealing unbinds it, and the account is never bound
    // to it again: a gateway a moment behind is refused.
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: None, how: HowEnded::Completed, reason: None })).unwrap();
    let sealed = w.ok(w.member(), seal());
    assert!(reach_moved(&sealed).contains(&thread.to_string()));
    assert_eq!(row_of(&w, &thread).account, None);
    let late = w.hub(Command::HubThreadBound(ThreadBound { thread: thread.clone(), account: "personal".into(), from: None, why: "a stale seat".into() })).unwrap_err();
    assert!(late.to_string().contains("does not reach this thread"), "{late}");
    assert_eq!(row_of(&w, &thread).account, None);
}

#[test]
fn an_account_out_of_reach_is_never_bound_after_a_forced_reach() {
    let mut w = World::new();
    careful_model(&mut w);
    account_for(&mut w, "personal", Reach::everywhere());
    let launch = w.project("Spring launch");
    let thread = started(&mut w, Some(&launch), "Write the post", Some(CAREFUL));
    w.ok(
        w.member(),
        reach_set(ReachTarget::Account { account: "personal".into() }, Reach { projects: ProjectReach::None, ..Reach::everywhere() }, true),
    );
    let refused = w.hub(Command::HubThreadBound(ThreadBound { thread: thread.clone(), account: "personal".into(), from: None, why: String::new() })).unwrap_err();
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(row_of(&w, &thread).account, None);
}

#[test]
fn a_place_is_added_with_a_reach_that_names_what_is_there() {
    let mut w = World::new();
    let add = |reach: Reach| {
        Command::PlaceAdd(PlaceAdd {
            region: None,
            reach: Some(reach),
            kind: PlaceKind::Node,
            id: None,
            keeps_idle: None,
            updates: None,
            provider: String::new(),
            name: "A box".into(),
            location: Where::Here,
            at_once: 2,
            when_full: WhenFull::Queue,
        })
    };
    let empty = w.refused(w.member(), add(Reach { projects: ProjectReach::Only { projects: Vec::new() }, ..Reach::nowhere() }));
    assert!(matches!(empty, Rejected::Invalid { .. }), "{empty:?}");
    let nobody: ProjectId = "prj_01ARZ3NDEKTSV4RRFFQ69G5F99".parse().unwrap();
    assert!(w.send(w.member(), add(Reach { projects: ProjectReach::Only { projects: vec![nobody] }, ..Reach::nowhere() })).is_err());
    let nowhere: CompartmentId = "cmp_01ARZ3NDEKTSV4RRFFQ69G5F99".parse().unwrap();
    assert!(w.send(w.member(), add(Reach { projects: ProjectReach::Compartments { compartments: vec![nowhere] }, ..Reach::nowhere() })).is_err());
    let launch = w.project("Spring launch");
    w.ok(w.member(), add(names_projects(&[&launch])));

    // A project's places for jobs: a node there must reach it too.
    let office = w.project("The office move");
    let launch_box = w.store.all::<Place>().unwrap().into_iter().find(|p| p.name == "A box").unwrap().id;
    let jobs = |project: &ProjectId| {
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: project.clone(),
            threads: None,
            jobs: Some(vec![PlaceSwitch { place: launch_box.clone(), on: true }]),
            job_box: None,
        })
    };
    let refused = w.refused(w.member(), jobs(&office));
    assert!(refused.to_string().contains("does not reach The office move"), "{refused}");
    w.ok(w.member(), jobs(&launch));
}

#[test]
fn a_place_a_project_lists_for_jobs_is_never_narrowed_away_from_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let office = w.project("The office move");
    let shared = place_for(&mut w, "The shared box", Reach::everywhere());
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: launch.clone(),
            threads: None,
            jobs: Some(vec![PlaceSwitch { place: shared.clone(), on: true }]),
            job_box: None,
        }),
    );
    let before = w.store.find::<Place>(shared.as_str()).unwrap().unwrap().reach;
    for force in [false, true] {
        let refused = w.refused(
            w.member(),
            reach_set(ReachTarget::Place { place: shared.clone() }, names_projects(&[&office]), force),
        );
        assert!(refused.to_string().contains("Spring launch's places for jobs"), "{refused}");
        assert_eq!(w.store.find::<Place>(shared.as_str()).unwrap().unwrap().reach, before);
    }
    // A reach that still covers the project is taken.
    w.ok(
        w.member(),
        reach_set(ReachTarget::Place { place: shared.clone() }, names_projects(&[&launch, &office]), false),
    );
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

    /// Whatever the reaches and seals, every thread that starts runs at a
    /// place that covers it, and one that cannot waits on its reach.
    #[test]
    fn a_thread_starts_only_within_reach(
        reaches in prop::collection::vec((0usize..5, prop::option::of(0usize..3), any::<bool>()), 1..5),
        sealed in prop::collection::vec(any::<bool>(), 2),
        homes in prop::collection::vec(prop::option::of(0usize..2), 3),
        threads in prop::collection::vec(prop::option::of(0usize..3), 1..8),
    ) {
        let mut w = World::new();
        let compartments: Vec<CompartmentId> = sealed
            .iter()
            .enumerate()
            .map(|(n, s)| compartment(&mut w, &format!("Compartment {n}"), *s))
            .collect();
        let projects: Vec<ProjectId> = (0..3).map(|n| w.project(&format!("Project {n}"))).collect();
        for (project, home) in projects.iter().zip(&homes) {
            if let Some(home) = home {
                put_in(&mut w, project, Some(&compartments[*home])).unwrap();
            }
        }
        for (n, (kind, which, except)) in reaches.iter().enumerate() {
            let mut reach = match kind {
                0 => Reach::everywhere(),
                1 => Reach { threads: ThreadReach::None, ..Reach::everywhere() },
                2 => names_projects(&[&projects[which.unwrap_or(0) % 3]]),
                3 => names_compartment(&compartments[which.unwrap_or(0) % 2]),
                _ => Reach::nowhere(),
            };
            if *except {
                reach.except = vec![projects[which.unwrap_or(1) % 3].clone()];
            }
            let place = w.place(&format!("Place {n}"), 8);
            w.ok(w.member(), reach_set(ReachTarget::Place { place }, reach, false));
        }
        for (n, project) in threads.iter().enumerate() {
            let project = project.map(|p| projects[p].clone());
            let thread = started(&mut w, project.as_ref(), &format!("Thread {n}"), None);
            let out = turn(&mut w, &thread);
            let row = row_of(&w, &thread);
            match out {
                Output::Started => {
                    let place = row.place.clone().expect("places take threads, so it runs at one");
                    let all = rows(&w);
                    let Some(AnyRow::Place(place)) = all.get(&RowRef::new(RowKind::Place, place.as_str())) else { panic!() };
                    prop_assert!(covered(&all, &place.reach, project.as_ref(), &thread));
                }
                Output::Queued { waits_for, .. } => {
                    let all = rows(&w);
                    let any = all.values().any(|r| matches!(r, AnyRow::Place(p) if covered(&all, &p.reach, project.as_ref(), &thread)));
                    prop_assert!(!any, "a place covers it, yet it waits for {waits_for:?}");
                    prop_assert!(matches!(waits_for, Capacity::Reach { needs: ReachNeeds::Place, .. }), "{waits_for:?}");
                }
                other => prop_assert!(false, "{other:?}"),
            }
        }
        placed_within_reach(&w);
    }
}

/// One contact per handle on a line, across every path that gives one: a
/// sender written in and approved (as someone new, into a contact, into
/// You), blocked, the address book's `contact.add` and `contact.update`,
/// the Assistant's own `contact.update`, your handles under You,
/// pre-approvals made, re-pointed, revoked and used, undo, and time
/// passing over an expiry. After every step of a random history, no two
/// contacts are reached at one handle on a line (as `same_handle` matches
/// it: a phone however it is written, a username or group key whatever
/// kind it is kept as), and no two live pre-approvals name one handle on a
/// line. Many of the steps are refused, which is part of the test.
mod one_contact_per_handle {
    use super::*;
    use pill_record::Stored;

    const SENDBLUE: &str = "dev.pill.sendblue";
    const CHAT: &str = "dev.example.chat";
    const TELEGRAM: &str = "dev.pill.telegram";
    /// The member's own phone on iMessage, paired when the line is added.
    const OWNER_PHONE: &str = "+15550100";
    /// iMessage handles: one person written two ways, two others, the
    /// owner's own.
    const PHONES: [&str; 4] = ["+15550101", "+1 555 0101", "+15550102", OWNER_PHONE];
    /// Chat handles, each kept as `handle` or written from as `username`;
    /// on Telegram the `@username` the line vouches for. One person written
    /// in two cases (`Pal_Two`, `pal_two`), so case is folded as the hub does.
    const NAMES: [&str; 3] = ["pal_one", "Pal_Two", "pal_two"];
    /// The Telegram id each name writes from: the two cases are one person.
    const IDS: [&str; 3] = ["1001", "1002", "1002"];
    const KINDS: [&str; 2] = ["handle", "username"];
    const GROUPS: [&str; 2] = ["grp-a", "grp-b"];
    /// iMessage, a chat line whose plugin writes two kinds, and Telegram,
    /// which writes from an id and vouches for a `@username` (`from_handle`).
    const LINES: [&str; 3] = ["imessage", "chat", "tg"];

    #[derive(Clone, Debug)]
    pub(super) enum Step {
        Write { line: u8, who: u8, kind: u8 },
        WriteGroup { group: u8, who: u8 },
        Approve { request: u8, into: Option<u8>, change: bool, confirm: bool },
        Block { request: u8 },
        BookAdd { line: u8, who: u8, kind: u8 },
        BookUpdate { contact: u8, line: u8, who: u8, kind: u8 },
        Add { contact: u8, line: u8, who: u8 },
        Remove { contact: u8, line: u8, who: u8 },
        OwnerLine { line: u8, who: u8, add: bool },
        Preapprove { line: u8, who: Option<u8>, expires: bool },
        Repoint { pre: u8, who: Option<u8>, extend: bool },
        Revoke { pre: u8 },
        Undo { back: u8 },
        Pass,
    }

    pub(super) fn step() -> impl Strategy<Value = Step> {
        let n = || 0u8..8;
        prop_oneof![
            4 => (0u8..3, n(), 0u8..2).prop_map(|(line, who, kind)| Step::Write { line, who, kind }),
            1 => (0u8..2, n()).prop_map(|(group, who)| Step::WriteGroup { group, who }),
            4 => (n(), proptest::option::of(n()), any::<bool>(), proptest::bool::weighted(0.2)).prop_map(|(request, into, change, confirm)| Step::Approve { request, into, change, confirm }),
            1 => n().prop_map(|request| Step::Block { request }),
            2 => (0u8..3, n(), 0u8..2).prop_map(|(line, who, kind)| Step::BookAdd { line, who, kind }),
            2 => (n(), 0u8..3, n(), 0u8..2).prop_map(|(contact, line, who, kind)| Step::BookUpdate { contact, line, who, kind }),
            3 => (n(), 0u8..3, n()).prop_map(|(contact, line, who)| Step::Add { contact, line, who }),
            2 => (n(), 0u8..3, n()).prop_map(|(contact, line, who)| Step::Remove { contact, line, who }),
            2 => (0u8..3, n(), any::<bool>()).prop_map(|(line, who, add)| Step::OwnerLine { line, who, add }),
            3 => (0u8..3, proptest::option::weighted(0.8, n()), any::<bool>()).prop_map(|(line, who, expires)| Step::Preapprove { line, who, expires }),
            3 => (n(), proptest::option::weighted(0.8, n()), any::<bool>()).prop_map(|(pre, who, extend)| Step::Repoint { pre, who, extend }),
            1 => n().prop_map(|pre| Step::Revoke { pre }),
            3 => n().prop_map(|back| Step::Undo { back }),
            1 => Just(Step::Pass),
        ]
    }

    fn plugin(id: &str, name: &str, addresses: &[&str]) -> PluginInstall {
        PluginInstall {
            id: id.into(),
            name: name.into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: format!("sha256:{}", id.len()),
            source: PluginSource::BuiltIn,
            package: format!("/hub/plugins/{id}"),
            permissions: PluginPermissions::default(),
            offers: PluginOffers { audience: Audience::Groups, addresses: addresses.iter().map(|k| (*k).to_owned()).collect(), voices: false, ..PluginOffers::default() },
        }
    }

    fn at(kind: &str, address: &str) -> ChannelAddress {
        ChannelAddress { kind: kind.into(), address: address.into() }
    }

    /// The handle `who` on a line, as it is given to a command (`kind` on
    /// chat: `handle` or `username`; on Telegram their `@username`).
    fn handle(line: u8, who: u8, kind: u8) -> ChannelAddress {
        let name = NAMES[who as usize % NAMES.len()];
        match line as usize % LINES.len() {
            0 => at("phone", PHONES[who as usize % PHONES.len()]),
            1 => at(KINDS[kind as usize % 2], name),
            _ => at("username", &format!("@{name}")),
        }
    }

    /// A message from `who` on a line, as its plugin writes it: on chat and
    /// Telegram with the username the line vouches for, and on Telegram from
    /// their id.
    fn written(line: u8, who: u8, kind: u8) -> ChannelReceived {
        let i = who as usize % NAMES.len();
        match line as usize % LINES.len() {
            0 => ChannelReceived::text("imessage", handle(line, who, kind), "hello", 1),
            n => {
                let from = if n == 1 { handle(line, who, kind) } else { at("user_id", IDS[i]) };
                let mut r = ChannelReceived::text(LINES[n], from, "hello", 1);
                r.from_handle = Some(NAMES[i].to_owned());
                r
            }
        }
    }

    fn line(n: u8) -> String {
        LINES[n as usize % LINES.len()].to_owned()
    }

    struct Lab {
        w: World,
        place: PlaceId,
        /// Where a read-only one runs: isolated.
        vm: RunsAt,
    }

    impl Lab {
        fn new() -> Lab {
            let mut w = World::new();
            w.hub(Command::HubPluginBuiltIn(plugin(SENDBLUE, "iMessage", &["phone", "email", "group_id"]))).unwrap();
            w.hub(Command::HubPluginBuiltIn(plugin(CHAT, "Chat", &["handle", "username", "group_id"]))).unwrap();
            w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", OWNER_PHONE)), ..ChannelAdd::default() }));
            w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "chat".into(), plugin: Some(CHAT.into()), ..ChannelAdd::default() }));
            w.hub(Command::HubPluginBuiltIn(plugin(TELEGRAM, "Telegram", &["user_id", "group_id"]))).unwrap();
            w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "tg".into(), plugin: Some(TELEGRAM.into()), ..ChannelAdd::default() }));
            let place = w.place("Guests", 4);
            // You, made by your own first message.
            w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", OWNER_PHONE), "hi", 1)));
            let vm = w.isolated_vm();
            Lab { w, place, vm }
        }

        fn sorted<T: Stored>(&self, key: impl Fn(&T) -> String) -> Vec<T> {
            let mut rows = self.w.store.all::<T>().unwrap();
            rows.sort_by_key(|r| key(r));
            rows
        }
        fn request(&self, n: u8) -> Option<AssistantRequest> {
            let rows = self.sorted::<AssistantRequest>(|r| r.id.to_string());
            (!rows.is_empty()).then(|| rows[n as usize % rows.len()].clone())
        }
        fn contact(&self, n: u8) -> Option<Contact> {
            let rows = self.sorted::<Contact>(|c| c.id.to_string());
            (!rows.is_empty()).then(|| rows[n as usize % rows.len()].clone())
        }
        fn preapproval(&self, n: u8) -> Option<Preapproval> {
            let rows = self.sorted::<Preapproval>(|p| p.id.to_string());
            (!rows.is_empty()).then(|| rows[n as usize % rows.len()].clone())
        }

        /// The command a step sends, if there is one to send.
        fn command(&self, step: &Step) -> Option<(Actor, Command)> {
            let member = self.w.member();
            let address = |line: u8, who: u8, kind: u8| {
                let h = handle(line, who, kind);
                Address { channel: self::line(line), address: h.address, kind: Some(h.kind) }
            };
            Some(match *step {
                Step::Write { line, who, kind } => (Actor::Hub, Command::HubChannelReceived(written(line, who, kind))),
                Step::WriteGroup { group, who } => {
                    let from = handle(0, who, 0);
                    let mut r = ChannelReceived::text("imessage", from.clone(), "hey all", 1);
                    r.conversation = Conversation::Group { key: GROUPS[group as usize % 2].into(), name: Some("Weekend".into()), participants: vec![from, at("phone", "+15550109")] };
                    (Actor::Hub, Command::HubChannelReceived(r))
                }
                Step::Approve { request, into, change, confirm } => {
                    let request = self.request(request)?;
                    let contact = match into {
                        Some(n) => Some(self.contact(n)?.id),
                        None => None,
                    };
                    (
                        member,
                        Command::AssistantContactApprove(ContactApprove {
                            request: request.id,
                            access: AccessChoice::preset(Tier::Trusted),
                            runs_at: Some(RunsAt::Place(self.place.clone())),
                            name: Some("Someone".into()),
                            contact,
                            confirm_preapproval: confirm,
                            preapproval: None,
                            messages: Vec::new(),
                            change_access: change,
                        }),
                    )
                }
                Step::Block { request } => (member, Command::AssistantContactBlock(ContactBlock { contact: None, request: Some(self.request(request)?.id) })),
                Step::BookAdd { line, who, kind } => (member, Command::ContactAdd(ContactAdd { id: None, name: "Booked".into(), addresses: vec![address(line, who, kind)], place: None, projects: Vec::new() })),
                Step::BookUpdate { contact, line, who, kind } => {
                    let c = self.contact(contact)?;
                    let mut addresses = c.addresses.clone();
                    addresses.push(address(line, who, kind));
                    (member, Command::ContactUpdate(ContactUpdate { contact: c.id, name: None, addresses: Some(addresses), place: None, projects: None, cards_public_links: None }))
                }
                Step::Add { contact, line, who } | Step::Remove { contact, line, who } => {
                    let c = self.contact(contact)?;
                    let at = Address { channel: self::line(line), address: handle(line, who, 0).address, kind: None };
                    let (add, remove) = if matches!(step, Step::Add { .. }) { (vec![at], Vec::new()) } else { (Vec::new(), vec![at]) };
                    (member, Command::AssistantContactUpdate(ContactAssistantUpdate { contact: c.id, name: None, runs_at: None, agent: None, add_addresses: add, remove_addresses: remove, sms: None, member_names: Vec::new() }))
                }
                Step::OwnerLine { line, who, add } => {
                    let (line, handle) = (self::line(line), handle(line, who, 0).address);
                    (member, if add { Command::AssistantContactAddOwnerLine(OwnerLineAdd { line, handle }) } else { Command::AssistantContactRemoveOwnerLine(OwnerLineRemove { line, handle }) })
                }
                Step::Preapprove { line, who, expires } => (
                    member,
                    Command::AssistantContactPreapprove(PreapprovalCreate {
                        id: None,
                        line: self::line(line),
                        handle: who.map(|who| handle(line, who, 0).address),
                        name_hint: Some("Someone".into()),
                        note: None,
                        expires_at: expires.then_some(self.w.now + 2 * MINUTE),
                        access: AccessChoice::preset(Tier::ReadOnly),
                        runs_at: Some(self.vm.clone()),
                    }),
                ),
                Step::Repoint { pre, who, extend } => {
                    let p = self.preapproval(pre)?;
                    let line = LINES.iter().position(|l| *l == p.line).unwrap_or(0) as u8;
                    (
                        member,
                        Command::AssistantContactUpdatePreapproval(PreapprovalUpdate {
                            preapproval: p.id,
                            handle: Some(who.map(|who| handle(line, who, 0).address)),
                            name_hint: None,
                            note: None,
                            expires_at: extend.then_some(Some(self.w.now + HOUR)),
                            access: None,
                            runs_at: None,
                        }),
                    )
                }
                Step::Revoke { pre } => (member, Command::AssistantContactRevokePreapproval(OnPreapproval { preapproval: self.preapproval(pre)?.id })),
                Step::Undo { back } => {
                    let mut entries: Vec<AuditEntry> = self.w.store.all::<AuditEntry>().unwrap().into_iter().filter(SqliteStore::audit_can_undo).collect();
                    entries.sort_by_key(|e| std::cmp::Reverse(e.rev));
                    let entry = entries.get(back as usize % entries.len().max(1))?.id.clone();
                    (member, Command::AssistantAuditUndo(AuditUndo { entry }))
                }
                Step::Pass => return None,
            })
        }
    }

    fn same(line: &str, a: &Address, b: &Address) -> bool {
        a.channel == line && b.channel == line && same_handle(&at(a.kind.as_deref().unwrap_or_default(), &a.address), &at(b.kind.as_deref().unwrap_or_default(), &b.address))
    }

    /// No two contacts reached at one handle on a line; no two live
    /// pre-approvals naming one.
    fn one_per_handle(w: &World, after: &str) {
        let contacts = w.store.all::<Contact>().unwrap();
        for (i, c) in contacts.iter().enumerate() {
            for d in &contacts[i + 1..] {
                for a in &c.addresses {
                    if let Some(b) = d.addresses.iter().find(|b| same(&a.channel, a, b)) {
                        panic!("after {after}: {} and {} are both reached at {} / {} on {}", c.name, d.name, a.address, b.address, a.channel);
                    }
                }
            }
        }
        let live: Vec<Preapproval> = w.store.all::<Preapproval>().unwrap().into_iter().filter(|p| p.live(w.now)).collect();
        for (i, p) in live.iter().enumerate() {
            for q in &live[i + 1..] {
                if let (Some(a), Some(b)) = (&p.handle, &q.handle) {
                    assert!(!(p.line == q.line && same_handle(a, b)), "after {after}: two live pre-approvals name {} / {} on {}", a.address, b.address, p.line);
                }
            }
        }
    }

    /// What a history did, to show it reaches what the invariant is about.
    #[derive(Default)]
    pub(super) struct Reach {
        pub(super) accepted: BTreeMap<&'static str, u32>,
        pub(super) refused_taken: BTreeMap<&'static str, u32>,
    }

    pub(super) fn run(steps: &[Step]) -> Reach {
        let mut lab = Lab::new();
        let mut reach = Reach::default();
        one_per_handle(&lab.w, "setup");
        for step in steps {
            if matches!(step, Step::Pass) {
                lab.w.pass(MINUTE);
            }
            if let Some((actor, command)) = lab.command(step) {
                let name = command.name();
                match lab.w.send(actor, command) {
                    Ok(_) => *reach.accepted.entry(name).or_default() += 1,
                    Err(refused) => {
                        let words = refused.to_string();
                        if words.contains("'s on") || words.contains("is yours on") || words.contains("already saved as") || words.contains("pre-approved on") {
                            *reach.refused_taken.entry(name).or_default() += 1;
                        }
                    }
                }
            }
            one_per_handle(&lab.w, &format!("{step:?}"));
        }
        reach
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 128,
        max_shrink_iters: 3000,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// One contact per handle on a line, and one live pre-approval, after
    /// every step of a random history of the Assistant's people.
    #[test]
    fn one_contact_per_handle_on_a_line_after_every_step_of_any_history(
        steps in proptest::collection::vec(one_contact_per_handle::step(), 1..80)
    ) {
        one_contact_per_handle::run(&steps);
    }
}

/// Those histories are not idle: across a fixed set of them, every path
/// that gives a handle is taken, and refused for a handle someone holds.
#[test]
fn the_handle_histories_reach_every_path_that_gives_a_handle() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let histories = proptest::collection::vec(one_contact_per_handle::step(), 60..80);
    let (mut accepted, mut refused) = (BTreeMap::<&str, u32>::new(), BTreeMap::<&str, u32>::new());
    for _ in 0..80 {
        let steps = histories.new_tree(&mut runner).expect("a history is drawn").current();
        let reach = one_contact_per_handle::run(&steps);
        for (name, n) in reach.accepted {
            *accepted.entry(name).or_default() += n;
        }
        for (name, n) in reach.refused_taken {
            *refused.entry(name).or_default() += n;
        }
    }
    println!("accepted: {accepted:?}\nrefused for a handle someone holds: {refused:?}");
    for name in [
        "assistant.contact.approve",
        "contact.add",
        "contact.update",
        "assistant.contact.update",
        "assistant.contact.add_owner_line",
        "assistant.contact.preapprove",
        "assistant.contact.update_preapproval",
        "assistant.audit.undo",
    ] {
        assert!(accepted.get(name).copied().unwrap_or(0) > 0, "{name} never accepted");
        assert!(refused.get(name).copied().unwrap_or(0) > 0, "{name} never refused for a handle someone holds");
    }
}
