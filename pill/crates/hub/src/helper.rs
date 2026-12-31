//! A thread an agent wants to start.
//!
//! A helper is a thread like any other, so the hub decides whether it may
//! start. The node holds the run and asks; the hub puts the question to the
//! record and answers with a grant, the helper's own token among it, or
//! with the refusal's reason, which goes back to the thread that asked as
//! its tool's error.
//!
//! A node asks the same way for any run one thread's agent starts in
//! another thread: a helper given a second task, or a thread the hub made
//! that another thread now writes to. For those the row is there already
//! and only room is asked for.
//!
//! Everything about the question is in this module, behind [`Decides`], the
//! record's side of it. [`ByRecord`] is that side with the record's
//! commands:
//!
//! - `hub.helper_wanted` for a helper there is no row of yet, asked with
//!   `no_queue`. The record makes its row under its parent with its first
//!   run started, or refuses with the reason and leaves no row: a role that
//!   may do more than the asking thread's, no room for it (its role, its
//!   place, its model, what it must reach), a project that is held. It is
//!   never queued: the thread that asked holds room of its own while its
//!   node holds the call, so waiting for room could wait forever;
//! - `hub.helper_wanted` again for a later task given to a helper the
//!   asking thread started before. The record checks the rule about roles
//!   again, and the task starts or waits in the queue like any turn;
//! - `hub.turn_wanted` for any other thread there is already, which asks
//!   for room alone.
//!
//! A later run that waits in the queue is told so, the third answer, and
//! the node is given leave if the record starts it. Today's node never
//! waits for room: it withdraws the question at once, as it does when the
//! turn that asked ends, and the hub gives the run's place in the queue up
//! unless the thread waits there for its own messages too. One that has
//! stopped waiting by the time leave comes refuses it, and the room is
//! given back.

use std::future::Future;

use pill_proto::command::{HelperWanted, TurnWanted};
use pill_proto::wire::{HelperFrame, HelperGrant, HelperQueued, HelperRefusal, HubFrame};
use pill_proto::{Capacity, Command, Millis, NodeId, Output, ParentAs, Rejected, Thread, ThreadId, ThreadState};

use pill_record::{SqliteStore, StoreError};

use crate::record::Record;
use crate::tokens::Tokens;

/// What a node asks before a run one thread's agent starts in another.
#[derive(Clone, Debug, PartialEq)]
pub struct HelperAsk {
    pub node: NodeId,
    /// The thread that is to run: a new helper by the id the node proposes
    /// for it, or a thread there is already.
    pub thread: ThreadId,
    /// The thread whose agent started it.
    pub parent: ThreadId,
    pub title: String,
    pub harness: String,
    pub model: Option<String>,
    /// The role asked for, by name, if the agent's tool gave one.
    pub role: Option<String>,
    /// When the node asked. It names the question: asked again after a
    /// reconnect, it is the same question.
    pub at: Millis,
    /// Whether `parent` is in an Isolated VM of `caller_node`'s, as the hub
    /// weighs what it sent there and what that machine says
    /// (`Runner::caller_of`): [`HelperWanted::caller_in_vm`].
    pub caller_in_vm: Option<bool>,
    /// The paired machine that asks: [`HelperWanted::caller_node`].
    pub caller_node: Option<NodeId>,
}

impl HelperAsk {
    /// What `frame` asks. Nothing it says of an Isolated VM is taken here:
    /// that is the runner's to weigh.
    pub fn from_frame(node: &NodeId, frame: &HelperFrame) -> HelperAsk {
        HelperAsk {
            node: node.clone(),
            thread: frame.thread.clone(),
            parent: frame.parent.clone(),
            title: frame.title.clone(),
            harness: frame.harness.clone(),
            model: frame.model.clone(),
            role: frame.role.clone(),
            at: frame.at,
            caller_in_vm: None,
            caller_node: None,
        }
    }
}

/// What the record decided.
#[derive(Clone, Debug, PartialEq)]
pub struct Decided {
    /// The thread as the hub knows it.
    pub thread: ThreadId,
    pub model: Option<String>,
    /// Its run waits in the queue, and for what: leave is given if the
    /// record starts it while its node still asks.
    pub waits: Option<String>,
}

/// What a run waits for, in words for the thread that asked.
fn waits_for(capacity: &Capacity) -> String {
    match capacity {
        Capacity::Role { .. } => "its role has as many threads running as it may".to_owned(),
        Capacity::Place { .. } => "the place it runs at has no room".to_owned(),
        Capacity::Sandbox { .. } => "as many cloud sandboxes are awake as may be".to_owned(),
        Capacity::Model { model } => format!("its model, {model}, is not up"),
        Capacity::Reach { needs, .. } => format!("no {} reaches its project or compartment", needs.as_str()),
        _ => "what it needs has no room".to_owned(),
    }
}

/// Why a thread in an Isolated VM is refused a run in one that is no helper of
/// its own.
pub(crate) const VM_STARTS_ITS_OWN: &str = "the thread that asked runs in an Isolated VM: it starts runs only in helpers of its own";

/// Whether `row` is a helper `parent` started.
pub(crate) fn is_helper_of(row: &Thread, parent: &ThreadId) -> bool {
    row.parent.as_ref().is_some_and(|under| under.thread == *parent && under.parent_as == ParentAs::Helper)
}

/// Why the record refused a helper run, in words for the thread that asked.
/// Keeps `Capacity::Reach` refusals free of compartment and project names,
/// matching [`waits_for`].
fn refusal_reason(rejected: Rejected) -> String {
    match rejected {
        Rejected::Full { capacity: capacity @ Capacity::Reach { .. }, .. } => waits_for(&capacity),
        other => other.to_string(),
    }
}

/// The hub's answer to the node.
#[derive(Clone, Debug, PartialEq)]
pub enum HelperAnswer {
    Granted {
        /// The thread as the node named it, so the node knows which run to
        /// let go.
        asked: ThreadId,
        /// The thread as the hub knows it.
        thread: ThreadId,
        /// The thread's own token: its model requests are counted and bound
        /// as its own, not as its parent's.
        token: String,
        model: Option<String>,
        quiet_after_ms: Option<u64>,
    },
    Refused {
        asked: ThreadId,
        /// Goes back to the thread that asked as its tool's error.
        reason: String,
    },
    /// The run waits in the queue like any thread's turn. The node is told
    /// so; today's node withdraws the question at once.
    Waits {
        asked: ThreadId,
        /// The thread as the hub knows it.
        thread: ThreadId,
        /// What it waits for.
        reason: String,
    },
}

impl HelperAnswer {
    /// The frame that tells the node. Its id is made from the question, so
    /// the same answer sent twice is taken once.
    pub fn frame(&self, at: Millis) -> Option<HubFrame> {
        match self {
            HelperAnswer::Granted { asked, thread, token, model, quiet_after_ms } => Some(HubFrame::HelperGranted(HelperGrant {
                id: format!("helper:{asked}:{at}"),
                helper: asked.clone(),
                thread: thread.clone(),
                token: token.clone(),
                model: model.clone(),
                harness: None,
                quiet_after_ms: *quiet_after_ms,
                // The runner says it as the record has it when it sends
                // the frame (`Runner::said_reads_only`).
                reads_only: None,
            })),
            HelperAnswer::Refused { asked, reason } => Some(HubFrame::HelperRefused(HelperRefusal {
                id: format!("helper-no:{asked}:{at}"),
                helper: asked.clone(),
                reason: reason.clone(),
            })),
            HelperAnswer::Waits { asked, reason, .. } => Some(HubFrame::HelperQueued(HelperQueued {
                id: format!("helper-queued:{asked}:{at}"),
                helper: asked.clone(),
                reason: reason.clone(),
            })),
        }
    }
}

/// Why the harness of `parent` may start no run beside itself, if it may
/// not: a contact's that runs only isolated
/// ([`crate::targets::requires_isolation`]), in a session not known to be
/// isolated, or anywhere but in a cloud sandbox (`in_sandbox`: it asks over
/// one's link). An Isolated VM takes one run at a time, so what is started
/// from one would run on its machine. Whatever thread is to run: a new
/// helper, one started before, or another the hub made. The record judges a
/// helper again as it takes it.
pub fn exposed(store: &SqliteStore, parent: &Thread, in_sandbox: bool) -> Result<Option<String>, StoreError> {
    if !crate::targets::requires_isolation(store, parent)? {
        return Ok(None);
    }
    Ok(match (parent.runs_isolated(), in_sandbox) {
        (false, _) => Some(pill_record::CONTACT_NOT_ISOLATED.to_owned()),
        (true, false) => Some(HELPERS_NOT_ISOLATED.to_owned()),
        (true, true) => None,
    })
}

/// Why a contact that runs only isolated is started no helper from an
/// Isolated VM.
pub const HELPERS_NOT_ISOLATED: &str = "this contact runs only in an isolated VM or sandbox, and an Isolated VM takes one run at a time: a helper for them starts only in a sandbox";

/// The record's side of the question.
pub trait Decides {
    /// Makes the helper's row if it has none and takes room for its run,
    /// or says why not. A refusal leaves nothing running and nothing queued.
    /// A later run that finds no room waits in the queue.
    fn decide(&self, ask: &HelperAsk) -> impl Future<Output = Result<Decided, String>> + Send;
}

/// Asks the record: the run it started, whose leave is still to be given
/// ([`leave`]), or else what the node is told of one that is refused, or that
/// waits. No token is made here: the runner may refuse the leave yet.
pub async fn started<D: Decides>(ask: &HelperAsk, record: &D) -> Result<Decided, HelperAnswer> {
    match record.decide(ask).await {
        Ok(Decided { thread, waits: Some(reason), .. }) => Err(HelperAnswer::Waits { asked: ask.thread.clone(), thread, reason }),
        Ok(decided) => Ok(decided),
        Err(reason) => Err(HelperAnswer::Refused { asked: ask.thread.clone(), reason }),
    }
}

/// Leave for a run the record has started, at once or once its turn in the
/// queue has come: the thread's own token among it, made where it has none.
/// Asked for only once the run may have leave (`Runner::grant`).
pub fn leave(
    ask: &HelperAsk,
    thread: &ThreadId,
    model: Option<String>,
    tokens: &Tokens,
    now: Millis,
    quiet_after_ms: Option<u64>,
) -> Result<HelperAnswer, String> {
    match tokens.for_thread(thread, now) {
        Ok(token) => Ok(HelperAnswer::Granted { asked: ask.thread.clone(), thread: thread.clone(), token, model, quiet_after_ms }),
        Err(err) => Err(format!("the hub could not make its token: {err}")),
    }
}

/// The record's side, with the record's commands.
pub struct ByRecord<'a> {
    pub record: &'a Record,
}

impl ByRecord<'_> {
    async fn thread(&self, thread: &ThreadId) -> Result<Option<Thread>, String> {
        let id = thread.clone();
        self.record.read(move |store| store.find::<Thread>(id.as_str())).await.map_err(|err| err.to_string())
    }

    /// Whether `ask.parent` asks from an Isolated VM, or may, as the hub says it
    /// and the record has it ([`pill_record::SqliteStore::asks_from_vm`]).
    async fn asks_from_vm(&self, ask: &HelperAsk) -> Result<bool, String> {
        let (parent, in_vm, node) = (ask.parent.clone(), ask.caller_in_vm, ask.caller_node.clone());
        self.record
            .read(move |store| store.asks_from_vm(&parent, in_vm, node.as_ref()))
            .await
            .map_err(|err| format!("whether the thread that asked runs in an Isolated VM could not be read: {err}"))
    }
}

impl Decides for ByRecord<'_> {
    async fn decide(&self, ask: &HelperAsk) -> Result<Decided, String> {
        let Some(known) = self.thread(&ask.thread).await? else {
            // A helper there is no row of: the record makes it, running, or
            // refuses and leaves nothing. With no room it is refused, not
            // queued: the thread that asked holds room while it waits.
            let wanted = Command::HubHelperWanted(HelperWanted {
                id: Some(ask.thread.clone()),
                parent: ask.parent.clone(),
                title: ask.title.clone(),
                role: None,
                role_name: ask.role.clone(),
                harness: Some(ask.harness.clone()).filter(|harness| !harness.trim().is_empty()),
                model: ask.model.clone(),
                item: None,
                no_queue: true,
                wait_mode: None,
                caller_in_vm: ask.caller_in_vm,
                caller_node: ask.caller_node.clone(),
            });
            let made = self.record.hub(format!("helper:{}", ask.thread), wanted).await.map_err(refusal_reason)?;
            let thread = match made.output {
                Output::Created { row } => ThreadId::parse(&row.id).map_err(|err| err.to_string())?,
                // Queued all the same (a record that does not know
                // `no_queue`): it starts when there is room.
                Output::Queued { waits_for: capacity, .. } => {
                    let model = self.thread(&ask.thread).await?.and_then(|row| row.model).or_else(|| ask.model.clone());
                    return Ok(Decided { thread: ask.thread.clone(), model, waits: Some(waits_for(&capacity)) });
                }
                other => return Err(format!("the record made no row for it: {other:?}")),
            };
            // The model the record says it runs on, or else the one it was
            // started on.
            let model = self.thread(&thread).await?.and_then(|row| row.model).or_else(|| ask.model.clone());
            return Ok(Decided { thread, model, waits: None });
        };
        // A thread there is already: this run asks for room, like any turn.
        let its_helper = is_helper_of(&known, &ask.parent);
        // Nothing would hold a thread that is not its helper in the VM its
        // harness would run it in, and the turn wanted for one names no parent
        // for the record to weigh: so it is asked here, whatever the machine
        // says or leaves unsaid.
        if !its_helper && self.asks_from_vm(ask).await? {
            return Err(VM_STARTS_ITS_OWN.into());
        }
        // An archived one is refused here, unless it is the asking thread's
        // own helper: the record brings that one back if it was settled
        // with its parent, and refuses one settled any other way.
        if known.state == ThreadState::Archived && !its_helper {
            return Err("the thread is archived".into());
        }
        let model = known.model.clone().or_else(|| ask.model.clone());
        let room = if its_helper {
            // A later task for a helper the asking thread started: asked
            // for as its first run was, so the rule about roles is checked
            // again.
            let wanted = Command::HubHelperWanted(HelperWanted {
                id: Some(ask.thread.clone()),
                parent: ask.parent.clone(),
                title: ask.title.clone(),
                role: None,
                role_name: ask.role.clone(),
                harness: None,
                model: None,
                item: None,
                no_queue: false,
                wait_mode: None,
                caller_in_vm: ask.caller_in_vm,
                caller_node: ask.caller_node.clone(),
            });
            self.record.hub(format!("helper:{}:{}", ask.thread, ask.at), wanted).await
        } else {
            let wanted = Command::HubTurnWanted(TurnWanted { thread: ask.thread.clone(), person_waiting: false, move_up_only_if_queued: false });
            self.record.hub(format!("turn-wanted:{}:helper:{}", ask.thread, ask.at), wanted).await
        };
        // The model the record says it runs on now, as for a new helper:
        // a turn that starts may have given it one (a helper made before
        // its harness needed a model).
        let model = match &room {
            Ok(_) => self.thread(&ask.thread).await?.and_then(|row| row.model).or(model),
            Err(_) => model,
        };
        match room.map(|applied| applied.output) {
            // Running already: this run goes on in the room it has.
            Ok(Output::Started | Output::Skipped { .. }) => Ok(Decided { thread: ask.thread.clone(), model, waits: None }),
            // No room now: it waits in the queue like any thread's turn.
            Ok(Output::Queued { waits_for: capacity, .. }) => {
                Ok(Decided { thread: ask.thread.clone(), model, waits: Some(waits_for(&capacity)) })
            }
            Ok(Output::Blocked { .. }) => Err("an ask of its own is open and blocks it".into()),
            Ok(_) => Err("the record gave no answer about room".into()),
            Err(rejected) => Err(refusal_reason(rejected)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::Keys;
    use pill_gateway::hub::Whose;
    use pill_proto::{IdGen, NamedBy, Revision, ThreadOrigin};
    use std::sync::Arc;

    /// Stands in for the record: grants, or refuses with a reason.
    struct StandIn(Result<(), &'static str>);

    impl Decides for StandIn {
        async fn decide(&self, ask: &HelperAsk) -> Result<Decided, String> {
            match self.0 {
                Ok(()) => Ok(Decided { thread: ask.thread.clone(), model: ask.model.clone(), waits: None }),
                Err(reason) => Err(reason.to_owned()),
            }
        }
    }

    fn tokens(name: &str) -> (Tokens, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-hub-helper-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        (Tokens::load(keys).unwrap(), dir)
    }

    fn row(id: &ThreadId) -> Thread {
        Thread {
            target: None,
            source: None,
            id: id.clone(),
            project: None,
            title: "t".into(),
            named_by: NamedBy::Hive,
            title_by_hub: false,
            ask: None,
            role: None,
            model: None,
            harness: None,
            chosen: false,
            follows_assistant: None,
            handoff: None,
            effort: None,
            place: None,
            node: None,
            state: ThreadState::Asleep,
            account: None,
            origin: ThreadOrigin::Import { from: "a test".into() },
            parent: None,
            outcomes: Vec::new(),
            queued: Vec::new(),
            sent_with: Default::default(),
            handle: String::new(),
            hue: 0,
            context: None,
            pinned: false,
            rank: None,
            bumped_rev: None,
            snoozed_until: None,
            last_seq: 0,
            last_line: String::new(),
            last_at: None,
            holds_work: false,
            holds_work_drains: false,
            rotation: Default::default(),
            settle_after_at: None,
            no_auto_settle: false,
            prompt_cache_ttl: None,
            pinned_place: None,
            paths: Vec::new(),
            turn: None,
            turn_by: None,
            joined_at: None,
            last_member_at: None,
            granted_models: Vec::new(),
            cut_for: None,
            last_turn: None,
            wait_cancelled_at: None,
            quiet: None,
            peer_questions: Vec::new(),
            running_since: None,
            turn_message: None,
            turn_unsaid: false,
            versions: Vec::new(),
            folder: None,
            shares_folder: false,
        waiting_on: None,
        node_paths: Vec::new(),
        granted_paths: Vec::new(),
        waits_on_helpers: Vec::new(),
        helper_wait_mode: pill_proto::HelperWaitMode::Each,
        helper_wait_indefinite: false,
        helper_wait_armed: false,
        forked_from_seq: None,
        helper_answers_pending: Vec::new(),
        helper_answers_pending_directed: Vec::new(),
        helper_wake_on_blocked: false,
        helper_wait_until: None,
        settlement: None,
        helper_turns_told: Vec::new(),
        helper_blocks_told: Vec::new(),
        project_setup: false,
        helper_of_turn: None,
        sandbox_status: None,
        lease_wait: None,
        turn_in_sandbox: false,
        placed_by: None,
        sandbox_provider: None,
        sandbox_image: None,
        turn_sandbox_provider: None,
        turn_sandbox_workspace: None,
        turn_in_vm: false,
        turn_off_machines: None,
        turn_placed_in_vm: None,
        turn_vm_host: None,
        turn_vm_marked: false,
        turn_node: None,
        turn_tried: Vec::new(),
        turn_isolated: false,
        session_isolated: false,
        turn_routine: None,
        turn_routine_run: None,
        routine_runs: Default::default(),
        from_routine_turn: None,
        routine_hold: None,
        granted_threads: Vec::new(),
        let_go_turn: None,
        local_key: false,
        reply_on: None,
        turn_reply_on: None,
        peer_turn: false,
        heard: Vec::new(),
        sent: Vec::new(),
        reply_sent: None,
        wrote_to: Vec::new(),
        integration_choices: Vec::new(),
        vm_network: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
            assistant: None,
            runs_at: None,
            directed_by: None,
            speed: None,
        }
    }

    #[tokio::test]
    async fn a_helper_that_is_granted_gets_a_token_of_its_own() {
        let (tokens, dir) = tokens("granted");
        let mut ids = IdGen::new();
        let (parent, helper): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let parents_token = tokens.for_thread(&parent, 1).unwrap();
        let ask = HelperAsk {
            node: ids.id(1),
            thread: helper.clone(),
            parent: parent.clone(),
            title: "Looks one thing up".into(),
            harness: "a-harness".into(),
            model: Some("a-model".into()),
            role: None,
            at: 2,
            caller_in_vm: None,
            caller_node: None,
        };
        let decided = started(&ask, &StandIn(Ok(()))).await.unwrap();
        assert!(!tokens.has(&helper), "none is made until it is given leave");
        let answer = leave(&ask, &decided.thread, decided.model, &tokens, 3, Some(90_000)).unwrap();
        let HelperAnswer::Granted { asked, thread, token, model, quiet_after_ms } = answer.clone() else {
            panic!("not granted: {answer:?}");
        };
        assert_eq!((asked, thread.clone()), (helper.clone(), helper.clone()));
        assert_eq!((model.as_deref(), quiet_after_ms), (Some("a-model"), Some(90_000)));
        assert_ne!(token, parents_token, "a helper's requests are not counted as its parent's");
        // The node is told with the token among it.
        match answer.frame(ask.at) {
            Some(HubFrame::HelperGranted(grant)) => {
                assert_eq!((grant.helper, grant.thread, grant.token), (helper.clone(), helper.clone(), token.clone()));
            }
            other => panic!("{other:?}"),
        }
        // The gateway is told the token is the helper's, once its row is known.
        tokens.seat(&row(&helper), crate::reach::SeatReach::default());
        match tokens.whose_now(&token) {
            Whose::Thread(seat) => assert_eq!(seat.thread, helper),
            other => panic!("{other:?}"),
        }
        // Asked again, the answer is the same grant.
        let decided = started(&ask, &StandIn(Ok(()))).await.unwrap();
        let again = leave(&ask, &decided.thread, decided.model, &tokens, 4, Some(90_000)).unwrap();
        assert!(matches!(&again, HelperAnswer::Granted { token: second, .. } if *second == token));
        assert_eq!(again.frame(ask.at), answer.frame(ask.at));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_helper_that_is_refused_is_told_why_and_gets_no_token() {
        let (tokens, dir) = tokens("refused");
        let mut ids = IdGen::new();
        let (parent, helper): (ThreadId, ThreadId) = (ids.id(1), ids.id(1));
        let ask = HelperAsk {
            node: ids.id(1),
            thread: helper.clone(),
            parent,
            title: String::new(),
            harness: "a-harness".into(),
            model: None,
            role: Some("a role that may do more".into()),
            at: 2,
            caller_in_vm: None,
            caller_node: None,
        };
        let why = "its role may do more than the role of the thread that asks";
        let answer = started(&ask, &StandIn(Err(why))).await.expect_err("refused");
        assert_eq!(answer, HelperAnswer::Refused { asked: helper.clone(), reason: why.into() });
        match answer.frame(ask.at) {
            Some(HubFrame::HelperRefused(refusal)) => assert_eq!((refusal.helper, refusal.reason.as_str()), (helper.clone(), why)),
            other => panic!("{other:?}"),
        }
        // No token was made for it: nothing of a refused helper is left.
        assert!(!tokens.has(&helper));
        assert_eq!(tokens.thread_of("a token nobody made"), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// [`ByRecord`] against a record of its own.
#[cfg(test)]
mod by_record_tests {
    use super::*;
    use crate::clock::ManualClock;
    use pill_proto::command::{
        AccountAdd, CompartmentCreate, HarnessAdd, HarnessSet, ModelAdd, ModelStateSet, OnThread, ProjectCreate, ProjectSetCompartment, SetAutoSettle,
        SetDefaultModel, ThreadCreate,
    };
    use pill_proto::{AccountKind, Actor, CompartmentId, Envelope, HarnessName, MemberId, ModelNames, ModelState, ProjectId, ReachNeeds, Serves};
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc;

    struct World {
        dir: std::path::PathBuf,
        record: Record,
        clock: Arc<ManualClock>,
        owner: MemberId,
        n: AtomicUsize,
        _transcripts: crate::transcripts::Transcripts,
    }

    impl World {
        fn new(name: &str) -> World {
            let dir = std::env::temp_dir().join(format!("pill-hub-helper-record-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let clock = Arc::new(ManualClock::at(1_800_000_000_000));
            let path = dir.join("record.db");
            let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
            let (tx, _rx) = mpsc::unbounded_channel();
            let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
            let transcripts =
                crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
            let record =
                Record::open(&path, transcripts.said().unwrap(), clock.clone(), tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS)
                    .unwrap();
            World { dir, record, clock, owner, n: AtomicUsize::new(0), _transcripts: transcripts }
        }

        fn id(&self) -> String {
            format!("test-{}", self.n.fetch_add(1, Ordering::SeqCst))
        }

        async fn member(&self, command: Command) -> Output {
            let envelope = Envelope::new(self.id(), Actor::Member { member: self.owner.clone() }, command);
            self.record.apply(envelope).await.unwrap_or_else(|err| panic!("{err:?}")).output
        }

        async fn hub(&self, command: Command) -> Output {
            self.record.hub(self.id(), command).await.unwrap_or_else(|err| panic!("{err:?}")).output
        }

        async fn harness(&self, name: &str, settings: &[(&str, &str)]) {
            let settings: BTreeMap<String, String> = settings.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
            self.member(Command::HarnessAdd(HarnessAdd { name: name.into(), icon: None, version: "1".into(), from: String::new(), settings, available: false }))
                .await;
        }

        async fn thread(&self, id: &ThreadId) -> Thread {
            ByRecord { record: &self.record }.thread(id).await.unwrap().unwrap()
        }
    }

    fn made(output: Output) -> ThreadId {
        match output {
            Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
            other => panic!("nothing was made: {other:?}"),
        }
    }

    /// A helper made before its harness needed a model is given one by its
    /// next task's turn, and the grant names the model the record gave it,
    /// read after the record ran, not the none its row had before.
    #[tokio::test]
    async fn a_later_task_names_the_model_its_turn_was_given() {
        let w = World::new("later-task");
        w.harness("claude-code", &[("env.ANTHROPIC_BASE_URL", "{address}")]).await;
        w.harness("antigravity", &[]).await;
        let sign_in = |name: &str, provider: &str, models: &[&str]| {
            Command::AccountAdd(AccountAdd {
                name: name.into(),
                provider: provider.into(),
                kind: AccountKind::SignIn,
                plan: "Pro".into(),
                format: "messages".into(),
                address: "https://models.example".into(),
                credential: String::new(),
                key_in: None,
                models: models.iter().map(|m| ((*m).to_owned(), String::new())).collect(),
                billed_by_use: false,
                serves: Serves::Any,
                key: None,
            })
        };
        w.member(sign_in("Claude", "claude", &["claude-zeta"])).await;
        w.member(sign_in("Antigravity", "google-antigravity", &["a-gemini"])).await;
        // A parent, running.
        let create = ThreadCreate {
            target: None,
            id: None,
            project: None,
            title: "The parent".into(),
            ask: None,
            role: None,
            model: Some("a-gemini".into()),
            harness: Some("antigravity".into()),
            place: None,
            anywhere: false,
            paths: Vec::new(),
            origin: None,
            parent: None,
            outcomes: Vec::new(),
            short_desc: None,
            focus_paths: Vec::new(),
            folder: None,
            effort: None,
            claim_item: None,
            worktree: None,
            claim_lease_ms: None,
            expected_holder_role: None,
            sandbox_image: None,
            first_message: None,
            speed: None,
            source: None,
            handoff: None,
            handoff_post: None,
        };
        let parent = made(w.member(Command::ThreadCreate(create)).await);
        assert_eq!(w.hub(Command::HubTurnWanted(TurnWanted { thread: parent.clone(), person_waiting: false, move_up_only_if_queued: false })).await, Output::Started);
        // Its helper in Claude Code, which fills in no model yet: it has none.
        let decides = ByRecord { record: &w.record };
        let mut ids = pill_proto::IdGen::new();
        let helper: ThreadId = ids.id(1);
        let ask = HelperAsk {
            node: ids.id(1),
            thread: helper.clone(),
            parent: parent.clone(),
            title: "A helper".into(),
            harness: "claude-code".into(),
            model: None,
            role: None,
            at: 2,
            caller_in_vm: None,
            caller_node: None,
        };
        let first = decides.decide(&ask).await.unwrap();
        assert_eq!((first.thread.clone(), first.model.clone()), (helper.clone(), None));
        w.hub(Command::HubTurnEnded(OnThread { thread: helper.clone() })).await;
        // Claude Code fills in a model from now on, and has a default.
        let settings = BTreeMap::from([("env.ANTHROPIC_MODEL".to_owned(), "{model}".to_owned())]);
        w.member(Command::HarnessSet(HarnessSet { harness: "claude-code".into(), settings })).await;
        w.member(Command::WorkspaceSetDefaultModel(SetDefaultModel { model: "claude-zeta".into(), harness: Some("claude-code".into()), effort: None, speed: None }))
            .await;
        // Its next task: the turn starts on the default, and the grant says so.
        let later = HelperAsk { at: 3, ..ask };
        let decided = decides.decide(&later).await.unwrap();
        assert_eq!(decided.model.as_deref(), Some("claude-zeta"));
        assert_eq!(w.thread(&helper).await.model.as_deref(), Some("claude-zeta"));
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    fn create(title: &str, harness: Option<&str>, model: Option<&str>) -> Command {
        Command::ThreadCreate(ThreadCreate {
            target: None,
            id: None,
            project: None,
            title: title.into(),
            ask: None,
            role: None,
            model: model.map(str::to_owned),
            harness: harness.map(str::to_owned),
            place: None,
            anywhere: false,
            paths: Vec::new(),
            origin: None,
            parent: None,
            outcomes: Vec::new(),
            short_desc: None,
            focus_paths: Vec::new(),
            folder: None,
            effort: None,
            claim_item: None,
            worktree: None,
            claim_lease_ms: None,
            expected_holder_role: None,
            sandbox_image: None,
            first_message: None,
            speed: None,
            source: None,
            handoff: None,
            handoff_post: None,
        })
    }

    /// A world with a running parent and its helper, whose first task's
    /// turn has ended: the parent, the helper and the helper's ask.
    async fn parent_and_helper(w: &World) -> (ThreadId, ThreadId, HelperAsk) {
        w.harness("claude-code", &[("env.ANTHROPIC_BASE_URL", "{address}")]).await;
        w.harness("antigravity", &[]).await;
        for (name, provider, model) in [("Claude", "claude", "claude-zeta"), ("Antigravity", "google-antigravity", "a-gemini")] {
            w.member(Command::AccountAdd(AccountAdd {
                name: name.into(),
                provider: provider.into(),
                kind: AccountKind::SignIn,
                plan: "Pro".into(),
                format: "messages".into(),
                address: "https://models.example".into(),
                credential: String::new(),
                key_in: None,
                models: [(model.to_owned(), String::new())].into_iter().collect(),
                billed_by_use: false,
                serves: Serves::Any,
                key: None,
            }))
            .await;
        }
        let parent = made(w.member(create("The parent", Some("antigravity"), Some("a-gemini"))).await);
        assert_eq!(w.hub(Command::HubTurnWanted(TurnWanted { thread: parent.clone(), person_waiting: false, move_up_only_if_queued: false })).await, Output::Started);
        let mut ids = pill_proto::IdGen::new();
        let helper: ThreadId = ids.id(1);
        let ask = HelperAsk {
            node: ids.id(1),
            thread: helper.clone(),
            parent: parent.clone(),
            title: "A helper".into(),
            harness: "claude-code".into(),
            model: None,
            role: None,
            at: 2,
            caller_in_vm: None,
            caller_node: None,
        };
        let first = ByRecord { record: &w.record }.decide(&ask).await.unwrap();
        assert_eq!(first.thread, helper);
        w.hub(Command::HubTurnEnded(OnThread { thread: helper.clone() })).await;
        (parent, helper, ask)
    }

    /// The thread's row, once `done` holds of it (the record's tick runs
    /// apart from its commands).
    async fn until(w: &World, thread: &ThreadId, what: &str, done: impl Fn(&Thread) -> bool) -> Thread {
        for _ in 0..200 {
            let row = w.thread(thread).await;
            if done(&row) {
                return row;
            }
            w.record.tick();
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("{what}: {:?}", w.thread(thread).await.state);
    }

    /// A helper auto-settled with its parent is brought back by its
    /// parent's next task through the hub, which does not stop it as an
    /// archived thread.
    #[tokio::test]
    async fn a_later_task_brings_back_a_helper_settled_with_its_parent() {
        let w = World::new("settled-with-parent");
        let (parent, helper, ask) = parent_and_helper(&w).await;
        w.member(Command::WorkspaceSetAutoSettle(SetAutoSettle { after_ms: Some(60_000) })).await;
        w.hub(Command::HubTurnEnded(OnThread { thread: parent.clone() })).await;
        // Quiet for longer than the inactivity: the sweep settles both.
        w.clock.advance(2 * 60 * 60 * 1000);
        until(&w, &parent, "the parent auto-settled", |row| row.state == ThreadState::Archived).await;
        until(&w, &helper, "its helper settled with it", |row| row.state == ThreadState::Archived).await;
        // Its parent running again, with its helper left settled, as on a
        // record from before helpers came back with their parent.
        let raw = rusqlite::Connection::open(w.dir.join("record.db")).unwrap();
        raw.execute(
            "UPDATE r_thread SET state = 'running', body = json_set(body, '$.state', 'running') WHERE id = ?1",
            [parent.as_str()],
        )
        .unwrap();
        drop(raw);
        assert_eq!(w.thread(&parent).await.state, ThreadState::Running);

        let later = HelperAsk { at: 3, ..ask };
        let decided = ByRecord { record: &w.record }.decide(&later).await.expect("granted");
        assert_eq!(decided.thread, helper);
        assert_ne!(w.thread(&helper).await.state, ThreadState::Archived, "brought back for the task");
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// One settled by hand is refused, by the record; an archived thread
    /// that is not the asking thread's helper is refused by the hub.
    #[tokio::test]
    async fn an_archived_helper_settled_by_hand_or_another_thread_is_refused() {
        let w = World::new("settled-by-hand");
        let (parent, helper, ask) = parent_and_helper(&w).await;
        w.member(Command::ThreadArchive(OnThread { thread: helper.clone() })).await;
        let decides = ByRecord { record: &w.record };
        let refused = decides.decide(&HelperAsk { at: 3, ..ask.clone() }).await.expect_err("it stays settled");
        assert!(refused.contains("the thread is archived"), "{refused}");
        assert_eq!(w.thread(&helper).await.state, ThreadState::Archived);

        // Another thread, not this parent's helper, archived.
        let other = made(w.member(create("Not its helper", Some("claude-code"), None)).await);
        w.member(Command::ThreadArchive(OnThread { thread: other.clone() })).await;
        let refused = decides.decide(&HelperAsk { thread: other.clone(), at: 4, ..ask }).await.expect_err("an archived thread");
        assert_eq!(refused, "the thread is archived");
        assert_eq!(w.thread(&parent).await.state, ThreadState::Running);
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// A thread in an Isolated VM starts nothing in a thread that is no helper
    /// of its: refused here, no turn wanted. With nothing said of a VM, or said
    /// to be in none, room is asked for as ever.
    #[tokio::test]
    async fn one_in_a_vm_starts_nothing_in_a_thread_that_is_no_helper_of_its() {
        let w = World::new("vm-not-its-helper");
        let (_, _, ask) = parent_and_helper(&w).await;
        let other = made(w.member(create("Not its helper", Some("claude-code"), Some("claude-zeta"))).await);
        let decides = ByRecord { record: &w.record };
        let asks = |at, caller_in_vm| HelperAsk { thread: other.clone(), at, caller_in_vm, caller_node: Some(ask.node.clone()), ..ask.clone() };
        let before = w.thread(&other).await;
        assert_eq!(decides.decide(&asks(3, Some(true))).await.expect_err("from a VM"), VM_STARTS_ITS_OWN);
        assert_eq!(w.thread(&other).await.rev, before.rev, "nothing is written of it");
        for (at, said) in [(4, Some(false)), (5, None)] {
            assert_eq!(decides.decide(&asks(at, said)).await.expect("as ever").thread, other, "{said:?}");
            assert_eq!(w.thread(&other).await.state, ThreadState::Running, "{said:?}");
        }
        // One that asks which the record does not have may be in a VM.
        for (at, said) in [(6, Some(false)), (7, None)] {
            let gone = HelperAsk { parent: pill_proto::IdGen::new().id(9), ..asks(at, said) };
            assert_eq!(decides.decide(&gone).await.expect_err("one not there"), VM_STARTS_ITS_OWN, "{said:?}");
        }
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    // ------------------------------------------- reach refusals, masked

    /// Names a test's walls use: none may reach the thread that asked.
    const LEAKS: [&str; 4] = ["Client A", "vault", "Spring launch", "cmp_"];

    fn refused_without_names(reason: &str, what: &str) {
        for word in LEAKS {
            assert!(!reason.contains(word), "{what}: names {word:?}: {reason:?}");
        }
    }

    fn project_create(name: &str) -> Command {
        Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None })
    }

    fn row_id(output: Output) -> String {
        match output {
            Output::Created { row } => row.id,
            other => panic!("nothing was made: {other:?}"),
        }
    }

    fn create_in(project: &ProjectId, title: &str) -> Command {
        let Command::ThreadCreate(mut create) = create(title, Some("claude-code"), None) else { unreachable!() };
        create.project = Some(project.clone());
        Command::ThreadCreate(create)
    }

    /// A parent that straddles a sealed wall: Spring launch's thread (an
    /// open project) under a root in Client A (sealed in `Client A vault`),
    /// running, as a damaged or older record may hold it. Places none, so
    /// none reaches it, and a helper it asks for would straddle too.
    async fn straddling_parent(w: &World) -> ThreadId {
        w.harness("claude-code", &[("env.ANTHROPIC_BASE_URL", "{address}")]).await;
        let client_a = ProjectId::parse(&row_id(w.member(project_create("Client A")).await)).unwrap();
        let vault = CompartmentId::parse(&row_id(
            w.member(Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A vault".into(), sealed: true })).await,
        ))
        .unwrap();
        w.member(Command::ProjectSetCompartment(ProjectSetCompartment { project: client_a.clone(), compartment: Some(vault) })).await;
        let launch = ProjectId::parse(&row_id(w.member(project_create("Spring launch")).await)).unwrap();
        let root = made(w.member(create_in(&client_a, "Sealed root")).await);
        let parent = made(w.member(create_in(&launch, "Open child")).await);
        let raw = rusqlite::Connection::open(w.dir.join("record.db")).unwrap();
        let under = serde_json::to_string(&pill_proto::ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper }).unwrap();
        let changed = raw
            .execute(
                "UPDATE r_thread SET state = 'running', body = json_set(json_set(body, '$.parent', json(?1)), '$.state', 'running') WHERE id = ?2",
                [under.as_str(), parent.as_str()],
            )
            .unwrap();
        assert_eq!(changed, 1);
        drop(raw);
        let row = w.thread(&parent).await;
        assert_eq!((row.state, row.parent.map(|p| p.thread)), (ThreadState::Running, Some(root)), "the premise: a running straddler");
        parent
    }

    /// The straddler asks for a new helper (`no_queue`): the record refuses
    /// it for want of `needs`, the hub says so with no compartment or
    /// project named, and no helper row is left.
    async fn asks_and_is_refused(w: &World, parent: &ThreadId, model: Option<&str>, needs: &str) {
        let mut ids = pill_proto::IdGen::new();
        let helper: ThreadId = ids.id(1);
        let ask = HelperAsk {
            node: ids.id(1),
            thread: helper.clone(),
            parent: parent.clone(),
            title: "A helper".into(),
            harness: "claude-code".into(),
            model: model.map(str::to_owned),
            role: None,
            at: 2,
            caller_in_vm: None,
            caller_node: None,
        };
        let expected = format!("no {needs} reaches its project or compartment");
        let decides = ByRecord { record: &w.record };
        let refused = decides.decide(&ask).await.expect_err("a straddler's helper reaches nothing");
        assert_eq!(refused, expected);
        refused_without_names(&refused, "decide");
        assert!(decides.thread(&helper).await.unwrap().is_none(), "a refused helper leaves no row");

        let answered = started(&HelperAsk { at: 3, ..ask }, &decides).await.expect_err("refused");
        assert_eq!(answered, HelperAnswer::Refused { asked: helper.clone(), reason: expected });
        let Some(HubFrame::HelperRefused(frame)) = answered.frame(1) else { panic!("refused: {answered:?}") };
        refused_without_names(&frame.reason, "the frame");
        assert!(decides.thread(&helper).await.unwrap().is_none(), "still no row");
    }

    /// No place reaches a straddler's new helper: refused, naming neither
    /// the sealed compartment, nor its project, nor the open project.
    #[tokio::test]
    async fn a_straddlers_helper_no_place_reaches_is_refused_without_names() {
        let w = World::new("reach-place");
        let parent = straddling_parent(&w).await;
        asks_and_is_refused(&w, &parent, None, "place").await;
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// No account of its model reaches a straddler's new helper (its only
    /// account reaches everywhere but sealed work): refused the same way.
    #[tokio::test]
    async fn a_straddlers_helper_no_account_reaches_is_refused_without_names() {
        let w = World::new("reach-account");
        let parent = straddling_parent(&w).await;
        let names = ModelNames { harnesses: vec![HarnessName { harness: "claude-code".into(), name: "claude-zeta".into() }], providers: Vec::new() };
        w.member(Command::ModelAdd(ModelAdd { name: "claude-zeta".into(), names, efforts: Vec::new(), accounts: Vec::new() })).await;
        w.member(Command::AccountAdd(AccountAdd {
            name: "Claude".into(),
            provider: "claude".into(),
            kind: AccountKind::SignIn,
            plan: "Pro".into(),
            format: "messages".into(),
            address: "https://models.example".into(),
            credential: String::new(),
            key_in: None,
            models: [("claude-zeta".to_owned(), String::new())].into_iter().collect(),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        }))
        .await;
        w.hub(Command::HubModelState(ModelStateSet { model: "claude-zeta".into(), state: ModelState::Up })).await;
        asks_and_is_refused(&w, &parent, Some("claude-zeta"), "account").await;
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    /// A reach refusal is said as [`waits_for`] says it, whatever the
    /// record's words named; any other refusal keeps the record's words.
    #[test]
    fn refusal_reason_masks_reach_and_keeps_the_rest() {
        let mut ids = pill_proto::IdGen::new();
        let project: ProjectId = ids.id(1);
        let compartment: CompartmentId = ids.id(1);
        for (needs, word) in [(ReachNeeds::Place, "place"), (ReachNeeds::Account, "account")] {
            let rejected = Rejected::Full {
                capacity: Capacity::Reach { needs, project: Some(project.clone()), compartment: Some(compartment.clone()) },
                reason: format!("no {word} reaches Client A vault"),
            };
            let said = refusal_reason(rejected);
            assert_eq!(said, format!("no {word} reaches its project or compartment"));
            refused_without_names(&said, word);
        }
        let role: pill_proto::RoleId = ids.id(1);
        let paused = Rejected::Full { capacity: Capacity::Role { role: role.clone() }, reason: "the hub is paused".into() };
        assert_eq!(refusal_reason(paused), "the hub is paused");
        let full = Rejected::Full { capacity: Capacity::Role { role }, reason: "the role `Client A writer` runs 1 at once, and that many are running".into() };
        assert_eq!(refusal_reason(full), "the role `Client A writer` runs 1 at once, and that many are running");
        let model = Rejected::Full { capacity: Capacity::Model { model: "a-gemini".into() }, reason: "the model `a-gemini` is not up, and no fallback is".into() };
        assert_eq!(refusal_reason(model), "the model `a-gemini` is not up, and no fallback is");
        let other = Rejected::Conflict { reason: "its parent is not running".into() };
        assert_eq!(refusal_reason(other), "its parent is not running");
    }
}
