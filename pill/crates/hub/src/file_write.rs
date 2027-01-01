//! Files saved back to the machine that keeps them, for agents: a
//! deliverable patched (`deliverable_patch` writing back through
//! `HubByteSource`), and an integration run's standard output written to
//! its thread's own folder (`integration_exec`'s `output_file`,
//! [`Writes::output_file_lease`], [`Writes::write_output_file`], or a large
//! one a piece at a time, [`Writes::stage_output_chunk`]: over a
//! cloud sandbox's link too, never through [`Writes::granted`]). Each save
//! reaches the node as the hub's `file.stage`/`file.commit` orders. No
//! request of the member's app comes here. Pill Office's own save does not:
//! it keeps the edited bytes as an upload (`attachment.upload`) and commits
//! them with `deliverable.commit_revision`; the office editor's WOPI
//! `PutFile` save-back was retired (PO-Retire). Here: a file's version, a
//! save staged a chunk at a time, committed only if the file is still the
//! version the saver saw and no newer editing lease has written it, the
//! versions it replaced, and one put back. The node does the writing
//! (`pill_files::write`); the hub says who saves, where they may, and under
//! which lease:
//!
//! - **Who:** the caller the hub knows (`member:<id>`, `thread:<id>`), named
//!   to the node with every order, never one the arguments say. A stage is
//!   that caller's alone on the node.
//! - **Where:** apart from what the caller may read, which is any path. An
//!   agent (every save since PO-Retire: `deliverable_patch` through
//!   `HubByteSource`) writes only the folder its node gave it of its own,
//!   and the folder it works in when the member, the hub or its project's
//!   Hive gave it that folder (or a thread that may write it gave it one
//!   inside: never wider). The member's own grant (any file the machine's
//!   user may) is still checked here, but no request of the member's
//!   reaches it. Never what it names itself: its task's paths, the paths of
//!   the items it filed or claimed, are what it reads. A thread that only
//!   reads writes nothing, nor one archived; an agent saves on the machine
//!   it runs on alone. Nobody ever writes a shell's startup file, a folder
//!   a system or tool runs files from (`.git`, `LaunchAgents`, autostart),
//!   the system's own folders, or one that holds keys
//!   ([`pill_proto::wire::write_path_refused`]): checked here on the path
//!   named, and on the node again on the path resolved. A contact's
//!   conversation writes nothing.
//! - **Under which lease:** an editing lease is minted here
//!   ([`Writes::acquire_lease`]), one past the newest the hub minted for that
//!   file and the newest the node says wrote it, and is held by the caller
//!   in process ([`WriteLease`]): no caller names an epoch, so none can
//!   fence a file off for good with the highest there is. An agent's lease
//!   lives [`AGENT_LEASE_TTL`] (a member's would live [`LEASE_TTL`], kept
//!   with the member's grant), and who may write is looked at again before
//!   each commit or restore.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pill_proto::node_files::{FileCommitArgs, FileCommitOutcome, FileHistoryArgs, FileHistoryReply, FileRestoreArgs, FileStageArgs, FileStageReply, FileStatArgs, FileStatReply, FileVersion, STAGE_CHUNK_MOST};
use pill_proto::wire::{
    write_path_refused, FileAbortStages, FileCommitOrder, FileDeleteOrder, FileEditOrder, FileHistoryOrder, FileMkdirOrder, FileMoveOrder, FileRestoreOrder, FileStageOrder, FileStatOrder, FileWriteErrorKind, FileWriteFailure, HubFrame, NodeFrame,
    WriteAuthority, FILE_WRITE_FEATURE,
};
use pill_proto::targets::TargetKind;
use pill_proto::{Actor, NodeId, Place, PlaceId, ProjectId, ProjectRole, Role, Scope, Thread, ThreadId, ThreadOrigin, ThreadState, HELPER_WALK_LIMIT};
use sha2::{Digest, Sha256};

use crate::files::{Files, HostOp};
use crate::record::Record;

mod send;

/// How long a node has to say a file's version (it may hash up to 512 MiB).
const STAT_WAIT: Duration = Duration::from_secs(120);
/// How long a node has to stage a chunk.
pub(crate) const STAGE_WAIT: Duration = Duration::from_secs(60);
/// How many times, [`STAGE_WAIT`] apart, a save given up on is asked to be
/// dropped again ([`Writes::drop_late_stages`]): about as long as a node
/// keeps one left idle (its `file_write::STAGE_IDLE`), which then drops it
/// itself.
pub(crate) const LATE_DROPS_MOST: usize = 30;
/// How long a node has to commit or restore (it may copy a version aside).
const COMMIT_WAIT: Duration = Duration::from_secs(300);
/// How long the member's lease may be used after it was minted.
pub const LEASE_TTL: Duration = Duration::from_secs(8 * 60 * 60);
/// How long an agent's lease may be used after it was minted.
pub const AGENT_LEASE_TTL: Duration = Duration::from_secs(30 * 60);
/// The newest lease a node may say wrote a file: past it, the node's
/// journal was tampered with (anything running as the node's user may
/// write it), and no lease is minted from it.
pub const SEEN_MOST: u64 = u64::MAX / 2;
/// The most characters in an editing session's name.
pub const SESSION_CHARS_MOST: usize = 64;
/// The files whose newest lease the hub keeps; past it the one minted
/// longest ago is let go, and no lease is ever minted below it again.
const LEASES_MOST: usize = 8_192;

/// The hub's part of saving files: the newest lease minted for each file,
/// and which nodes save files.
#[derive(Default)]
pub struct HubFileWrite {
    leases: Mutex<Leases>,
    /// Which nodes said they save files ([`FILE_WRITE_FEATURE`]), as each last said.
    nodes: Mutex<HashMap<NodeId, bool>>,
}

#[derive(Default)]
struct Leases {
    /// The newest lease minted for each file (its node, its path as the
    /// node resolved it), and when.
    newest: HashMap<(NodeId, String), (u64, Instant)>,
    /// No lease on a node is minted below its floor: the newest of its
    /// files let go. Each node's own, so no file on one fences another's.
    floor: HashMap<NodeId, u64>,
}

impl HubFileWrite {
    pub fn new() -> HubFileWrite {
        HubFileWrite::default()
    }

    /// What a node said it can do, at its welcome.
    pub fn note_features(&self, node: &NodeId, features: &[String]) {
        let saves = features.iter().any(|feature| feature == FILE_WRITE_FEATURE);
        self.nodes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(node.clone(), saves);
    }

    /// Lets go of what `node` said it can do: a sandbox's link, away for
    /// good. Its leases are kept (they fence what it wrote before).
    pub fn forget_node(&self, node: &NodeId) {
        self.nodes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(node);
    }

    /// Whether `node`'s word on saving files is kept: for tests.
    #[cfg(test)]
    pub(crate) fn holds(&self, node: &NodeId) -> bool {
        self.nodes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(node)
    }

    /// Whether `node` said, at its last welcome, that it saves files.
    pub fn saves_files(&self, node: &NodeId) -> bool {
        self.nodes.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).copied().unwrap_or(false)
    }

    /// A new lease for `path` on `node`: one past the newest minted for it
    /// here, the newest the node says wrote it (`seen`), and the node's
    /// floor. None once there is no higher one, and for a `seen` past
    /// [`SEEN_MOST`].
    fn mint(&self, node: &NodeId, path: &str, seen: u64) -> Option<u64> {
        if seen > SEEN_MOST {
            return None;
        }
        let mut leases = self.leases.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (node.clone(), path.to_owned());
        let newest = leases.newest.get(&key).map_or(0, |(epoch, _)| *epoch);
        let floor = |leases: &Leases| leases.floor.get(node).copied().unwrap_or(0);
        // Never past the highest there is: refused before anything is let go.
        newest.max(seen).max(floor(&leases)).checked_add(1)?;
        if !leases.newest.contains_key(&key) && leases.newest.len() >= LEASES_MOST {
            let oldest = leases.newest.iter().min_by_key(|(_, (_, at))| *at).map(|(key, (epoch, _))| (key.clone(), *epoch));
            if let Some((gone, epoch)) = oldest {
                leases.newest.remove(&gone);
                let raised = leases.floor.entry(gone.0).or_default();
                *raised = (*raised).max(epoch);
            }
        }
        // Past the floor as it is now, once a file let go has raised it.
        let next = newest.max(seen).max(floor(&leases)).checked_add(1)?;
        leases.newest.insert(key, (next, Instant::now()));
        Some(next)
    }
}

/// An editing lease the hub minted for one caller on one file: the only way
/// a save names an epoch. Held in process by whoever saves (an editor's
/// session, an agent's patch), never sent to a client or an agent, and
/// never made from a number.
#[derive(Clone, Debug, PartialEq)]
pub struct WriteLease {
    node: NodeId,
    path: String,
    epoch: u64,
    actor: String,
    authority: WriteAuthority,
    version: FileVersion,
    minted: Instant,
    /// How long it may be used: [`LEASE_TTL`], or [`AGENT_LEASE_TTL`].
    ttl: Duration,
    /// Who asked for it, and what it named, to look again at what it may
    /// write before a commit or restore.
    who: Actor,
    session: Option<String>,
    asked: Option<ThreadId>,
    place: Option<PlaceId>,
}

impl WriteLease {
    /// The machine the file is on.
    pub fn node(&self) -> &NodeId {
        &self.node
    }

    /// The file, as its machine resolved it.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The lease's epoch, as the hub minted it.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Who saves under it, as the node is told.
    pub fn actor(&self) -> &str {
        &self.actor
    }

    /// The file's version when the lease was minted.
    pub fn version(&self) -> &FileVersion {
        &self.version
    }

    /// How long it may be used after it was minted.
    pub fn ttl(&self) -> Duration {
        self.ttl
    }

    fn live(&self) -> Result<(), FileWriteFailure> {
        if self.minted.elapsed() > self.ttl {
            return Err(failed(FileWriteErrorKind::Refused, "this editing lease ran out: take a new one"));
        }
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn failed(kind: FileWriteErrorKind, message: impl Into<String>) -> FileWriteFailure {
    FileWriteFailure { kind, message: message.into(), ..FileWriteFailure::default() }
}

fn refused(message: impl Into<String>) -> FileWriteFailure {
    failed(FileWriteErrorKind::Refused, message)
}

fn machine(message: impl Into<String>) -> FileWriteFailure {
    failed(FileWriteErrorKind::Io, message)
}

/// Who saves, as the node is told: the member or the thread.
pub fn actor_key(actor: &Actor) -> Option<String> {
    match actor {
        Actor::Member { member } => Some(format!("member:{member}")),
        Actor::Thread { thread } => Some(format!("thread:{thread}")),
        _ => None,
    }
}

/// Who saves in one editing session of theirs (an editor's tab, a
/// document open), as the node is told: `member:<id>#<session>`, so a
/// session's saves are its own, dropped when it ends and never with
/// another's. Without one, the caller's own key.
pub fn session_actor_key(actor: &Actor, session: Option<&str>) -> Result<Option<String>, String> {
    let Some(key) = actor_key(actor) else { return Ok(None) };
    match session {
        None => Ok(Some(key)),
        Some(session) => {
            let ok = !session.is_empty() && session.len() <= SESSION_CHARS_MOST && session.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            if !ok {
                return Err(format!("an editing session is named by up to {SESSION_CHARS_MOST} letters, digits, `-`, `_` or `.`"));
            }
            Ok(Some(format!("{key}#{session}")))
        }
    }
}

/// What a caller may write, and where its paths that are not absolute lie.
struct Granted {
    actor: String,
    /// An agent's (a thread's), bound to the machine it runs on.
    agent: bool,
    authority: WriteAuthority,
    /// The thread whose folder a path not absolute is in, and that folder
    /// as the record names it.
    thread: Option<ThreadId>,
    folder: Option<String>,
    /// The machine that thread runs on, and its place.
    thread_node: Option<NodeId>,
    place: Option<Place>,
}

/// The folders a thread may write past its own (which its node holds it
/// to), by the record: the folder it works in, when one it may write
/// ([`trusted_folder`]). Never what it names itself or may only read: its
/// task's paths, the paths of items it filed or claimed, its project's
/// shared folders, what it was let read on a node.
pub(crate) fn writable_roots(store: &pill_record::SqliteStore, row: &Thread) -> Result<Vec<String>, pill_record::StoreError> {
    Ok(trusted_folder(store, row)?.into_iter().collect())
}

/// The folder `row` works in, when it may write it: one the member or the
/// hub gave it (a thread they started), or its project's Hive did (a
/// thread Hive started), or, outside projects, the owner's assistant
/// ([`assistant_gave`]); else one inside a folder the thread that started
/// it may write, looked up its starters at most [`HELPER_WALK_LIMIT`]
/// deep (past that, none: fail closed). Never one a thread widened.
///
/// The folder it works in may be one in Pill's state of a thread of its
/// line it still sees ([`crate::files::works_in_line`],
/// [`crate::files::seen_workspace_lineage`]): a helper working in its
/// starter's `<W>/tree` writes there when that starter, one that writes,
/// gave it a folder of its own (that folder alone: `<W>/notes.xlsx` beside
/// it stays the starter's). A starter across a sealed wall from it trusts
/// nothing: the walk fails closed.
fn trusted_folder(store: &pill_record::SqliteStore, row: &Thread) -> Result<Option<String>, pill_record::StoreError> {
    trusted_from(store, row, 0, Some(row))
}

/// [`trusted_folder`], `depth` starters up. `at_home`: the thread the walk
/// began at, while every one since, it included, is outside projects and no
/// contact's conversation. The owner's assistant gives a folder only there
/// ([`assistant_gave`]), so nothing it gave a Home thread crosses into a
/// project by a discussion or a helper that thread started in one.
fn trusted_from(store: &pill_record::SqliteStore, row: &Thread, depth: usize, at_home: Option<&Thread>) -> Result<Option<String>, pill_record::StoreError> {
    let at_home = at_home.filter(|_| row.project.is_none() && !row.contact_conversation());
    let line = crate::files::seen_workspace_lineage(store, row)?;
    let Some(folder) = crate::files::works_in_line(row.folder.as_deref(), &line) else { return Ok(None) };
    if depth >= HELPER_WALK_LIMIT {
        return Ok(None);
    }
    let trusted = match &row.origin {
        ThreadOrigin::Member { .. } | ThreadOrigin::Hub { .. } => true,
        ThreadOrigin::Thread { thread } => match store.find::<Thread>(thread.as_str())? {
            None => false,
            Some(starter) if !pill_proto::sees_thread(&crate::reach::reaching(store, row)?, &crate::reach::reaching(store, &starter)?) => false,
            Some(starter) if is_projects_hive(store, &starter, row.project.as_ref())? => true,
            Some(starter) if gave_at_home(store, at_home, row, &starter)? => true,
            Some(starter) => {
                trusted_from(store, &starter, depth + 1, at_home)?.is_some_and(|theirs| pill_proto::path_within(&folder, &[theirs]))
                    || (pill_proto::own_thread_workspace_path(&folder, starter.id.as_str()) && !crate::runner::reads_only_of(store, &starter)?)
            }
        },
        _ => false,
    };
    Ok(trusted.then_some(folder))
}

/// Whether `starter` gave `row` its folder as the owner's assistant
/// ([`assistant_gave`]), for the thread the walk began at (`at_home`, none
/// once it left Home): never where either is held to folders
/// ([`fine_held_for_home`]), as only the member gives one there.
fn gave_at_home(store: &pill_record::SqliteStore, at_home: Option<&Thread>, row: &Thread, starter: &Thread) -> Result<bool, pill_record::StoreError> {
    let Some(root) = at_home else { return Ok(false) };
    Ok(assistant_gave(store, row, starter)? && !fine_held_for_home(store, root)? && !fine_held_for_home(store, row)?)
}

/// Whether `row`, outside every project, is or may come to be held to
/// folders ([`pill_proto::FolderAccessMode::FineGrained`]) where it runs: on its
/// machine, else its place's; on none yet, where the workspace or any
/// machine of it is. A machine the record has no row for is as the
/// workspace says. The hub's side of
/// `record::reduce::folder_access::fine_held_for_home`, by the same rules.
fn fine_held_for_home(store: &pill_record::SqliteStore, row: &Thread) -> Result<bool, pill_record::StoreError> {
    let workspace = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.map(|row| row.folder_access).unwrap_or_default();
    let fine = |node: &pill_proto::Node| pill_proto::effective_folder_access(workspace, node, None) == pill_proto::FolderAccessMode::FineGrained;
    Ok(match machine_of(store, row)? {
        Some(node) => store.find::<pill_proto::Node>(node.as_str())?.map_or(workspace == pill_proto::FolderAccessMode::FineGrained, |node| fine(&node)),
        None => workspace == pill_proto::FolderAccessMode::FineGrained || store.all::<pill_proto::Node>()?.iter().any(|node| node.is_machine() && fine(node)),
    })
}

/// The machine `row` runs on, else the one its place is on: none yet for one
/// that runs anywhere. The hub's side of
/// `record::reduce::folder_access::machine_of`.
pub(crate) fn machine_of(store: &pill_record::SqliteStore, row: &Thread) -> Result<Option<NodeId>, pill_record::StoreError> {
    Ok(match (&row.node, &row.place) {
        (Some(node), _) => Some(node.clone()),
        (None, Some(place)) => store.find::<Place>(place.as_str())?.and_then(|place| place.node),
        (None, None) => None,
    })
}

/// Whether `starter`, which started `row`, is the owner's assistant giving
/// a thread of its own its folder, as a project's Hive gives its workers
/// theirs: both outside every project, neither a contact's conversation,
/// `starter` the one the workspace names now, with no side in a sealed
/// compartment, and not one that only reads. The hub's side of
/// `record::reduce::folder_access::assistant_gave`, by the same rules.
fn assistant_gave(store: &pill_record::SqliteStore, row: &Thread, starter: &Thread) -> Result<bool, pill_record::StoreError> {
    if row.project.is_some() || starter.project.is_some() || row.contact_conversation() || starter.contact_conversation() {
        return Ok(false);
    }
    let named = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|workspace| workspace.assistant_thread);
    Ok(named.as_ref() == Some(&starter.id) && store.assistant_thread_open(starter)? && !crate::runner::reads_only_of(store, starter)?)
}

/// Whether `thread` is a discussion with `project`'s Hive: in that
/// project, in its Hive role.
fn is_projects_hive(store: &pill_record::SqliteStore, thread: &Thread, project: Option<&ProjectId>) -> Result<bool, pill_record::StoreError> {
    let (Some(project), Some(role)) = (project, &thread.role) else { return Ok(false) };
    if thread.project.as_ref() != Some(project) {
        return Ok(false);
    }
    Ok(store.find::<Role>(role.as_str())?.is_some_and(|role| role.project_role == Some(ProjectRole::Hive) && matches!(&role.scope, Scope::Project { project: of } if of == project)))
}

/// Where `row` runs away from the owner's machines, if it does: the Isolated
/// VM its running turn was placed in (`Thread::turn_in_vm`), or its last one
/// was, until the next is placed ([`pill_record::left_in_vm`]), whatever its
/// target became since; or that of a thread it helps, whose harness runs it
/// there ([`pill_record::helps_in_vm`]); else by its own target, else its role's, else its project's, else the workspace's, an
/// Isolated VM ([`TargetKind::Vm`]) or a cloud sandbox
/// ([`TargetKind::Sandbox`], [`crate::targets::effective_of`]), whatever
/// machine or place its row still names from before; else the cloud sandbox
/// its running turn is in, though it was set to run on a machine since
/// (`Thread::turn_in_sandbox`, [`pill_record::runs_off_machines`]). That is
/// read last, so one set to run in a VM meanwhile is held as in the VM. A
/// thread that lives on a machine and names no target of its own runs there
/// when what it inherits is a sandbox it cannot run in (`None`). One reading for what
/// it saves here ([`runs_isolated`]) and where a deliverable's `file_path`
/// is read for it (`deliverables::file_at`). For what calls the hub now, never
/// for the turn a thread is about to be opened with ([`opens_in_vm`]).
pub(crate) fn isolated_kind(store: &pill_record::SqliteStore, row: &Thread) -> Result<Option<TargetKind>, pill_record::StoreError> {
    if row.turn_in_vm || pill_record::left_in_vm(row) {
        return Ok(Some(TargetKind::Vm));
    }
    let set = placed_at(store, row)?.map(|target| target.kind()).filter(|kind| matches!(kind, TargetKind::Vm | TargetKind::Sandbox));
    if set == Some(TargetKind::Vm) || pill_record::helps_in_vm(store, row)? != pill_record::HelpsInVm::No {
        return Ok(Some(TargetKind::Vm));
    }
    Ok(set.or_else(|| (row.turn_in_sandbox || pill_record::runs_off_machines(row)).then_some(TargetKind::Sandbox)))
}

/// The target the hub places `row`'s turns by, as `targets::placing` reads
/// it: a contact's conversation by its contact's pin alone
/// ([`crate::targets::pinned`]), any other thread by its effective target.
pub(crate) fn placed_at(store: &pill_record::SqliteStore, row: &Thread) -> Result<Option<pill_proto::targets::ExecTarget>, pill_record::StoreError> {
    if let Some(pin) = crate::targets::pinned(row) {
        return Ok(pin);
    }
    let project_target = match &row.project {
        Some(project) => store.find::<pill_proto::Project>(project.as_str())?.and_then(|project| project.target),
        None => None,
    };
    let default_target = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|workspace| workspace.default_target);
    crate::targets::effective_of(store, row, project_target.as_ref(), default_target.as_ref())
}

/// The machine whose Isolated VM `row` is in, if it is in one: the one its
/// running turn, or its last, is on, for a turn placed in a VM; else that of the
/// thread it helps; else the one it is set to run in, which is its next turn's.
/// A helper its parent's harness runs in another machine's VM is in that one
/// (`Thread::turn_vm_host`). None too where it is in one on no machine known.
/// In step with [`crate::access_policy::runtime_of`].
pub(crate) fn vm_host(store: &pill_record::SqliteStore, row: &Thread) -> Result<Option<NodeId>, pill_record::StoreError> {
    let set = match placed_at(store, row)? {
        Some(pill_proto::targets::ExecTarget::Vm { node }) => Some(node),
        _ => None,
    };
    if row.turn_in_vm || pill_record::left_in_vm(row) {
        return Ok(row.placed_vm_host(set));
    }
    Ok(match pill_record::helps_in_vm(store, row)? {
        pill_record::HelpsInVm::On(node) => Some(node),
        pill_record::HelpsInVm::Unknown => None,
        pill_record::HelpsInVm::No => set,
    })
}

/// Whether `row` runs away from the owner's machines ([`isolated_kind`]):
/// in an Isolated VM or a cloud sandbox.
pub(crate) fn runs_isolated(store: &pill_record::SqliteStore, row: &Thread) -> Result<bool, pill_record::StoreError> {
    Ok(isolated_kind(store, row)?.is_some())
}

/// Whether `row` runs in an Isolated VM: the turn running now was placed in
/// one, or its last was, or it is placed in one next, or helps a thread in one
/// ([`isolated_kind`]), or as the record resolves its run
/// ([`crate::access_policy::runtime_of`]). The one reading every read,
/// write and program on a machine outside the VM is held to.
pub(crate) fn runs_in_vm(store: &pill_record::SqliteStore, row: &Thread) -> Result<bool, pill_record::StoreError> {
    Ok(isolated_kind(store, row)? == Some(TargetKind::Vm) || matches!(crate::access_policy::runtime_of(store, row)?, Some(pill_proto::EffectiveRuntime::Vm { .. })))
}

/// Whether the turn `row` is told its opening for runs in an Isolated VM. A
/// turn placed already is where it is ([`runs_in_vm`]). One not placed yet
/// (`Thread::turn_unsaid`, or none running) runs where the hub is about to
/// place it: by its target alone, never by where its last one was left, which
/// `hub.turn_started` lets go of only after the opening is made
/// (`runner::context::ready`). Held to the VM by that, a turn on the bare
/// machine would be told to its end of fewer tools and machines than it has.
/// For what a thread is told alone: what it calls is held by [`runs_in_vm`].
pub(crate) fn opens_in_vm(store: &pill_record::SqliteStore, row: &Thread) -> Result<bool, pill_record::StoreError> {
    if placed_yet(row) {
        return runs_in_vm(store, row);
    }
    Ok(matches!(placed_at(store, row)?, Some(pill_proto::targets::ExecTarget::Vm { .. })))
}

/// Whether the hub has said where the turn `row` runs now is
/// (`hub.turn_started`): not between turns, nor before then.
pub(crate) fn placed_yet(row: &Thread) -> bool {
    row.state == ThreadState::Running && !row.turn_unsaid
}

/// [`runs_in_vm`] for whoever calls: never the member or the hub; a thread
/// as the record has it now. One the record does not hold is an error, as
/// is a record that cannot be read: never taken for a thread outside a VM.
pub(crate) async fn actor_in_vm(record: &crate::record::Record, actor: &Actor) -> Result<bool, String> {
    let Actor::Thread { thread } = actor else { return Ok(false) };
    let id = thread.clone();
    record
        .read_fast(move |store| match store.find::<Thread>(id.as_str())? {
            Some(row) => runs_in_vm(store, &row).map(Some),
            None => Ok(None),
        })
        .await
        .map_err(|err| err.to_string())?
        .ok_or_else(|| format!("thread {thread} does not exist"))
}

/// Why `row` may write nothing, if it may not: it only reads (its role,
/// or the reader it helps, [`crate::runner::reads_only_of`]), it is
/// archived, or it runs away from the owner's machines: its own target,
/// else its role's, else its project's, else the workspace's, an Isolated
/// VM or a cloud sandbox ([`runs_isolated`]), or it helps in another
/// thread's cloud sandbox (`in_sandbox`, as the sandbox links read what
/// runs it: [`crate::sandbox_links::SandboxLinks::helps_in_sandbox`]),
/// whatever machine or place its row still names from before, its own
/// target too: a row moved to a machine while its run still goes on over
/// the sandbox's link saves nothing there until that machine runs it. A thread that lives
/// on a machine and names no target of its own runs there when what it
/// inherits is a sandbox it cannot run in
/// ([`crate::targets::effective_of`]), so it may write; one whose own
/// target is a sandbox may not.
fn writes_nothing(store: &pill_record::SqliteStore, row: &Thread, in_sandbox: bool) -> Result<Option<&'static str>, pill_record::StoreError> {
    if row.state == ThreadState::Archived {
        return Ok(Some("an archived thread saves no files"));
    }
    if runs_isolated(store, row)? || in_sandbox {
        return Ok(Some("a thread that runs isolated saves no files on the owner's machines"));
    }
    if crate::runner::reads_only_of(store, row)? {
        return Ok(Some("a thread that only reads saves no files"));
    }
    Ok(None)
}

/// `integration_exec`'s `output_file`, checked as named, before anything
/// runs: one line of at most 4096 characters, no control character, not a
/// folder (no trailing `/` or `\\`), never climbing out with `..`, never
/// a home folder's `~`. A `file://` is read as the path it names. What it
/// gives is the path as named, `file://` taken off: where it lands is said
/// by the thread's own folder ([`Writes::output_file_lease`]).
pub fn output_file_path_check(path: &str) -> Result<String, String> {
    if path.chars().any(char::is_control) {
        return Err("`output_file` is one line, with no control characters".into());
    }
    let path = path.trim();
    let bare = path.strip_prefix("file://").unwrap_or(path).trim();
    if bare.is_empty() {
        return Err("name the file to write in `output_file`".into());
    }
    if bare.chars().count() > 4_096 {
        return Err("`output_file` is at most 4096 characters".into());
    }
    if bare.ends_with(['/', '\\']) {
        return Err("`output_file` names a file, never a folder".into());
    }
    if bare.split(['/', '\\']).any(|part| part == "..") {
        return Err("`output_file` may not climb out with `..`".into());
    }
    if bare.starts_with('~') {
        return Err("`output_file` is in this thread's own folder: never `~`".into());
    }
    if let Some(why) = write_path_refused(bare) {
        return Err(format!("{bare} is never written: {why}"));
    }
    Ok(bare.to_owned())
}

/// Where `integration_exec`'s `output_file` lands: the machine that holds
/// the calling thread's own folder (its cloud sandbox's link, or the owner's
/// machine it runs on), what it may write there, and the folder a path not
/// absolute is in. Read again before the commit: a thread whose folder or
/// sandbox changed while its program ran writes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputDestination {
    node: NodeId,
    authority: WriteAuthority,
    folder: Option<String>,
    /// In its cloud sandbox: no earlier version is kept aside there.
    sandbox: bool,
}

/// A file `integration_exec` writes a run's output to: its destination,
/// its version read and its lease minted, all before the program runs.
#[derive(Debug)]
pub struct OutputFileLease {
    lease: WriteLease,
    destination: OutputDestination,
}

impl OutputFileLease {
    /// The file, as its machine resolved it.
    pub fn path(&self) -> &str {
        &self.lease.path
    }

    /// Whether it lands in the thread's cloud sandbox.
    pub fn in_sandbox(&self) -> bool {
        self.destination.sandbox
    }
}

/// What the record says of where a thread's `output_file` may land: how it
/// runs ([`crate::access_policy::runtime_of`], [`isolated_kind`]) and the
/// folders it may write ([`writable_roots`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutputReach {
    runtime: Option<pill_proto::EffectiveRuntime>,
    isolated: Option<TargetKind>,
    roots: Vec<String>,
}

/// Whether `row` may write an `output_file` at all, by the record, and if
/// so [`OutputReach`]: a contact's conversation
/// ([`crate::way_in::sender_as`], as [`crate::way_in::WayIn::sender_of`]
/// reads it), a thread archived or that only reads
/// ([`crate::runner::reads_only_of`]) writes none.
pub(crate) fn output_reach(store: &pill_record::SqliteStore, row: &Thread) -> Result<Result<OutputReach, String>, pill_record::StoreError> {
    let owners = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|w| w.assistant_thread).is_some_and(|own| own == row.id);
    if let crate::attachments::Sender::Contact(_) = crate::way_in::sender_as(owners, row.assistant.as_ref(), row.project.as_ref()) {
        return Ok(Err("this conversation can't write `output_file`".to_owned()));
    }
    if row.state == ThreadState::Archived {
        return Ok(Err("an archived thread writes no `output_file`".to_owned()));
    }
    if crate::runner::reads_only_of(store, row)? {
        return Ok(Err("a thread that only reads writes no `output_file`".to_owned()));
    }
    let runtime = crate::access_policy::runtime_of(store, row)?;
    let isolated = isolated_kind(store, row)?;
    let roots = writable_roots(store, row)?;
    Ok(Ok(OutputReach { runtime, isolated, roots }))
}

/// The folder a run of an integration on `row`'s own machine may start in
/// ([`pill_proto::integrations_exec::RunFolder::Thread`]): the one it may
/// write an `output_file` in ([`output_reach`]) on the owner's machine it
/// runs on, and no other; none for one given no folder, which works in the
/// one its machine made for it. Else why it may not, in words that follow
/// "as": a contact's conversation, a thread archived, that only reads or
/// that runs away from the owner's machines, one that works in a folder it
/// may not write.
pub(crate) fn run_folder(store: &pill_record::SqliteStore, row: &Thread) -> Result<Result<Option<String>, &'static str>, pill_record::StoreError> {
    let Ok(OutputReach { runtime, isolated, roots }) = output_reach(store, row)? else { return Ok(Err("this thread may write no files")) };
    let here = matches!(runtime, Some(pill_proto::EffectiveRuntime::Node { .. })) && !matches!(isolated, Some(TargetKind::Vm | TargetKind::Sandbox));
    Ok(match roots.into_iter().next().filter(|folder| !folder.trim().is_empty()) {
        _ if !here => Err("this thread does not run on that machine itself"),
        Some(folder) => Ok(Some(folder)),
        None if row.folder.is_none() => Ok(None),
        None => Err("this thread may not write in the folder it works in"),
    })
}

/// What the hub sees now of a thread's cloud sandbox's link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SandboxSight {
    /// Connected.
    online: bool,
    /// It said it saves files ([`Files::sandbox_saves_files`]).
    saves: bool,
}

/// Where `thread`'s `output_file` lands, from what the record says
/// (`reach`), whether it helps in another thread's sandbox (`in_sandbox`),
/// its sandbox as the hub sees it now, and, for an owner's machine,
/// `machine_ready` (connected, saves files, not the hub's own). A thread in
/// an Isolated VM writes none; one in a cloud sandbox writes in that
/// sandbox's folder or nowhere, never on an owner's machine in its place;
/// one on an owner's machine there; any other (an Agent-Managed server, a
/// runtime unknown) none.
pub(crate) fn route_output(thread: &ThreadId, reach: OutputReach, in_sandbox: bool, sandbox: Option<(crate::sandbox_links::ThreadSandboxLink, SandboxSight)>, machine_ready: impl FnOnce(&NodeId) -> Result<(), String>) -> Result<OutputDestination, String> {
    use pill_proto::EffectiveRuntime;
    let OutputReach { runtime, isolated, roots } = reach;
    if matches!(runtime, Some(EffectiveRuntime::Vm { .. })) || matches!(isolated, Some(TargetKind::Vm)) {
        return Err("a thread in an isolated VM cannot write `output_file` through the hub".into());
    }
    if in_sandbox || matches!(runtime, Some(EffectiveRuntime::Sandbox { .. })) || matches!(isolated, Some(TargetKind::Sandbox)) {
        let Some((sandbox, sight)) = sandbox else { return Err("this thread's cloud sandbox is not running: `output_file` is written there alone".into()) };
        if !sight.online {
            return Err("this thread's cloud sandbox is away: `output_file` is written there alone".into());
        }
        if !sight.saves {
            return Err("this thread's cloud sandbox runs a pill.dev from before saving files: `output_file` cannot be written there".into());
        }
        let Some(workspace) = sandbox.workspace.filter(|w| !w.trim().is_empty()) else { return Err("this thread's cloud sandbox has no folder yet: retry once it is made".into()) };
        return Ok(OutputDestination { node: sandbox.link, authority: WriteAuthority::Scoped { roots: vec![workspace.clone()], thread: Some(thread.clone()) }, folder: Some(workspace), sandbox: true });
    }
    let Some(EffectiveRuntime::Node { node }) = runtime else { return Err("`output_file` is written only in a thread's own folder, on the owner's machine it runs on or in its cloud sandbox".into()) };
    machine_ready(&node)?;
    let folder = roots.first().cloned();
    Ok(OutputDestination { node, authority: WriteAuthority::Scoped { roots, thread: Some(thread.clone()) }, folder, sandbox: false })
}

/// Why another member saves nothing on a machine.
pub const OWNER_ONLY: &str = "only the workspace's owner saves files on a machine";

/// The hub's saves of files, on [`Files`]: `files.writes()`.
pub struct Writes<'a> {
    pub(crate) files: &'a Files,
    pub(crate) state: &'a HubFileWrite,
}

impl Writes<'_> {
    /// What `actor` may write: the owner anything its machines' user may,
    /// and no other member anything;
    /// a thread of the owner's that may write only its own folder and the
    /// folder it was given ([`writable_roots`]); anyone else, a contact's
    /// conversation, a thread that only reads or one archived, nothing.
    /// `asked`: the thread a request names, whose folder a path not
    /// absolute is in (an agent's own alone). `session`: the editing
    /// session the caller saves in ([`session_actor_key`]).
    async fn granted(&self, record: &Record, way: Option<&crate::way_in::WayIn>, actor: &Actor, asked: Option<&ThreadId>, place: Option<&PlaceId>, session: Option<&str>) -> Result<Granted, FileWriteFailure> {
        let key = session_actor_key(actor, session).map_err(refused)?.ok_or_else(|| refused("only the member or a thread saves files on a machine"))?;
        let (thread, member) = match actor {
            Actor::Member { .. } => {
                // A machine's files are the owner's, to write as to read.
                if crate::registry::is_other_member(record, actor).await.map_err(refused)? {
                    return Err(refused(OWNER_ONLY));
                }
                (asked.cloned(), true)
            }
            Actor::Thread { thread } => {
                let Some(way) = way else { return Err(refused("files are saved on the hub")) };
                if let crate::attachments::Sender::Contact(_) = way.sender_of(actor).await {
                    return Err(refused("this conversation can't save files on the owner's machines"));
                }
                if asked.is_some_and(|asked| asked != thread) {
                    return Err(refused("a thread saves files of its own folders alone"));
                }
                (Some(thread.clone()), false)
            }
            _ => return Err(refused("only the member or a thread saves files on a machine")),
        };
        // A helper run in another thread's cloud sandbox saves nothing on
        // the owner's machines, whatever place its row still names.
        let in_sandbox = match (&thread, way, member) {
            (Some(thread), Some(way), false) => way.places.sandbox_links().map_err(refused)?.is_some_and(|links| links.helps_in_sandbox(thread)),
            _ => false,
        };
        let (of, at) = (thread.clone(), place.cloned());
        let read = record
            .read(move |store| {
                let row = match &of {
                    Some(id) => Some(store.find::<Thread>(id.as_str())?.ok_or_else(|| pill_record::StoreError::Other(format!("there is no thread {id}")))?),
                    None => None,
                };
                let (roots, nothing) = match (&row, member) {
                    (Some(row), false) => match writes_nothing(store, row, in_sandbox)? {
                        Some(why) => (Vec::new(), Some(why)),
                        None => (writable_roots(store, row)?, None),
                    },
                    _ => (Vec::new(), None),
                };
                // An agent's place is its own row's alone: never one it
                // names, which would bind it to another machine.
                let place = match (row.as_ref().and_then(|t| t.place.clone()), &at, member) {
                    (Some(id), _, _) => store.find::<Place>(id.as_str())?,
                    (None, Some(id), true) => Some(store.find::<Place>(id.as_str())?.ok_or_else(|| pill_record::StoreError::Other(format!("there is no place {id}")))?),
                    _ => None,
                };
                Ok((row, roots, nothing, place))
            })
            .await
            .map_err(|err| refused(err.to_string()))?;
        let (row, roots, nothing, place) = read;
        if let Some(why) = nothing {
            return Err(refused(why));
        }
        // A path not absolute: in the folder the member names a thread by,
        // or the one an agent may write; else the agent's own (the node's).
        let folder = match member {
            true => row.as_ref().and_then(|t| crate::files::works_in(t.folder.as_deref(), &t.id).or_else(|| t.folder.clone().filter(|f| !f.trim().is_empty()))),
            false => roots.first().cloned(),
        };
        let authority = if member { WriteAuthority::Member } else { WriteAuthority::Scoped { roots, thread: thread.clone() } };
        Ok(Granted { actor: key, agent: !member, authority, thread, folder, thread_node: row.and_then(|t| t.node), place })
    }

    /// The machine a request names, else its thread's, else its place's,
    /// else the one connected; one that saves files. Never the hub's own.
    /// An agent's is the machine it runs on (its thread's, else its
    /// place's) alone: one it names is refused unless it is that one, and
    /// an Agent-Managed server that is not its project's reads as one no
    /// longer paired ([`Files::reachable_for`]).
    async fn node_for(&self, record: &Record, actor: &Actor, named: Option<&str>, granted: &Granted) -> Result<NodeId, FileWriteFailure> {
        if self.files.names_hub(named) {
            return Err(refused("the hub's own machine saves no files here: name a connected machine"));
        }
        let named = named.map(str::trim).filter(|n| !n.is_empty());
        let node = if granted.agent {
            let bound = granted.thread_node.clone().or_else(|| granted.place.as_ref().and_then(|place| place.node.clone()));
            let Some(bound) = bound else { return Err(refused("this thread runs on no machine yet: it saves files on the machine it runs on alone")) };
            if let Some(named) = named {
                let same = named == bound.as_str() || self.files.node_named(Some(named), None).is_ok_and(|node| node == bound);
                if !same {
                    return Err(refused("a thread saves files on the machine it runs on alone"));
                }
            }
            // Away or no longer paired: said in fixed words, never the
            // names of the machines that are connected.
            self.files.reachable_for(record, actor, &bound).await.map(|()| bound).map_err(str::to_owned)
        } else {
            match named {
                Some(named) => self.files.node_named(Some(named), None),
                None => match &granted.thread_node {
                    Some(node) => self.files.node_named(Some(node.as_str()), None),
                    None => self.files.node_named(None, granted.place.as_ref()),
                },
            }
        }
        .map_err(machine)?;
        if !self.state.saves_files(&node) {
            return Err(failed(FileWriteErrorKind::Refused, "that machine runs a pill.dev from before saving files: update it, then retry"));
        }
        Ok(node)
    }

    /// The path a request names, checked, a path not absolute in its
    /// thread's folder, and never one no one saves.
    fn path_for(&self, path: &str, granted: &Granted) -> Result<String, FileWriteFailure> {
        let path = path.trim();
        if path.is_empty() {
            return Err(refused("name the file's `path`"));
        }
        if path.chars().count() > 4_096 || path.chars().any(char::is_control) {
            return Err(refused("a path is one line of at most 4096 characters"));
        }
        let bare = path.strip_prefix("file://").unwrap_or(path);
        if bare.split(['/', '\\']).any(|part| part == "..") {
            return Err(refused("a path may not climb out with `..`"));
        }
        let path = match (&granted.folder, &granted.thread) {
            (Some(folder), Some(_)) => crate::files::in_folder(bare, folder),
            _ => bare.to_owned(),
        };
        if let Some(why) = write_path_refused(&path) {
            return Err(refused(format!("{path} is never saved: {why}")));
        }
        Ok(path)
    }

    async fn ask(&self, node: &NodeId, id: String, order: HubFrame, wait: Duration) -> Result<NodeFrame, FileWriteFailure> {
        self.files.ask_within(node, id, order, wait).await.map_err(machine)
    }

    /// A file's version on its machine, whether `actor` may write it, and
    /// the newest lease that wrote it; the machine it is on.
    pub async fn stat(&self, record: &Record, way: Option<&crate::way_in::WayIn>, actor: &Actor, args: FileStatArgs) -> Result<(NodeId, FileStatReply), FileWriteFailure> {
        let granted = self.granted(record, way, actor, args.thread.as_ref(), args.place.as_ref(), None).await?;
        self.stat_for(record, actor, &granted, &args).await
    }

    async fn stat_for(&self, record: &Record, actor: &Actor, granted: &Granted, args: &FileStatArgs) -> Result<(NodeId, FileStatReply), FileWriteFailure> {
        let node = self.node_for(record, actor, args.node.as_deref(), granted).await?;
        let path = self.path_for(&args.path, granted)?;
        let reply = self.stat_as(&node, &granted.authority, path).await?;
        Ok((node, reply))
    }

    /// A file's version on `node`, said under `authority`: the one a
    /// caller of this module worked out, or [`crate::file_save`]'s, which
    /// works out and checks its own (a thread's folder in its cloud
    /// sandbox too) before it asks.
    pub(crate) async fn stat_as(&self, node: &NodeId, authority: &WriteAuthority, path: String) -> Result<FileStatReply, FileWriteFailure> {
        let id = self.files.order_id("file-stat");
        let order = HubFrame::FileStat(FileStatOrder { id: id.clone(), authority: authority.clone(), args: FileStatArgs { path, node: None, place: None, thread: None } });
        match self.ask(node, id, order, STAT_WAIT).await? {
            NodeFrame::FileStatResult(result) => match (result.reply, result.error) {
                (_, Some(err)) => Err(err),
                (Some(reply), None) => Ok(reply),
                (None, None) => Err(machine("the machine said nothing of the file")),
            },
            _ => Err(machine("the machine answered something else")),
        }
    }

    /// An agent's editing lease on a file [`Writes::stat_as`] said it may
    /// write, for [`crate::file_save`]: refused when the node says it may
    /// not, when the path it resolved is never saved, or when no newer lease
    /// can be minted. Who saves is `thread`, under `authority`; the caller
    /// looks again at what it may write before it commits
    /// ([`Writes::commit_as`]).
    pub(crate) fn lease_as(&self, node: NodeId, reply: FileStatReply, thread: &ThreadId, authority: WriteAuthority) -> Result<WriteLease, FileWriteFailure> {
        if !reply.writable {
            return Err(refused(format!("{} is not yours to save here", reply.path)));
        }
        if let Some(why) = write_path_refused(&reply.path) {
            return Err(refused(format!("{} is never saved: {why}", reply.path)));
        }
        let seen = reply.lease_epoch.unwrap_or(0);
        if seen > SEEN_MOST {
            return Err(refused(format!("{} says a lease past any this hub mints wrote it: its history on that machine was changed by hand", reply.path)));
        }
        let epoch = self.state.mint(&node, &reply.path, seen).ok_or_else(|| refused("no newer editing lease can be given for this file"))?;
        let who = Actor::Thread { thread: thread.clone() };
        let actor = actor_key(&who).ok_or_else(|| refused("only a thread saves files here"))?;
        Ok(WriteLease {
            node,
            path: reply.path,
            epoch,
            actor,
            authority,
            version: reply.version,
            minted: Instant::now(),
            ttl: AGENT_LEASE_TTL,
            who,
            session: None,
            asked: Some(thread.clone()),
            place: None,
        })
    }

    /// A save staged under `lease` given up: that stage alone dropped on
    /// its machine.
    pub(crate) async fn abort_stage(&self, lease: &WriteLease, token: &str) {
        self.abort_quietly(lease, token).await;
    }

    /// A new editing lease for `actor` on a file it may write: its version
    /// read on its machine, and an epoch past every lease that wrote it or
    /// was minted for it. Each lease is newer than all before it: a save
    /// under an older one once a newer one has written is stale.
    pub async fn acquire_lease(&self, record: &Record, way: Option<&crate::way_in::WayIn>, actor: &Actor, args: FileStatArgs) -> Result<WriteLease, FileWriteFailure> {
        self.acquire_session_lease(record, way, actor, None, args).await
    }

    /// [`Writes::acquire_lease`] for one editing session of the caller's
    /// (an editor's tab, a document open): its saves are the session's
    /// own (`member:<id>#<session>`), dropped when it ends
    /// ([`Writes::release_session_stages`]) and never with another's.
    pub async fn acquire_session_lease(&self, record: &Record, way: Option<&crate::way_in::WayIn>, actor: &Actor, session: Option<&str>, args: FileStatArgs) -> Result<WriteLease, FileWriteFailure> {
        let granted = self.granted(record, way, actor, args.thread.as_ref(), args.place.as_ref(), session).await?;
        let (node, reply) = self.stat_for(record, actor, &granted, &args).await?;
        if !reply.writable {
            return Err(refused(format!("{} is not yours to save here", reply.path)));
        }
        if let Some(why) = write_path_refused(&reply.path) {
            return Err(refused(format!("{} is never saved: {why}", reply.path)));
        }
        let seen = reply.lease_epoch.unwrap_or(0);
        if seen > SEEN_MOST {
            return Err(refused(format!("{} says a lease past any this hub mints wrote it: its history on that machine was changed by hand", reply.path)));
        }
        let epoch = self.state.mint(&node, &reply.path, seen).ok_or_else(|| refused("no newer editing lease can be given for this file"))?;
        let ttl = if granted.agent { AGENT_LEASE_TTL } else { LEASE_TTL };
        Ok(WriteLease {
            node,
            path: reply.path,
            epoch,
            actor: granted.actor,
            authority: granted.authority,
            version: reply.version,
            minted: Instant::now(),
            ttl,
            who: actor.clone(),
            session: session.map(str::to_owned),
            asked: args.thread.clone(),
            place: args.place.clone(),
        })
    }

    /// What `lease`'s caller may write now, looked at again before a commit
    /// or restore: a claim let go, a thread archived or made a reader, a
    /// folder taken back since the lease was minted holds now, not when it
    /// runs out. Its machine is still the one the lease is for.
    async fn still_granted(&self, record: &Record, way: Option<&crate::way_in::WayIn>, lease: &WriteLease) -> Result<WriteAuthority, FileWriteFailure> {
        lease.live()?;
        let granted = self.granted(record, way, &lease.who, lease.asked.as_ref(), lease.place.as_ref(), lease.session.as_deref()).await?;
        if granted.actor != lease.actor {
            return Err(refused("this editing lease is another caller's"));
        }
        if self.node_for(record, &lease.who, Some(lease.node.as_str()), &granted).await? != lease.node {
            return Err(refused("this editing lease is for another machine"));
        }
        if let Some(why) = write_path_refused(&lease.path) {
            return Err(refused(format!("{} is never saved: {why}", lease.path)));
        }
        Ok(granted.authority)
    }

    /// One chunk of a save under `lease` (at most 1 MiB): the first names
    /// no token and gets one; each later one names it and starts where the
    /// last ended. The last syncs it, checked against `sha256` when named.
    /// Await each chunk's answer before the next: the node takes each
    /// order on its own, so chunks sent at once may land out of order
    /// ([`FileWriteErrorKind::BadOffset`]).
    pub async fn stage_chunk(&self, lease: &WriteLease, token: Option<&str>, offset: u64, bytes: &[u8], last: bool, sha256: Option<&str>) -> Result<FileStageReply, FileWriteFailure> {
        lease.live()?;
        if bytes.len() as u64 > STAGE_CHUNK_MOST {
            return Err(failed(FileWriteErrorKind::TooLarge, format!("a chunk holds at most {STAGE_CHUNK_MOST} bytes")));
        }
        let args = FileStageArgs { path: lease.path.clone(), token: token.map(str::to_owned), offset, base64: crate::pictures::base64_encode(bytes), last, sha256: sha256.map(str::to_owned), ..FileStageArgs::default() };
        args.check().map_err(refused)?;
        let id = self.files.order_id("file-stage");
        let order = HubFrame::FileStage(FileStageOrder { id: id.clone(), actor: lease.actor.clone(), authority: lease.authority.clone(), args });
        match self.ask(&lease.node, id, order, STAGE_WAIT).await? {
            NodeFrame::FileStageResult(result) => match (result.reply, result.error) {
                (_, Some(err)) => Err(err),
                (Some(reply), None) => Ok(reply),
                (None, None) => Err(machine("the machine said nothing of the save")),
            },
            _ => Err(machine("the machine answered something else")),
        }
    }

    /// A whole save staged under `lease`, a chunk of at most 1 MiB at a
    /// time, its hash checked on the machine at the end: the staged save.
    pub async fn stage_bytes(&self, lease: &WriteLease, bytes: &[u8]) -> Result<FileStageReply, FileWriteFailure> {
        let sha = hex(&Sha256::digest(bytes));
        let pieces: Vec<&[u8]> = if bytes.is_empty() { vec![&[][..]] } else { bytes.chunks(STAGE_CHUNK_MOST as usize).collect() };
        let mut token: Option<String> = None;
        let mut offset = 0;
        let mut staged = None;
        for (n, piece) in pieces.iter().enumerate() {
            let last = n + 1 == pieces.len();
            let reply = match self.stage_chunk(lease, token.as_deref(), offset, piece, last, last.then_some(sha.as_str())).await {
                Ok(reply) => reply,
                Err(err) => {
                    if let Some(token) = &token {
                        self.abort_quietly(lease, token).await;
                    }
                    return Err(err);
                }
            };
            offset = reply.received;
            token = Some(reply.token.clone());
            staged = Some(reply);
        }
        staged.ok_or_else(|| machine("nothing was staged"))
    }

    /// A save given up part way: that one dropped on its machine, never
    /// another save of the same caller's (another document's, another
    /// file's).
    async fn abort_quietly(&self, lease: &WriteLease, token: &str) {
        if let Err(err) = self.release_on(&lease.node, &lease.actor, Some(token)).await {
            eprintln!("pill-hub: a save given up on {} could not be dropped: {}", lease.node, err.message);
        }
    }

    /// A staged save put in place under `lease`: committed, a conflict
    /// (`expected_version` is not what is there; the save is kept to commit
    /// again), or stale (a newer lease has written the file). Who may write
    /// what is looked at again first ([`Writes::still_granted`]).
    #[allow(clippy::too_many_arguments)]
    pub async fn commit(&self, record: &Record, way: Option<&crate::way_in::WayIn>, lease: &WriteLease, token: &str, expected_version: Option<FileVersion>, note: Option<String>, without_snapshot: bool) -> Result<FileCommitOutcome, FileWriteFailure> {
        let authority = self.still_granted(record, way, lease).await?;
        self.commit_as(record, lease, token, expected_version, note, without_snapshot, authority).await
    }

    /// A staged save put in place under `lease`, with the `authority` its
    /// caller looked at again just now: [`Writes::commit`]'s own, after
    /// [`Writes::still_granted`], or [`crate::file_save`]'s, which checks
    /// its thread again itself.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn commit_as(&self, record: &Record, lease: &WriteLease, token: &str, expected_version: Option<FileVersion>, note: Option<String>, without_snapshot: bool, authority: WriteAuthority) -> Result<FileCommitOutcome, FileWriteFailure> {
        lease.live()?;
        let args = FileCommitArgs { path: lease.path.clone(), token: token.to_owned(), expected_version, lease_epoch: lease.epoch, note, without_snapshot, ..FileCommitArgs::default() };
        args.check().map_err(refused)?;
        let id = self.files.order_id("file-commit");
        let order = HubFrame::FileCommit(FileCommitOrder { id: id.clone(), actor: lease.actor.clone(), authority, lease_epoch: lease.epoch, args });
        match self.ask(&lease.node, id, order, COMMIT_WAIT).await? {
            NodeFrame::FileCommitResult(result) => match (result.outcome, result.error) {
                (_, Some(err)) => Err(err),
                (Some(outcome), None) => {
                    self.landed(record, lease, &outcome);
                    Ok(outcome)
                }
                (None, None) => Err(machine("the machine said nothing of the commit")),
            },
            _ => Err(machine("the machine answered something else")),
        }
    }

    /// A commit or restore that put a file in place: its path checked
    /// against the wiki's watched paths, without waiting
    /// ([`Files::note_written`]).
    fn landed(&self, record: &Record, lease: &WriteLease, outcome: &FileCommitOutcome) {
        if matches!(outcome, FileCommitOutcome::Committed { .. }) {
            // Who saved it, apart from whose folder it was saved in: a
            // member's save for a thread is the member's (checked as the
            // hub), never the thread's.
            let acted_by = lease.who.thread().cloned();
            let context = lease.asked.clone().or_else(|| acted_by.clone());
            self.files.note_written(record, acted_by, context, &lease.path);
        }
    }

    /// The versions kept of a file, newest first.
    pub async fn history(&self, record: &Record, way: Option<&crate::way_in::WayIn>, actor: &Actor, args: FileHistoryArgs) -> Result<FileHistoryReply, FileWriteFailure> {
        let granted = self.granted(record, way, actor, args.thread.as_ref(), args.place.as_ref(), None).await?;
        let node = self.node_for(record, actor, args.node.as_deref(), &granted).await?;
        let path = self.path_for(&args.path, &granted)?;
        let id = self.files.order_id("file-history");
        let order = HubFrame::FileHistory(FileHistoryOrder { id: id.clone(), authority: granted.authority.clone(), args: FileHistoryArgs { path, limit: args.limit, node: None, place: None, thread: None } });
        match self.ask(&node, id, order, STAT_WAIT).await? {
            NodeFrame::FileHistoryResult(result) => match (result.reply, result.error) {
                (_, Some(err)) => Err(err),
                (Some(reply), None) => Ok(reply),
                (None, None) => Err(machine("the machine said nothing of the history")),
            },
            _ => Err(machine("the machine answered something else")),
        }
    }

    /// An earlier version put back under `lease`, as a save of its own.
    /// Who may write what is looked at again first.
    pub async fn restore(&self, record: &Record, way: Option<&crate::way_in::WayIn>, lease: &WriteLease, snapshot_id: &str, expected_version: Option<FileVersion>, note: Option<String>) -> Result<FileCommitOutcome, FileWriteFailure> {
        let authority = self.still_granted(record, way, lease).await?;
        let args = FileRestoreArgs { path: lease.path.clone(), snapshot_id: snapshot_id.to_owned(), expected_version, lease_epoch: lease.epoch, note, ..FileRestoreArgs::default() };
        args.check().map_err(refused)?;
        let id = self.files.order_id("file-restore");
        let order = HubFrame::FileRestore(FileRestoreOrder { id: id.clone(), actor: lease.actor.clone(), authority, lease_epoch: lease.epoch, args });
        match self.ask(&lease.node, id, order, COMMIT_WAIT).await? {
            NodeFrame::FileRestoreResult(result) => match (result.outcome, result.error) {
                (_, Some(err)) => Err(err),
                (Some(outcome), None) => {
                    self.landed(record, lease, &outcome);
                    Ok(outcome)
                }
                (None, None) => Err(machine("the machine said nothing of the restore")),
            },
            _ => Err(machine("the machine answered something else")),
        }
    }

    /// Where `thread`'s `output_file` may land ([`OutputDestination`]),
    /// or why nowhere: a contact's conversation, a thread archived or that
    /// only reads, one in an Isolated VM or on an Agent-Managed server
    /// writes none. A thread in a cloud sandbox (its own, or a helper over
    /// another's link) writes in that sandbox's folder alone, over its link,
    /// never on an owner's machine; one on an owner's machine there, in its
    /// own folder or the one it was given ([`writable_roots`]). Never
    /// [`Writes::granted`], which saves nothing for a thread in a sandbox:
    /// that stays as it is.
    pub async fn output_destination(&self, way: &crate::way_in::WayIn, thread: &ThreadId) -> Result<OutputDestination, String> {
        let in_sandbox = way.places.sandbox_links()?.is_some_and(|links| links.helps_in_sandbox(thread));
        let id = thread.clone();
        let reach = way
            .record
            .read(move |store| match store.find::<Thread>(id.as_str())? {
                Some(row) => output_reach(store, &row),
                None => Ok(Err(format!("there is no thread {id}"))),
            })
            .await
            .map_err(|err| err.to_string())??;
        let sandbox = self.files.sandbox_of(thread).map(|sandbox| {
            let sight = SandboxSight { online: self.files.node_online(&sandbox.link), saves: self.files.sandbox_saves_files(&sandbox.link) };
            (sandbox, sight)
        });
        // Whether the thread may reach the machine it runs on, looked at
        // before the route is worked out: another project's Agent-Managed
        // server reads as one no longer paired.
        let reachable = match &reach.runtime {
            Some(pill_proto::EffectiveRuntime::Node { node }) => self.files.reachable_for(&way.record, &Actor::Thread { thread: thread.clone() }, node).await,
            _ => Ok(()),
        };
        route_output(thread, reach, in_sandbox, sandbox, |node| {
            if self.files.names_hub(Some(node.as_str())) {
                return Err("the hub's own machine saves no files here".into());
            }
            reachable.map_err(str::to_owned)?;
            if !self.state.saves_files(node) {
                return Err("this thread's machine runs a pill.dev from before saving files: update it, then retry".into());
            }
            Ok(())
        })
    }

    /// `thread`'s `output_file` (`path`, as [`output_file_path_check`]
    /// passed it) made ready before its program runs: where it lands
    /// ([`Writes::output_destination`]), its version read there and that it
    /// may be written (its folder there, never a link out of it, nor one
    /// no one saves), and its lease minted. Nothing runs when any fails.
    pub async fn output_file_lease(&self, way: &crate::way_in::WayIn, thread: &ThreadId, path: &str) -> Result<OutputFileLease, String> {
        let destination = self.output_destination(way, thread).await?;
        let path = match &destination.folder {
            Some(folder) => crate::files::in_folder(path, folder),
            None => path.to_owned(),
        };
        if let Some(why) = write_path_refused(&path) {
            return Err(format!("{path} is never written: {why}"));
        }
        let id = self.files.order_id("file-stat");
        let order = HubFrame::FileStat(FileStatOrder { id: id.clone(), authority: destination.authority.clone(), args: FileStatArgs { path, node: None, place: None, thread: None } });
        let reply = match self.ask(&destination.node, id, order, STAT_WAIT).await.map_err(|err| err.message)? {
            NodeFrame::FileStatResult(result) => match (result.reply, result.error) {
                (_, Some(err)) => return Err(err.message),
                (Some(reply), None) => reply,
                (None, None) => return Err("the machine said nothing of the file".into()),
            },
            _ => return Err("the machine answered something else".into()),
        };
        if !reply.writable {
            return Err(format!("{} is not this thread's to write", reply.path));
        }
        if let Some(why) = write_path_refused(&reply.path) {
            return Err(format!("{} is never written: {why}", reply.path));
        }
        let seen = reply.lease_epoch.unwrap_or(0);
        if seen > SEEN_MOST {
            return Err(format!("{} says a lease past any this hub mints wrote it: its history on that machine was changed by hand", reply.path));
        }
        let epoch = self.state.mint(&destination.node, &reply.path, seen).ok_or("no newer editing lease can be given for this file")?;
        let who = Actor::Thread { thread: thread.clone() };
        let actor = session_actor_key(&who, None)?.ok_or("only a thread writes `output_file`")?;
        let lease = WriteLease {
            node: destination.node.clone(),
            path: reply.path,
            epoch,
            actor,
            authority: destination.authority.clone(),
            version: reply.version,
            minted: Instant::now(),
            ttl: AGENT_LEASE_TTL,
            who,
            session: None,
            asked: Some(thread.clone()),
            place: None,
        };
        Ok(OutputFileLease { lease, destination })
    }

    /// A run's output written to its `output_file`: staged a chunk of at
    /// most 1 MiB at a time, its hash checked on the machine, then, where
    /// the thread may still write there (looked at again: archived, made a
    /// reader, its sandbox or folder changed while it ran writes nothing),
    /// committed only over the version read before the run. Its path
    /// checked against the wiki's watched paths once it lands.
    pub async fn write_output_file(&self, way: &crate::way_in::WayIn, thread: &ThreadId, target: &OutputFileLease, bytes: &[u8]) -> Result<(), String> {
        let staged = self.stage_bytes(&target.lease, bytes).await.map_err(|err| err.message)?;
        self.commit_output_file_stage(way, thread, target, &staged.token).await
    }

    /// One chunk of an `output_file` written as it is read, as
    /// [`Writes::stage_chunk`] stages it: the save's token. The caller drops
    /// a stage it gives up ([`Writes::abort_output_file_stage`]) and puts a
    /// whole one in place ([`Writes::commit_output_file_stage`]).
    pub(crate) async fn stage_output_chunk(&self, target: &OutputFileLease, token: Option<&str>, offset: u64, bytes: &[u8], last: bool, sha256: Option<&str>) -> Result<String, String> {
        let reply = self.stage_chunk(&target.lease, token, offset, bytes, last, sha256).await.map_err(|err| err.message)?;
        Ok(reply.token)
    }

    /// An `output_file` given up part way: that stage dropped on its
    /// machine.
    pub(crate) async fn abort_output_file_stage(&self, target: &OutputFileLease, token: &str) {
        self.abort_quietly(&target.lease, token).await;
    }

    /// A whole staged `output_file` put in place, however it was staged:
    /// where the thread may still write there, over the version read before
    /// the run alone; else its stage is dropped.
    pub(crate) async fn commit_output_file_stage(&self, way: &crate::way_in::WayIn, thread: &ThreadId, target: &OutputFileLease, token: &str) -> Result<(), String> {
        let lease = &target.lease;
        let still = match lease.live() {
            Ok(()) => self.output_destination(way, thread).await,
            Err(err) => Err(err.message),
        };
        let authority = match still {
            Ok(now) if now == target.destination => now.authority,
            Ok(_) => {
                self.abort_quietly(lease, token).await;
                return Err("this thread's folder changed while it ran: `output_file` was not written".into());
            }
            Err(why) => {
                self.abort_quietly(lease, token).await;
                return Err(why);
            }
        };
        let args = FileCommitArgs {
            path: lease.path.clone(),
            token: token.to_owned(),
            expected_version: Some(lease.version.clone()),
            lease_epoch: lease.epoch,
            note: Some("integration_exec output_file".into()),
            without_snapshot: target.destination.sandbox,
            ..FileCommitArgs::default()
        };
        if let Err(why) = args.check() {
            self.abort_quietly(lease, token).await;
            return Err(why);
        }
        let id = self.files.order_id("file-commit");
        let order = HubFrame::FileCommit(FileCommitOrder { id: id.clone(), actor: lease.actor.clone(), authority, lease_epoch: lease.epoch, args });
        let outcome = match self.ask(&lease.node, id, order, COMMIT_WAIT).await {
            Ok(NodeFrame::FileCommitResult(result)) => match (result.outcome, result.error) {
                (_, Some(err)) => Err(err.message),
                (Some(outcome), None) => Ok(outcome),
                (None, None) => Err("the machine said nothing of the commit".to_owned()),
            },
            Ok(_) => Err("the machine answered something else".to_owned()),
            Err(err) => Err(err.message),
        };
        match outcome {
            Ok(outcome @ FileCommitOutcome::Committed { .. }) => {
                self.landed(&way.record, lease, &outcome);
                Ok(())
            }
            Ok(FileCommitOutcome::Conflict { .. }) => {
                self.abort_quietly(lease, token).await;
                Err(format!("{} changed while the program ran: `output_file` was not written", lease.path))
            }
            Ok(FileCommitOutcome::StaleLease { .. }) => Err(format!("{} was written by another save while the program ran: `output_file` was not written", lease.path)),
            Err(why) => {
                self.abort_quietly(lease, token).await;
                Err(why)
            }
        }
    }

    /// Every save `actor` is staging on `node` dropped, or with `token`
    /// that one alone: how many.
    async fn release_on(&self, node: &NodeId, actor: &str, token: Option<&str>) -> Result<u64, FileWriteFailure> {
        let id = self.files.order_id("file-abort");
        let order = HubFrame::FileAbortStages(FileAbortStages { id: id.clone(), actor: actor.to_owned(), token: token.map(str::to_owned) });
        match self.ask(node, id, order, STAGE_WAIT).await? {
            NodeFrame::FileStagesAborted(result) => match result.error {
                Some(err) => Err(err),
                None => Ok(result.aborted),
            },
            _ => Err(machine("the machine answered something else")),
        }
    }

    /// An editing session of `actor`'s ended (an editor closed, a thread
    /// ended or its connection went): every save it is staging on every
    /// connected machine that saves files is dropped at once, the machines
    /// asked side by side, rather than left until it sits idle. With
    /// `session`, that session's saves alone ([`session_actor_key`]);
    /// without, those saved under no session. How many.
    pub async fn release_session_stages(&self, actor: &Actor, session: Option<&str>) -> u64 {
        let key = match session_actor_key(actor, session) {
            Ok(Some(key)) => key,
            Ok(None) => return 0,
            Err(why) => {
                eprintln!("pill-hub: no saves dropped: {why}");
                return 0;
            }
        };
        let nodes: Vec<NodeId> = self.files.connected_nodes().into_iter().filter(|node| self.state.saves_files(node)).collect();
        let asks = nodes.iter().map(|node| self.release_on(node, &key, None));
        let mut dropped = 0;
        for (node, done) in nodes.iter().zip(futures_util::future::join_all(asks).await) {
            match done {
                Ok(count) => dropped += count,
                Err(err) => eprintln!("pill-hub: the saves of {key} on {node} could not be dropped: {}", err.message),
            }
        }
        dropped
    }

    /// What `session` of `actor`'s staged on `node` dropped, once a save
    /// was given up on part way with a chunk of it perhaps still on its way
    /// or being written there: a node leaves a save it is writing to finish,
    /// so it is asked at once and again [`STAGE_WAIT`] later, when that
    /// chunk is in. A node that is away, or says nothing, is asked again
    /// every [`STAGE_WAIT`], up to [`LATE_DROPS_MOST`] times: counted from
    /// one ask to the next, the wait for its answer within it.
    pub(crate) async fn drop_late_stages(&self, node: &NodeId, actor: &Actor, session: &str) {
        let Ok(Some(key)) = session_actor_key(actor, Some(session)) else { return };
        let mut pace = tokio::time::interval_at(tokio::time::Instant::now() + STAGE_WAIT, STAGE_WAIT);
        let mut dropped = self.release_on(node, &key, None).await;
        for _ in 0..LATE_DROPS_MOST {
            pace.tick().await;
            dropped = self.release_on(node, &key, None).await;
            if dropped.is_ok() {
                return;
            }
        }
        if let Err(err) = dropped {
            eprintln!("pill-hub: the saves of {key} on {node} could not be dropped: {}", err.message);
        }
    }
}

// ------------------------------------------------- an agent's writes on the owner's machines

/// `files_write_on_node`: a file created or replaced whole on a connected
/// machine, as a save is (`file.stat`, `file.stage`, `file.commit`).
pub const WRITE_TOOL: &str = "files_write_on_node";
/// `files_edit_on_node`: an exact text replaced in a file there.
pub const EDIT_TOOL: &str = "files_edit_on_node";
/// `files_move_on_node`: a file or folder moved or renamed there.
pub const MOVE_TOOL: &str = "files_move_on_node";
/// `files_delete_on_node`: a file (kept first) or an empty folder deleted.
pub const DELETE_TOOL: &str = "files_delete_on_node";
/// `files_mkdir_on_node`: a folder made there.
pub const MKDIR_TOOL: &str = "files_mkdir_on_node";
/// `files_send_to_node`: a file of the thread's own (in its cloud sandbox, or
/// on its machine), or one the hub keeps, carried to a machine a chunk at a
/// time, never through the thread's context ([`send`]).
pub const SEND_TOOL: &str = "files_send_to_node";
/// An agent's writes on the owner's machines: the hub's own tools (never
/// the record's commands or reads, so no View or Sidebar Page writes a
/// disk), a worker's and every tier above it (`tools::WORKER_TOOLS`), held
/// from a thread that only reads (`tools::READS_ONLY_HELD`).
pub const AGENT_WRITE_TOOLS: [&str; 6] = [WRITE_TOOL, EDIT_TOOL, MOVE_TOOL, DELETE_TOOL, MKDIR_TOOL, SEND_TOOL];

/// Whether a tool is one of [`AGENT_WRITE_TOOLS`].
pub fn is_agent_write_tool(tool: &str) -> bool {
    AGENT_WRITE_TOOLS.contains(&tool)
}

/// What a thread in a contact's conversation is told.
const CONTACT_WRITES_NOTHING: &str = "this conversation can't change files on the owner's machines";
/// What a thread in a cloud sandbox is told where its change would land there.
const OWN_SANDBOX_NEVER_WRITTEN: &str = "this thread runs in a cloud sandbox, never written through files_*: change files there with your own tools, or name one of the owner's machines as `node`";
/// What a thread naming the hub is told.
const HUB_NEVER_WRITTEN: &str = "the hub's own machine is never written through files_*: name a connected machine";

/// The agent write tools, as a thread is offered them: compact, each well
/// under 2 KB as sent.
pub fn agent_write_specs() -> Vec<pill_proto::wire::ToolSpec> {
    use pill_proto::wire::ToolSpec;
    use serde_json::json;
    let text = |description: &str| json!({ "type": "string", "description": description });
    let flag = |description: &str| json!({ "type": "boolean", "description": description });
    let machine = || json!({ "type": "string", "description": "Machine name or id." });
    let place = || json!({ "type": "string", "description": "Or a place id." });
    let spec = |name: &str, description: &str, label: &str, properties: serde_json::Value, required: &[&str]| ToolSpec {
        name: name.to_owned(),
        description: description.to_owned(),
        input: crate::tools::compact_schema(json!({ "type": "object", "properties": properties, "required": required })),
        label: Some(label.to_owned()),
        reads: false,
    };
    vec![
        spec(
            WRITE_TOOL,
            "Create or replace a file on a machine (`node`: its name or `nod_...` id, from `places_list`): `content` or `base64`, at most 8 MiB. What it replaces is kept first. A file you have, to 64 MiB: `files_send_to_node`.",
            "Write a file on a machine",
            json!({
                "node": machine(),
                "place": place(),
                "path": text("Full or ~/ path."),
                "content": text("Text."),
                "base64": text("Or bytes, base64."),
                "create_parents": flag("Make missing folders."),
                "create_only": flag("Only if not there."),
                "expected_sha256": text("Only if still this content."),
                "note": text("Why."),
            }),
            &["path"],
        ),
        spec(
            EDIT_TOOL,
            "Replace exact text in a UTF-8 file on a machine: `old_text` must match once, or say `replace_all`. What it replaces is kept first.",
            "Edit a file on a machine",
            json!({
                "node": machine(),
                "place": place(),
                "path": text("Full or ~/ path."),
                "old_text": text("Exact text to replace."),
                "new_text": text("Its replacement."),
                "replace_all": flag("Every match."),
                "expected_sha256": text("Only if still this content."),
                "note": text("Why."),
            }),
            &["path", "old_text", "new_text"],
        ),
        spec(
            MOVE_TOOL,
            "Move or rename a file or folder on a machine. What is at `to` is replaced only with `overwrite`, a file kept first.",
            "Move a file on a machine",
            json!({
                "node": machine(),
                "place": place(),
                "from": text("Full or ~/ path."),
                "to": text("Full or ~/ path."),
                "overwrite": flag("Replace a file or empty folder."),
                "create_parents": flag("Make missing folders."),
                "note": text("Why."),
            }),
            &["from", "to"],
        ),
        spec(
            DELETE_TOOL,
            "Delete a file (kept first) or an empty folder on a machine.",
            "Delete a file on a machine",
            json!({
                "node": machine(),
                "place": place(),
                "path": text("Full or ~/ path."),
                "expected_sha256": text("Only if still this content."),
                "note": text("Why."),
            }),
            &["path"],
        ),
        spec(
            MKDIR_TOOL,
            "Make a folder on a machine, and missing ones above it unless `parents` is false.",
            "Make a folder on a machine",
            json!({
                "node": machine(),
                "place": place(),
                "path": text("Full or ~/ path."),
                "parents": flag("Default true."),
            }),
            &["path"],
        ),
        spec(
            SEND_TOOL,
            "Send a file to a machine, at most 64 MiB, never through your context: one of `from` (your workspace's), `attachment`, `wiki_asset` or `deliverable`. What it replaces is kept first.",
            "Send a file to a machine",
            json!({
                "node": machine(),
                "place": place(),
                "path": text("Full or ~/ path there."),
                "from": text("Your file's path."),
                "attachment": text("Or a kept file, `att_...`."),
                "wiki_asset": text("Or a wiki picture, `was_...`."),
                "project": text("Its wiki's, if not yours."),
                "contact": text("Or its contact's."),
                "deliverable": text("Or a deliverable, `del_...`."),
                "revision": text("Its revision, `rev_...`."),
                "create_parents": flag("Make missing folders."),
                "create_only": flag("Only if not there."),
                "expected_sha256": text("Only if still this content."),
                "note": text("Why."),
            }),
            &["path"],
        ),
    ]
}

/// What the record says of a thread that would change files on the
/// owner's machines ([`agent_write_refusal`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AgentWriteFacts {
    /// A contact's conversation (by its row, or as the way in reads its sender).
    pub contact: bool,
    pub archived: bool,
    /// It only reads ([`crate::runner::reads_only_of`]).
    pub reads_only: bool,
    /// Where it runs away from the owner's machines ([`isolated_kind`]).
    pub isolated: Option<TargetKind>,
    /// Its run is in an Isolated VM, as the record resolves it.
    pub runtime_vm: bool,
}

/// Why a thread may change no file on the owner's machines, if it may
/// not: a contact's conversation, a thread archived or that only reads,
/// or one in an Isolated VM. Every other thread of the owner's (the
/// member's own, the hub's, his assistant's, Home's and Work's, a Hive, a
/// worker) may, at once and with no ask: on a machine of his, or in a
/// cloud sandbox (Home Sandbox, `boat.dev`), whose threads reach his
/// machines through the hub as they read them.
pub(crate) fn agent_write_refusal(facts: &AgentWriteFacts) -> Option<&'static str> {
    if facts.contact {
        return Some(CONTACT_WRITES_NOTHING);
    }
    if facts.archived {
        return Some("an archived thread changes no files");
    }
    if facts.reads_only {
        return Some("a thread that only reads changes no files on the owner's machines");
    }
    if facts.runtime_vm || matches!(facts.isolated, Some(TargetKind::Vm)) {
        return Some("a thread in an isolated VM cannot write files on the owner's machines");
    }
    None
}

/// A path an agent names to change: as for a read ([`crate::files::agent_path`]),
/// full or under `~` (never in a folder of its own: the machine is named),
/// and never one no one writes ([`write_path_refused`]).
fn agent_write_path(path: &str) -> Result<String, String> {
    let path = crate::files::agent_path(path)?;
    let bare = path.strip_prefix("file://").unwrap_or(&path).to_owned();
    let full = bare.starts_with('/') || bare == "~" || bare.starts_with("~/") || bare.starts_with('\\') || bare.as_bytes().get(1) == Some(&b':');
    if !full {
        return Err(format!("{bare}: name a full path (`/srv/a.txt`) or one under ~ (`~/notes/a.md`)"));
    }
    if let Some(why) = write_path_refused(&bare) {
        return Err(format!("{bare} is never written: {why}"));
    }
    Ok(bare)
}

/// Refuses `paths` where one's name, or where it lies, says it holds keys or
/// logins: the machine refuses it as well.
fn no_secret_named(paths: &[String]) -> Result<(), String> {
    for path in paths {
        let leaf = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default();
        if pill_files::recent::secret_name(leaf) || pill_proto::node_files::host_read(path) == pill_proto::node_files::HostRead::Never {
            return Err(format!("{path} is never written: its name says it holds keys or logins"));
        }
    }
    Ok(())
}

/// What `expected_sha256` and `create_only` may say of a whole file written.
fn replaces_ok(create_only: bool, expected_sha256: Option<&str>) -> Result<(), String> {
    if expected_sha256.is_some_and(|sha| !pill_proto::node_files::sha256_hex_ok(sha)) {
        return Err("`expected_sha256` is 64 hex digits".into());
    }
    if create_only && expected_sha256.is_some() {
        return Err("`create_only` writes a file not there yet: leave out `expected_sha256`".into());
    }
    Ok(())
}

/// The version a whole file is committed over, held to what the call says
/// of the one there (`reply`): none there (`create_only`), that content
/// (`expected_sha256`), or whatever is there.
fn expected_there(reply: &FileStatReply, create_only: bool, expected_sha256: Option<&str>) -> Result<Option<FileVersion>, String> {
    if create_only {
        if reply.version.exists {
            return Err(format!("{} is there already: leave out `create_only` to replace it", reply.path));
        }
        return Ok(Some(FileVersion::absent()));
    }
    let Some(sha) = expected_sha256 else { return Ok(None) };
    if !reply.version.exists || !sha.eq_ignore_ascii_case(&reply.version.sha256) {
        return Err(format!("{} is no longer that content: read it again", reply.path));
    }
    Ok(Some(reply.version.clone()))
}

/// What an agent's change does, for the member's yes to it to stand for no
/// other: a hash of each of `parts`, told apart by its length.
fn change_of(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part);
    }
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The folder `path` lies in, as named: none for a top folder.
fn parent_named(path: &str) -> Option<String> {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let at = trimmed.rfind(['/', '\\'])?;
    let parent = &trimmed[..at];
    (!parent.is_empty() && parent != "~").then(|| parent.to_owned())
}

fn shape(tool: &str) -> impl Fn(serde_json::Error) -> String + '_ {
    move |err| format!("the arguments of `{tool}`: {err}")
}

fn note_ok(note: Option<&str>) -> Result<(), String> {
    if note.is_some_and(|note| !pill_proto::node_files::write_text_ok(note, pill_proto::node_files::WRITE_NOTE_CHARS_MOST)) {
        return Err(format!("a note is one line of at most {} characters", pill_proto::node_files::WRITE_NOTE_CHARS_MOST));
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct WriteArgs {
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    place: Option<PlaceId>,
    path: String,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    base64: Option<String>,
    #[serde(default)]
    create_parents: bool,
    #[serde(default)]
    create_only: bool,
    #[serde(default)]
    expected_sha256: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(serde::Deserialize)]
struct EditArgs {
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    place: Option<PlaceId>,
    path: String,
    old_text: String,
    new_text: String,
    #[serde(default)]
    replace_all: bool,
    #[serde(default)]
    expected_sha256: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(serde::Deserialize)]
struct MoveArgs {
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    place: Option<PlaceId>,
    from: String,
    to: String,
    #[serde(default)]
    overwrite: bool,
    #[serde(default)]
    create_parents: bool,
    #[serde(default)]
    note: Option<String>,
}

#[derive(serde::Deserialize)]
struct DeleteArgs {
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    place: Option<PlaceId>,
    path: String,
    #[serde(default)]
    expected_sha256: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(serde::Deserialize)]
struct MkdirArgs {
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    place: Option<PlaceId>,
    path: String,
    #[serde(default)]
    parents: Option<bool>,
}

/// Where an agent's change lands: the machine, the paths as named
/// (checked), and what it may write there.
struct AgentTarget {
    node: NodeId,
    paths: Vec<String>,
    authority: WriteAuthority,
}

/// One call of an agent write tool by `thread`: its answer, or why not.
pub async fn call(way: &crate::way_in::WayIn, thread: &ThreadId, tool: &str, args: &serde_json::Value) -> (String, Option<String>) {
    let Some(files) = way.files() else { return (String::new(), Some("this hub reaches no machines".into())) };
    let writes = files.writes();
    let args = if args.is_null() { serde_json::json!({}) } else { args.clone() };
    let done = match tool {
        WRITE_TOOL => Box::pin(writes.agent_write(way, thread, args)).await,
        EDIT_TOOL => Box::pin(writes.agent_edit(way, thread, args)).await,
        MOVE_TOOL => Box::pin(writes.agent_move(way, thread, args)).await,
        DELETE_TOOL => Box::pin(writes.agent_delete(way, thread, args)).await,
        MKDIR_TOOL => Box::pin(writes.agent_mkdir(way, thread, args)).await,
        SEND_TOOL => Box::pin(writes.agent_send(way, thread, args)).await,
        other => Err(format!("`{other}` is not a write of files on a machine")),
    };
    match done {
        Ok(value) => (value.to_string(), None),
        // The machine's word that a link led outside the thread's folders.
        Err(why) => (String::new(), Some(crate::folder_access::with_how_to_ask(why))),
    }
}

impl Writes<'_> {
    /// Whether `thread` may change files on the owner's machines now
    /// ([`agent_write_refusal`]), read afresh from the record.
    pub(crate) async fn agent_may(&self, way: &crate::way_in::WayIn, thread: &ThreadId) -> Result<(), String> {
        let sender_contact = matches!(way.sender_of(&Actor::Thread { thread: thread.clone() }).await, crate::attachments::Sender::Contact(_));
        let id = thread.clone();
        let facts = way
            .record
            .read(move |store| {
                let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(Err(format!("there is no thread {id}"))) };
                Ok(Ok(AgentWriteFacts {
                    contact: row.contact_conversation(),
                    archived: row.state == ThreadState::Archived,
                    reads_only: crate::runner::reads_only_of(store, &row)?,
                    isolated: isolated_kind(store, &row)?,
                    runtime_vm: matches!(crate::access_policy::runtime_of(store, &row)?, Some(pill_proto::EffectiveRuntime::Vm { .. })),
                }))
            })
            .await
            .map_err(|err| err.to_string())??;
        let facts = AgentWriteFacts { contact: facts.contact || sender_contact, ..facts };
        match agent_write_refusal(&facts) {
            Some(why) => Err(why.to_owned()),
            None => Ok(()),
        }
    }

    /// Where an agent's change of `paths` lands, as a read's would: a place
    /// named first (one across a sealed wall is never told apart from one
    /// not there), never the hub's own machine, each path held to the walls
    /// of sealed compartments (another thread's own folder it does not see
    /// refused as one not there), the machine named or meant, never another
    /// project's Agent-Managed server, and one that writes for agents.
    async fn agent_target(&self, way: &crate::way_in::WayIn, thread: &ThreadId, node: Option<&str>, place: Option<&PlaceId>, paths: &[&str]) -> Result<AgentTarget, String> {
        let actor = Actor::Thread { thread: thread.clone() };
        let paths: Vec<String> = paths.iter().map(|path| agent_write_path(path)).collect::<Result<_, _>>()?;
        let found = crate::files::find_place(&way.record, &actor, place).await?;
        if self.files.names_hub(node) {
            return Err(HUB_NEVER_WRITTEN.into());
        }
        let mut allowed: Vec<String> = Vec::new();
        for path in &paths {
            for thread in Box::pin(self.files.walls_for(&way.record, &actor, Some(thread), path, false)).await? {
                if !allowed.contains(&thread) {
                    allowed.push(thread);
                }
            }
        }
        let node = self.files.node_resolved(&way.record, &actor, node, found.as_ref()).await?;
        self.files.managed_read_ok(&way.record, &actor, &node).await?;
        // A cloud sandbox's link is a thread's own disk, never one of the
        // owner's machines: said so, never told to update. Its own, meant
        // by naming no machine or by its link's id, is told how to write
        // there and on a machine, never that raw id.
        if self.files.runs_in_sandbox_at(&way.record, thread, &node).await? {
            return Err(OWN_SANDBOX_NEVER_WRITTEN.into());
        }
        if self.files.is_sandbox_link(&node) {
            return Err(format!("{} is a cloud sandbox: never written through files_*", self.files.name_of(&node)));
        }
        if !self.files.takes_agent_writes(&node) {
            return Err(crate::files::needs_update(&self.files.name_of(&node), "writing files for agents"));
        }
        allowed.sort();
        // Under fine-grained folder access: only in the folders the thread
        // is allowed there, which the machine holds it to as well.
        let named: Vec<&str> = paths.iter().map(String::as_str).collect();
        let authority = match Box::pin(self.files.held_to(&way.record, &actor, &node, &named)).await? {
            Some(held) => WriteAuthority::Agent { allowed_threads: allowed, roots: Some(held.roots), thread: held.thread },
            None => WriteAuthority::agent(allowed),
        };
        Ok(AgentTarget { node, paths, authority })
    }

    /// The member's yes to an agent's change, where its approvals ask for one
    /// ([`Files::confirm_host_file`]), before the machine is asked anything:
    /// never for a path that is never changed, refused first. A yes is to
    /// this change alone (`change`: what it writes, or how it moves).
    /// Having waited for it, that the thread may still change files at all,
    /// and what it may write there, are read again.
    async fn agent_confirmed(&self, way: &crate::way_in::WayIn, thread: &ThreadId, op: HostOp, target: AgentTarget, change: &str) -> Result<AgentTarget, String> {
        self.agent_asked(way, thread, op, target, change).await.map(|(target, _)| target)
    }

    /// [`Writes::agent_confirmed`], and whether the member was asked, and so
    /// waited for.
    async fn agent_asked(&self, way: &crate::way_in::WayIn, thread: &ThreadId, op: HostOp, target: AgentTarget, change: &str) -> Result<(AgentTarget, bool), String> {
        no_secret_named(&target.paths)?;
        let paths: Vec<&str> = target.paths.iter().map(String::as_str).collect();
        let asked = self.files.confirm_host_file(&way.record, &Actor::Thread { thread: thread.clone() }, op, &target.node, &paths, change).await?;
        self.agent_may(way, thread).await?;
        if !asked {
            return Ok((target, false));
        }
        let now = Box::pin(self.agent_target(way, thread, Some(target.node.as_str()), None, &paths)).await?;
        if now.node != target.node {
            return Err("this machine is no longer the one named".into());
        }
        Ok((now, true))
    }

    /// A file's version on `node` for an agent's change, and whether it
    /// may write it.
    async fn agent_stat(&self, node: &NodeId, authority: &WriteAuthority, path: &str) -> Result<FileStatReply, String> {
        let id = self.files.order_id("file-stat");
        let order = HubFrame::FileStat(FileStatOrder { id: id.clone(), authority: authority.clone(), args: FileStatArgs { path: path.to_owned(), node: None, place: None, thread: None } });
        match self.files.ask_within(node, id, order, STAT_WAIT).await? {
            NodeFrame::FileStatResult(result) => match (result.reply, result.error) {
                (_, Some(err)) => Err(err.message),
                (Some(reply), None) => Ok(reply),
                (None, None) => Err("the machine said nothing of the file".into()),
            },
            _ => Err("the machine answered something else".into()),
        }
    }

    /// A new lease for an agent's change of the file `reply` names.
    fn agent_mint(&self, node: &NodeId, reply: &FileStatReply) -> Result<u64, String> {
        let seen = reply.lease_epoch.unwrap_or(0);
        if seen > SEEN_MOST {
            return Err(format!("{} says a lease past any this hub mints wrote it: its history on that machine was changed by hand", reply.path));
        }
        self.state.mint(node, &reply.path, seen).ok_or_else(|| "no newer editing lease can be given for this file".to_owned())
    }

    /// A folder made on `node` for an agent: the node's answer.
    async fn agent_mkdir_on(&self, node: &NodeId, actor: &str, authority: &WriteAuthority, path: &str, parents: bool) -> Result<pill_proto::node_files::FileMkdirReply, String> {
        let id = self.files.order_id("file-mkdir");
        let order = HubFrame::FileMkdir(FileMkdirOrder { id: id.clone(), actor: actor.to_owned(), authority: authority.clone(), args: pill_proto::node_files::FileMkdirArgs { path: path.to_owned(), parents } });
        match self.files.ask_within(node, id, order, STAT_WAIT).await? {
            NodeFrame::FileMkdirResult(result) => match (result.reply, result.error) {
                (_, Some(err)) => Err(err.message),
                (Some(reply), None) => Ok(reply),
                (None, None) => Err("the machine said nothing of the folder".into()),
            },
            _ => Err("the machine answered something else".into()),
        }
    }

    /// `files_write_on_node`: a file created or replaced whole, staged a
    /// chunk at a time and committed under a lease minted here, over the
    /// version read (none, with `create_only`; that content, with
    /// `expected_sha256`), what it replaces kept first. Who may write is
    /// looked at again before the commit.
    async fn agent_write(&self, way: &crate::way_in::WayIn, thread: &ThreadId, args: serde_json::Value) -> Result<serde_json::Value, String> {
        let asked: WriteArgs = crate::tool_args::from_args(args).map_err(shape(WRITE_TOOL))?;
        let bytes = match (asked.content, asked.base64.as_deref()) {
            (Some(text), None) => text.into_bytes(),
            (None, Some(encoded)) => crate::pictures::base64_decode(encoded.trim()).map_err(|_| "`base64` is not base64".to_owned())?,
            (Some(_), Some(_)) => return Err("name the bytes once: `content` or `base64`, never both".into()),
            (None, None) => return Err("name what to write: `content` (text) or `base64`".into()),
        };
        if bytes.len() as u64 > pill_proto::node_files::NODE_WRITE_MOST {
            return Err(format!("a write holds at most {} bytes", pill_proto::node_files::NODE_WRITE_MOST));
        }
        replaces_ok(asked.create_only, asked.expected_sha256.as_deref())?;
        note_ok(asked.note.as_deref())?;
        self.agent_may(way, thread).await?;
        let target = self.agent_target(way, thread, asked.node.as_deref(), asked.place.as_ref(), &[&asked.path]).await?;
        // A file whose name says it holds secrets is refused before any
        // folder is made for it.
        let change = change_of(&[&bytes, &[u8::from(asked.create_only), u8::from(asked.create_parents)], asked.expected_sha256.as_deref().unwrap_or_default().as_bytes()]);
        let target = self.agent_confirmed(way, thread, HostOp::Write, target, &change).await?;
        let path = target.paths[0].clone();
        let who = Actor::Thread { thread: thread.clone() };
        let actor = session_actor_key(&who, None)?.ok_or("only a thread writes here")?;
        if asked.create_parents {
            if let Some(parent) = parent_named(&path) {
                self.agent_mkdir_on(&target.node, &actor, &target.authority, &parent, true).await?;
            }
        }
        let reply = self.agent_stat_to_write(&target, &path).await?;
        let created = !reply.version.exists;
        let expected = expected_there(&reply, asked.create_only, asked.expected_sha256.as_deref())?;
        let lease = self.agent_lease(&target, reply, who, actor)?;
        let staged = self.stage_bytes(&lease, &bytes).await.map_err(|err| err.message)?;
        let note = asked.note.unwrap_or_else(|| WRITE_TOOL.to_owned());
        let (new_version, snapshot_id) = self.agent_commit(way, thread, &lease, &path, &staged.token, expected, note).await?;
        Ok(serde_json::json!({
            "node": lease.node,
            "path": lease.path,
            "bytes": bytes.len(),
            "sha256": new_version.sha256,
            "size": new_version.size,
            "mtime_ns": new_version.mtime_ns,
            "snapshot_id": snapshot_id,
            "created": created,
        }))
    }

    /// [`Writes::agent_stat`] of a file an agent would write whole at
    /// `path`: refused where the machine says it may not, or resolved it to
    /// one never written.
    async fn agent_stat_to_write(&self, target: &AgentTarget, path: &str) -> Result<FileStatReply, String> {
        let reply = self.agent_stat(&target.node, &target.authority, path).await?;
        if !reply.writable {
            return Err(format!("{} is not this thread's to write: the machine's user may not, or it holds keys, logins or Pill's own state", reply.path));
        }
        if let Some(why) = write_path_refused(&reply.path) {
            return Err(format!("{} is never written: {why}", reply.path));
        }
        Ok(reply)
    }

    /// An agent's lease on the file `reply` names on `target`, for a save of
    /// it whole: in process alone, as every lease is.
    fn agent_lease(&self, target: &AgentTarget, reply: FileStatReply, who: Actor, actor: String) -> Result<WriteLease, String> {
        let epoch = self.agent_mint(&target.node, &reply)?;
        Ok(WriteLease {
            node: target.node.clone(),
            path: reply.path,
            epoch,
            actor,
            authority: target.authority.clone(),
            version: reply.version,
            minted: Instant::now(),
            ttl: AGENT_LEASE_TTL,
            asked: who.thread().cloned(),
            who,
            session: None,
            place: None,
        })
    }

    /// Whether `thread` may still change `path` on `node`, looked at again:
    /// that it may change files at all ([`Writes::agent_may`]), and what it
    /// may write there now ([`Writes::agent_target`]). A thread archived or
    /// made a reader meanwhile, or a wall sealed, is refused.
    async fn agent_still(&self, way: &crate::way_in::WayIn, thread: &ThreadId, node: &NodeId, path: &str) -> Result<AgentTarget, String> {
        self.agent_may(way, thread).await?;
        let now = Box::pin(self.agent_target(way, thread, Some(node.as_str()), None, &[path])).await?;
        if now.node != *node {
            return Err("this machine is no longer the one named".into());
        }
        Ok(now)
    }

    /// A whole save staged under `lease` (`token`) put in place for an
    /// agent, over `expected` where it names a version, what it replaces
    /// kept first: the version there now, and the one kept. Who may write is
    /// looked at again just before ([`Writes::agent_still`], of `path` as it
    /// was named); the stage dropped wherever nothing lands.
    #[allow(clippy::too_many_arguments)]
    async fn agent_commit(&self, way: &crate::way_in::WayIn, thread: &ThreadId, lease: &WriteLease, path: &str, token: &str, expected: Option<FileVersion>, note: String) -> Result<(FileVersion, Option<String>), String> {
        let still = match lease.live() {
            Ok(()) => self.agent_still(way, thread, &lease.node, path).await,
            Err(err) => Err(err.message),
        };
        let authority = match still {
            Ok(now) => now.authority,
            Err(why) => {
                self.abort_quietly(lease, token).await;
                return Err(why);
            }
        };
        let args = FileCommitArgs { path: lease.path.clone(), token: token.to_owned(), expected_version: expected, lease_epoch: lease.epoch, note: Some(note), ..FileCommitArgs::default() };
        if let Err(why) = args.check() {
            self.abort_quietly(lease, token).await;
            return Err(why);
        }
        let id = self.files.order_id("file-commit");
        let order = HubFrame::FileCommit(FileCommitOrder { id: id.clone(), actor: lease.actor.clone(), authority, lease_epoch: lease.epoch, args });
        let outcome = match self.files.ask_within(&lease.node, id, order, COMMIT_WAIT).await {
            Ok(NodeFrame::FileCommitResult(result)) => match (result.outcome, result.error) {
                (_, Some(err)) => Err(err.message),
                (Some(outcome), None) => Ok(outcome),
                (None, None) => Err("the machine said nothing of the commit".to_owned()),
            },
            Ok(_) => Err("the machine answered something else".to_owned()),
            Err(why) => Err(why),
        };
        match outcome {
            Ok(outcome @ FileCommitOutcome::Committed { .. }) => {
                self.landed(&way.record, lease, &outcome);
                let FileCommitOutcome::Committed { new_version, snapshot_id, .. } = outcome else { unreachable!() };
                Ok((new_version, snapshot_id))
            }
            Ok(FileCommitOutcome::Conflict { .. }) => {
                self.abort_quietly(lease, token).await;
                Err(format!("{} changed meanwhile: read it again, then write", lease.path))
            }
            Ok(FileCommitOutcome::StaleLease { .. }) => Err(format!("{} was written by a newer save meanwhile: read it again, then write", lease.path)),
            Err(why) => {
                self.abort_quietly(lease, token).await;
                Err(why)
            }
        }
    }

    /// `files_edit_on_node`: the file's version read and a lease minted
    /// here, then read, changed and saved on its machine in one go
    /// (`file.edit`), what it replaces kept first.
    async fn agent_edit(&self, way: &crate::way_in::WayIn, thread: &ThreadId, args: serde_json::Value) -> Result<serde_json::Value, String> {
        let asked: EditArgs = crate::tool_args::from_args(args).map_err(shape(EDIT_TOOL))?;
        let mut edit = pill_proto::node_files::FileEditArgs { path: asked.path.clone(), old_text: asked.old_text, new_text: asked.new_text, replace_all: asked.replace_all, expected_sha256: asked.expected_sha256, note: asked.note };
        edit.check()?;
        self.agent_may(way, thread).await?;
        let target = self.agent_target(way, thread, asked.node.as_deref(), asked.place.as_ref(), &[&asked.path]).await?;
        let change = change_of(&[edit.old_text.as_bytes(), edit.new_text.as_bytes(), &[u8::from(edit.replace_all)], edit.expected_sha256.as_deref().unwrap_or_default().as_bytes()]);
        let target = self.agent_confirmed(way, thread, HostOp::Edit, target, &change).await?;
        let actor = session_actor_key(&Actor::Thread { thread: thread.clone() }, None)?.ok_or("only a thread writes here")?;
        let reply = self.agent_stat(&target.node, &target.authority, &target.paths[0]).await?;
        if !reply.version.exists {
            return Err(format!("{} is not there: write it whole with `{WRITE_TOOL}`", reply.path));
        }
        if !reply.writable {
            return Err(format!("{} is not this thread's to write: the machine's user may not, or it holds keys, logins or Pill's own state", reply.path));
        }
        let epoch = self.agent_mint(&target.node, &reply)?;
        edit.path = reply.path.clone();
        if edit.note.is_none() {
            edit.note = Some(EDIT_TOOL.to_owned());
        }
        let id = self.files.order_id("file-edit");
        let order = HubFrame::FileEdit(FileEditOrder { id: id.clone(), actor, authority: target.authority.clone(), lease_epoch: epoch, args: edit });
        let done = match self.files.ask_within(&target.node, id, order, COMMIT_WAIT).await? {
            NodeFrame::FileEditResult(result) => match (result.reply, result.error) {
                (_, Some(err)) => return Err(err.message),
                (Some(done), None) => done,
                (None, None) => return Err("the machine said nothing of the edit".into()),
            },
            _ => return Err("the machine answered something else".into()),
        };
        self.files.note_written(&way.record, Some(thread.clone()), Some(thread.clone()), &done.path);
        Ok(serde_json::json!({
            "node": target.node,
            "path": done.path,
            "replacements": done.replacements,
            "bytes": done.version.size,
            "sha256": done.version.sha256,
            "mtime_ns": done.version.mtime_ns,
            "snapshot_id": done.snapshot_id,
        }))
    }

    /// `files_move_on_node`: both paths held as a write's is, moved on
    /// their machine (`file.move`), a file it replaces kept first.
    async fn agent_move(&self, way: &crate::way_in::WayIn, thread: &ThreadId, args: serde_json::Value) -> Result<serde_json::Value, String> {
        let asked: MoveArgs = crate::tool_args::from_args(args).map_err(shape(MOVE_TOOL))?;
        let mut moving = pill_proto::node_files::FileMoveArgs { from: asked.from.clone(), to: asked.to.clone(), overwrite: asked.overwrite, create_parents: asked.create_parents, note: asked.note };
        moving.check()?;
        self.agent_may(way, thread).await?;
        let target = self.agent_target(way, thread, asked.node.as_deref(), asked.place.as_ref(), &[&asked.from, &asked.to]).await?;
        let change = change_of(&[&[u8::from(moving.overwrite), u8::from(moving.create_parents)]]);
        let target = self.agent_confirmed(way, thread, HostOp::Move, target, &change).await?;
        (moving.from, moving.to) = (target.paths[0].clone(), target.paths[1].clone());
        let actor = session_actor_key(&Actor::Thread { thread: thread.clone() }, None)?.ok_or("only a thread writes here")?;
        let id = self.files.order_id("file-move");
        let order = HubFrame::FileMove(FileMoveOrder { id: id.clone(), actor, authority: target.authority.clone(), args: moving });
        let done = match self.files.ask_within(&target.node, id, order, COMMIT_WAIT).await? {
            NodeFrame::FileMoveResult(result) => match (result.reply, result.error) {
                (_, Some(err)) => return Err(err.message),
                (Some(done), None) => done,
                (None, None) => return Err("the machine said nothing of the move".into()),
            },
            _ => return Err("the machine answered something else".into()),
        };
        for path in [&done.from, &done.to] {
            self.files.note_written(&way.record, Some(thread.clone()), Some(thread.clone()), path);
        }
        Ok(serde_json::json!({ "node": target.node, "from": done.from, "to": done.to, "kind": done.kind, "snapshot_id": done.snapshot_id }))
    }

    /// `files_delete_on_node`: a file (kept first) or an empty folder,
    /// deleted on its machine (`file.delete`).
    async fn agent_delete(&self, way: &crate::way_in::WayIn, thread: &ThreadId, args: serde_json::Value) -> Result<serde_json::Value, String> {
        let asked: DeleteArgs = crate::tool_args::from_args(args).map_err(shape(DELETE_TOOL))?;
        let mut deleting = pill_proto::node_files::FileDeleteArgs { path: asked.path.clone(), expected_sha256: asked.expected_sha256, note: asked.note };
        deleting.check()?;
        self.agent_may(way, thread).await?;
        let target = self.agent_target(way, thread, asked.node.as_deref(), asked.place.as_ref(), &[&asked.path]).await?;
        let change = change_of(&[deleting.expected_sha256.as_deref().unwrap_or_default().as_bytes()]);
        let target = self.agent_confirmed(way, thread, HostOp::Delete, target, &change).await?;
        deleting.path = target.paths[0].clone();
        if deleting.note.is_none() {
            deleting.note = Some(DELETE_TOOL.to_owned());
        }
        let actor = session_actor_key(&Actor::Thread { thread: thread.clone() }, None)?.ok_or("only a thread writes here")?;
        let id = self.files.order_id("file-delete");
        let order = HubFrame::FileDelete(FileDeleteOrder { id: id.clone(), actor, authority: target.authority.clone(), args: deleting });
        let done = match self.files.ask_within(&target.node, id, order, COMMIT_WAIT).await? {
            NodeFrame::FileDeleteResult(result) => match (result.reply, result.error) {
                (_, Some(err)) => return Err(err.message),
                (Some(done), None) => done,
                (None, None) => return Err("the machine said nothing of the delete".into()),
            },
            _ => return Err("the machine answered something else".into()),
        };
        self.files.note_written(&way.record, Some(thread.clone()), Some(thread.clone()), &done.path);
        Ok(serde_json::json!({ "node": target.node, "path": done.path, "kind": done.kind, "snapshot_id": done.snapshot_id }))
    }

    /// `files_mkdir_on_node`: a folder made on its machine (`file.mkdir`).
    async fn agent_mkdir(&self, way: &crate::way_in::WayIn, thread: &ThreadId, args: serde_json::Value) -> Result<serde_json::Value, String> {
        let asked: MkdirArgs = crate::tool_args::from_args(args).map_err(shape(MKDIR_TOOL))?;
        self.agent_may(way, thread).await?;
        let target = self.agent_target(way, thread, asked.node.as_deref(), asked.place.as_ref(), &[&asked.path]).await?;
        let target = self.agent_confirmed(way, thread, HostOp::Mkdir, target, "").await?;
        let actor = session_actor_key(&Actor::Thread { thread: thread.clone() }, None)?.ok_or("only a thread writes here")?;
        let done = self.agent_mkdir_on(&target.node, &actor, &target.authority, &target.paths[0], asked.parents.unwrap_or(true)).await?;
        Ok(serde_json::json!({ "node": target.node, "path": done.path, "created": done.created }))
    }
}

/// A record on disk with the owner's assistant and a Home thread it started
/// in a folder, for the tests of what that thread may write
/// (`folder_access`'s among them). Rows no command makes are written
/// straight, on a connection of their own.
#[cfg(test)]
pub(crate) struct Home {
    pub(crate) store: pill_record::SqliteStore,
    db: rusqlite::Connection,
    dir: std::path::PathBuf,
    me: Actor,
    said: usize,
    pub(crate) assistant: String,
    pub(crate) given: String,
}

#[cfg(test)]
impl Home {
    pub(crate) const FOLDER: &'static str = "/srv/guide";

    /// `named`: the workspace names the assistant as it does his own.
    pub(crate) fn new(name: &str, named: bool) -> Home {
        let dir = std::env::temp_dir().join(format!("pill-home-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("record.db");
        let mut store = pill_record::SqliteStore::open(&path).unwrap();
        let me = Actor::Member { member: store.init("A workspace", "The owner", Home::NOW).unwrap() };
        let db = rusqlite::Connection::open(&path).unwrap();
        let mut home = Home { store, db, dir, me, said: 0, assistant: String::new(), given: String::new() };
        home.assistant = home.member(serde_json::json!({ "name": "thread.create", "args": { "title": "Assistant" } }));
        home.given = home.thread(&home.assistant.clone(), serde_json::json!({ "title": "Guide", "folder": Home::FOLDER }));
        if named {
            home.names(&home.assistant.clone());
        }
        home
    }

    const NOW: i64 = 1_800_000_000_000;

    /// `actor`'s command, taken: the id of what it made, if anything.
    fn apply(&mut self, actor: Actor, command: serde_json::Value) -> String {
        use pill_record::RecordStore;
        self.said += 1;
        let parsed: pill_proto::Command = serde_json::from_value(command.clone()).unwrap_or_else(|why| panic!("{command}: {why}"));
        match self.store.apply(&pill_proto::Envelope::new(format!("c{}", self.said), actor, parsed), Home::NOW).unwrap_or_else(|why| panic!("{command}: {why:?}")).output {
            pill_proto::Output::Created { row } => row.id,
            pill_proto::Output::Raised { ask } => panic!("{command}: asked: {}", ask.title),
            _ => String::new(),
        }
    }

    pub(crate) fn member(&mut self, command: serde_json::Value) -> String {
        self.apply(self.me.clone(), command)
    }

    pub(crate) fn by(&mut self, thread: &str, command: serde_json::Value) -> String {
        self.apply(Actor::Thread { thread: thread.parse().unwrap() }, command)
    }

    /// A thread `starter` starts.
    pub(crate) fn thread(&mut self, starter: &str, args: serde_json::Value) -> String {
        self.by(starter, serde_json::json!({ "name": "thread.create", "args": args }))
    }

    /// A machine the member pairs.
    pub(crate) fn machine(&mut self, name: &str, key: u8) -> String {
        self.member(serde_json::json!({ "name": "node.pair", "args": { "name": name, "public_key": format!("sha256:{}", format!("{key:02x}").repeat(32)) } }))
    }

    /// A row's field, written straight.
    pub(crate) fn set(&self, table: &str, id: &str, field: &str, value: serde_json::Value) {
        let changed = self.db.execute(&format!("UPDATE {table} SET body = json_set(body, ?1, json(?2)) WHERE id = ?3"), rusqlite::params![format!("$.{field}"), value.to_string(), id]).unwrap();
        assert_eq!(changed, 1, "{table} {id}");
    }

    /// The workspace names `thread` as the owner's assistant.
    pub(crate) fn names(&self, thread: &str) {
        self.set("r_workspace", pill_proto::WORKSPACE_KEY, "assistant_thread", serde_json::json!(thread));
    }

    pub(crate) fn row(&self, thread: &str) -> Thread {
        self.store.find::<Thread>(thread).unwrap().unwrap()
    }

    pub(crate) fn roots(&self, thread: &str) -> Vec<String> {
        writable_roots(&self.store, &self.row(thread)).unwrap()
    }
}

#[cfg(test)]
impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seamless writes: every thread of the owner's changes files on his
    /// machines, one on a machine of his and one in a cloud sandbox alike;
    /// a contact's conversation, a thread archived or that only reads, and
    /// one in an Isolated VM never do.
    #[test]
    fn who_may_change_the_owners_files() {
        let plain = AgentWriteFacts::default();
        assert_eq!(agent_write_refusal(&plain), None, "a thread on the owner's machine");
        assert_eq!(agent_write_refusal(&AgentWriteFacts { isolated: Some(TargetKind::Sandbox), ..plain }), None, "a cloud sandbox's thread, Home Sandbox's or boat.dev's");
        assert_eq!(agent_write_refusal(&AgentWriteFacts { isolated: Some(TargetKind::Node), ..plain }), None);
        let vm = agent_write_refusal(&AgentWriteFacts { isolated: Some(TargetKind::Vm), ..plain }).unwrap();
        assert!(vm.contains("isolated VM"), "{vm}");
        assert!(agent_write_refusal(&AgentWriteFacts { runtime_vm: true, ..plain }).unwrap().contains("isolated VM"));
        assert_eq!(agent_write_refusal(&AgentWriteFacts { contact: true, ..plain }), Some(CONTACT_WRITES_NOTHING));
        assert!(agent_write_refusal(&AgentWriteFacts { archived: true, ..plain }).unwrap().contains("archived"));
        assert!(agent_write_refusal(&AgentWriteFacts { reads_only: true, isolated: Some(TargetKind::Sandbox), ..plain }).unwrap().contains("only reads"));
    }

    /// A path an agent changes is full or under `~`, one line, never
    /// climbing out, never one no one writes; its folder as named.
    #[test]
    fn an_agents_paths_are_full_and_never_ones_no_one_writes() {
        assert_eq!(agent_write_path("/srv/notes/a.md").as_deref(), Ok("/srv/notes/a.md"));
        assert_eq!(agent_write_path("file:///srv/a.md").as_deref(), Ok("/srv/a.md"));
        assert_eq!(agent_write_path("~/notes/a.md").as_deref(), Ok("~/notes/a.md"));
        assert!(agent_write_path("notes/a.md").unwrap_err().contains("full path"));
        assert!(agent_write_path("/srv/../etc/passwd").unwrap_err().contains(".."));
        for never in ["~/.zshrc", "/srv/x/.git/hooks/post-checkout", "~/.ssh/config", "~/Library/LaunchAgents/x.plist", "/etc/hosts"] {
            assert!(agent_write_path(never).unwrap_err().contains("never written"), "{never}");
        }
        assert_eq!(parent_named("/srv/notes/a.md").as_deref(), Some("/srv/notes"));
        assert_eq!(parent_named("~/a.md"), None);
        assert_eq!(parent_named("/a.md"), None);
    }

    /// Leases only ever go up: past what the hub minted, what the node
    /// says wrote the file, and the floor left by those let go; none past
    /// the highest there is.
    #[test]
    fn leases_are_minted_monotonic_per_file_never_below_what_wrote_it() {
        let write = HubFileWrite::new();
        let node: NodeId = pill_proto::IdGen::new().id(1);
        assert_eq!(write.mint(&node, "/a", 0), Some(1));
        assert_eq!(write.mint(&node, "/a", 0), Some(2));
        assert_eq!(write.mint(&node, "/a", 41), Some(42), "seeded past what the node says wrote it");
        assert_eq!(write.mint(&node, "/a", 3), Some(43));
        assert_eq!(write.mint(&node, "/b", 0), Some(1), "each file its own");
        assert_eq!(write.mint(&node, "/c", u64::MAX), None, "no higher one");
        {
            let mut leases = write.leases.lock().unwrap();
            for n in 0..LEASES_MOST {
                leases.newest.insert((node.clone(), format!("/many/{n}")), (500, Instant::now()));
            }
        }
        // Full: the file minted longest ago (`/a`, at 43) is let go, and no
        // lease is minted below it again, for it or any other.
        assert_eq!(write.mint(&node, "/new", 0), Some(44));
        assert_eq!(write.leases.lock().unwrap().floor.get(&node), Some(&43));
        assert_eq!(write.mint(&node, "/a", 0), Some(44), "past the lease it had before it was let go");
        assert!(write.leases.lock().unwrap().newest.len() <= LEASES_MOST + 2);
    }

    /// P2-5: the floor is each node's own, and a node's word that a lease
    /// past [`SEEN_MOST`] wrote a file (its journal tampered with) mints
    /// nothing: one file never fences off every other, on any machine.
    #[test]
    fn one_tampered_file_never_fences_off_other_files_or_machines() {
        let write = HubFileWrite::new();
        let mut ids = pill_proto::IdGen::new();
        let (a, b): (NodeId, NodeId) = (ids.id(1), ids.id(2));
        assert_eq!(write.mint(&a, "/x", SEEN_MOST + 1), None, "a tampered journal mints nothing");
        assert_eq!(write.mint(&a, "/x", u64::MAX - 1), None);
        assert_eq!(write.mint(&a, "/x", SEEN_MOST), Some(SEEN_MOST + 1), "the most a node may say");
        {
            let mut leases = write.leases.lock().unwrap();
            let later = Instant::now() + Duration::from_secs(1);
            for n in 0..LEASES_MOST - 1 {
                leases.newest.insert((b.clone(), format!("/many/{n}")), (7, later));
            }
        }
        // Full: `/x` on `a`, minted longest ago, is let go and raises a's
        // floor alone: another machine's files are not fenced by it.
        assert_eq!(write.mint(&b, "/new", 0), Some(1));
        let floors = write.leases.lock().unwrap().floor.clone();
        assert_eq!((floors.get(&a), floors.get(&b)), (Some(&(SEEN_MOST + 1)), None), "{floors:?}");
        assert_eq!(write.mint(&a, "/y", 0), Some(SEEN_MOST + 2), "past what was let go on that machine");
    }

    fn lease(ttl: Duration, minted: Instant) -> WriteLease {
        let mut ids = pill_proto::IdGen::new();
        let thread: ThreadId = ids.id(2);
        WriteLease {
            node: ids.id(1),
            path: "/w/a.txt".into(),
            epoch: 1,
            actor: format!("thread:{thread}"),
            authority: WriteAuthority::None,
            version: FileVersion::default(),
            minted,
            ttl,
            who: Actor::Thread { thread },
            session: None,
            asked: None,
            place: None,
        }
    }

    /// P2-2: an agent's lease runs out after [`AGENT_LEASE_TTL`], the
    /// member's after [`LEASE_TTL`].
    #[test]
    fn an_agents_lease_runs_out_sooner_than_the_members() {
        let ago = |by: Duration| Instant::now().checked_sub(by).expect("a moment long enough ago");
        assert!(AGENT_LEASE_TTL < LEASE_TTL);
        assert!(lease(AGENT_LEASE_TTL, ago(Duration::from_secs(29 * 60))).live().is_ok());
        let out = lease(AGENT_LEASE_TTL, ago(Duration::from_secs(31 * 60))).live().unwrap_err();
        assert_eq!(out.kind, FileWriteErrorKind::Refused);
        assert!(lease(LEASE_TTL, ago(Duration::from_secs(31 * 60))).live().is_ok(), "the member's lasts longer");
    }

    /// P2-3: an editing session's saves are its own on the node.
    #[test]
    fn a_session_saves_under_a_key_of_its_own() {
        let member: pill_proto::MemberId = pill_proto::IdGen::new().id(1);
        let me = Actor::Member { member: member.clone() };
        assert_eq!(session_actor_key(&me, None), Ok(Some(format!("member:{member}"))));
        assert_eq!(session_actor_key(&me, Some("tab-2.doc_a")), Ok(Some(format!("member:{member}#tab-2.doc_a"))));
        for bad in ["", "a b", "a#b", "a/b", &"x".repeat(SESSION_CHARS_MOST + 1)] {
            assert!(session_actor_key(&me, Some(bad)).is_err(), "{bad:?}");
        }
        assert_eq!(session_actor_key(&Actor::Hub, Some("x")), Ok(None));
    }

    /// N3: a helper working in its starter's `<W>/tree` writes there, that
    /// folder alone, when the starter gave it that folder (it may write
    /// it itself, or it is a starter that writes, the tree being in its own
    /// folder); never one in the folder of a starter that only reads, nor
    /// across a sealed wall from its starter.
    #[test]
    fn a_helper_writes_in_its_starters_tree_alone_and_never_across_a_wall() {
        use pill_proto::command::{Command, CompartmentCreate, ProjectCreate, ProjectSetCompartment, RoleCreate, ThreadCreate};
        use pill_proto::event::Output;
        use pill_proto::{Envelope, IdGen, MemberId, ProjectId, RoleId, ThreadId};
        use pill_record::{RecordStore, SqliteStore};
        use serde_json::json;

        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member: MemberId = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, by: &Actor, command: Command| -> Output {
            n += 1;
            match store.apply(&Envelope::new(format!("c{n}"), by.clone(), command), now) {
                Ok(applied) => applied.output,
                Err(rejected) => panic!("refused: {rejected:?}"),
            }
        };
        let created = |output: Output| -> String {
            match output {
                Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            }
        };
        let project_named = |name: &str| Command::ProjectCreate(ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None });
        let project: ProjectId = created(apply(&mut store, &me, project_named("Film"))).parse().unwrap();
        let sealed: ProjectId = created(apply(&mut store, &me, project_named("Client A"))).parse().unwrap();
        let wall = created(apply(&mut store, &me, Command::CompartmentCreate(serde_json::from_value::<CompartmentCreate>(json!({ "name": "A", "sealed": true })).unwrap())));
        apply(&mut store, &me, Command::ProjectSetCompartment(serde_json::from_value::<ProjectSetCompartment>(json!({ "project": sealed, "compartment": wall })).unwrap()));
        let thread = |value: serde_json::Value| -> Command { Command::ThreadCreate(serde_json::from_value::<ThreadCreate>(value).unwrap()) };
        let row = |store: &SqliteStore, id: &str| store.find::<Thread>(id).unwrap().unwrap();
        let roots = |store: &SqliteStore, id: &str| writable_roots(store, &row(store, id)).unwrap();
        let tree = |starter: &str| format!("~/.pill/node/threads/{starter}/tree");

        // A starter the member gave its tree: its helper there writes the tree.
        let given: ThreadId = IdGen::new().id(now + 1);
        created(apply(&mut store, &me, thread(json!({ "id": given, "project": project, "title": "Fix", "folder": tree(given.as_str()) }))));
        assert_eq!(roots(&store, given.as_str()), vec![tree(given.as_str())], "its own tree, given");
        let helper = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Check", "origin": { "kind": "thread", "thread": given }, "folder": tree(given.as_str()) }))));
        assert_eq!(roots(&store, &helper), vec![tree(given.as_str())], "its starter's tree, which its starter may write");

        // A worker (no Hive) that works in no folder of its own: a tree in
        // its own folder is one it may write, so its helper writes there,
        // and only there (`<W>/notes.xlsx` beside it stays the starter's).
        let workhorse: RoleId = store.all::<Role>().unwrap().into_iter().find(|role| role.project_role == Some(ProjectRole::Workhorse) && role.scope == Scope::Project { project: project.clone() }).unwrap().id;
        // Started by the project's Hive (the member's thread there), as a
        // member names no role.
        let as_hive = Actor::Thread { thread: given.clone() };
        let bare = created(apply(&mut store, &as_hive, thread(json!({ "project": project, "title": "Draft", "role": workhorse }))));
        let in_bare = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Check", "origin": { "kind": "thread", "thread": bare }, "folder": tree(&bare) }))));
        let written = roots(&store, &in_bare);
        assert_eq!(written, vec![tree(&bare)]);
        assert!(!pill_proto::path_within(&format!("~/.pill/node/threads/{bare}/notes.xlsx"), &written), "beside its tree: the starter's");

        // A starter that only reads gives its helper nothing to write.
        let reader_role: RoleId = created(apply(&mut store, &me, Command::RoleCreate(serde_json::from_value::<RoleCreate>(json!({ "scope": { "kind": "project", "project": project }, "name": "reviewer", "reads_only": true })).unwrap()))).parse().unwrap();
        let reader = created(apply(&mut store, &as_hive, thread(json!({ "project": project, "title": "Review", "role": reader_role }))));
        let under_reader = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Check", "origin": { "kind": "thread", "thread": reader }, "folder": tree(&reader) }))));
        assert!(roots(&store, &under_reader).is_empty(), "a starter that only reads");

        // A starter across a sealed wall: its folders are nothing to a
        // helper outside it, and the walk fails closed.
        let behind: ThreadId = IdGen::new().id(now + 4);
        created(apply(&mut store, &me, thread(json!({ "id": behind, "project": sealed, "title": "Client A", "folder": tree(behind.as_str()) }))));
        let across = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Check", "origin": { "kind": "thread", "thread": behind }, "folder": tree(behind.as_str()) }))));
        assert!(roots(&store, &across).is_empty(), "never across a sealed wall");
        assert_eq!(crate::files::seen_workspace_lineage(&store, &row(&store, &across)).unwrap(), vec![across.clone()], "its line, held to what it sees");
        assert_eq!(crate::files::seen_workspace_lineage(&store, &row(&store, &helper)).unwrap(), vec![helper.clone(), given.to_string()]);
    }

    /// The owner's assistant gives a Home thread it starts its folder to
    /// write, by the rules the record holds a sandbox job's pull to
    /// (`record::reduce::folder_access`'s test of the same cases): never one
    /// of a contact's, in a project, or started by an assistant that only
    /// reads, is under sealed work or in a project, or is not the one the
    /// workspace names. Rows no command makes are written straight.
    #[test]
    fn a_home_thread_writes_the_folder_the_owners_assistant_gave_it_and_fails_closed() {
        use pill_proto::Tier;
        use serde_json::{json, Value};

        let mut home = Home::new("gave", false);
        let (assistant, given) = (home.assistant.clone(), home.given.clone());
        let inside = home.thread(&given, json!({ "title": "Inside", "folder": "/srv/guide/site" }));
        let apart = home.thread(&given, json!({ "title": "Apart", "folder": "/srv/elsewhere" }));
        let bare = home.thread(&assistant, json!({ "title": "No folder" }));
        let vault = home.member(json!({ "name": "project.create", "args": { "name": "Vault" } }));
        let wall = home.member(json!({ "name": "compartment.create", "args": { "name": "A", "sealed": true } }));
        home.member(json!({ "name": "project.set_compartment", "args": { "project": vault, "compartment": wall } }));
        let sealed_work = home.member(json!({ "name": "thread.create", "args": { "title": "Sealed work", "project": vault } }));
        let reader = home.member(json!({ "name": "role.create", "args": { "scope": { "kind": "project", "project": vault }, "name": "reader", "reads_only": true } }));
        let contact = |tier: Tier| {
            json!(pill_proto::AssistantSession { session_context: pill_proto::SessionContext::MessageAssistant, contact_id: pill_proto::IdGen::new().id(1), contact_name: "Noor".into(), contact_tier: tier, line: "iMessage".into(), agent: false, stored: false, reads: false })
        };

        assert!(home.roots(&given).is_empty(), "a Home thread that is not the assistant");
        home.names(&bare);
        assert!(home.roots(&given).is_empty(), "another thread is the assistant");
        home.names(&assistant);
        assert_eq!(home.roots(&given), vec![Home::FOLDER.to_owned()]);
        assert_eq!(home.roots(&inside), vec!["/srv/guide/site".to_owned()], "inside its starter's");
        assert!(home.roots(&apart).is_empty(), "a folder its starter, no assistant, named");
        assert!(home.roots(&bare).is_empty(), "no folder");

        let under_sealed = json!({ "thread": sealed_work, "as": "helper" });
        for (what, trusted, changes) in [
            ("tagged with the owner's own contact", true, vec![(&assistant, "assistant", contact(Tier::Owner))]),
            ("a contact's conversation", false, vec![(&given, "assistant", contact(Tier::Trusted))]),
            ("started by a contact's conversation", false, vec![(&assistant, "assistant", contact(Tier::Trusted))]),
            ("a starter that only reads", false, vec![(&assistant, "role", json!(reader))]),
            ("the assistant in a sealed project", false, vec![(&assistant, "project", json!(vault))]),
            ("a thread in a project", false, vec![(&given, "project", json!(vault))]),
            ("both under the same sealed work", false, vec![(&assistant, "parent", under_sealed.clone()), (&given, "parent", under_sealed)]),
        ] {
            for (id, field, value) in &changes {
                home.set("r_thread", id, field, value.clone());
            }
            assert_eq!(!home.roots(&given).is_empty(), trusted, "{what}");
            for (id, field, _) in &changes {
                home.set("r_thread", id, field, Value::Null);
            }
            assert_eq!(home.roots(&given), vec![Home::FOLDER.to_owned()], "{what}: put back");
        }
    }

    /// What the owner's assistant gave a Home thread never crosses into a
    /// project: not by a discussion that thread starts there, which takes
    /// its folder, nor by a thread it started that is moved there.
    #[test]
    fn a_folder_the_owners_assistant_gave_never_crosses_into_a_project() {
        use serde_json::json;

        let mut home = Home::new("crossing", true);
        let given = home.given.clone();
        let project = home.member(json!({ "name": "project.create", "args": { "name": "Film" } }));
        let talk = home.by(&given, json!({ "name": "discussion.create", "args": { "project": project, "title": "Cut", "first_message": "Which cut?", "from_thread": given } }));
        let child = home.thread(&given, json!({ "title": "Child" }));
        for id in [&talk, &child] {
            assert_eq!(home.row(id).folder.as_deref(), Some(Home::FOLDER), "the premise: it takes its starter's folder");
        }
        assert!(home.roots(&talk).is_empty(), "a discussion in a project");
        assert_eq!(home.roots(&child), vec![Home::FOLDER.to_owned()], "the premise: written while at home");
        home.member(json!({ "name": "thread.move", "args": { "thread": child, "project": project } }));
        assert_eq!(home.row(&child).project.as_ref().map(ToString::to_string), Some(project), "the premise: moved");
        assert!(home.roots(&child).is_empty(), "a thread moved into a project");
        assert_eq!(home.roots(&given), vec![Home::FOLDER.to_owned()], "its starter, still at home");
    }

    /// Fine-grained folder access stays the member's to open: a folder the
    /// owner's assistant alone gave is no root where the thread, or the one
    /// it had it from, is or may come to be held to folders.
    #[test]
    fn the_owners_assistant_gives_no_folder_where_a_thread_is_held_to_folders() {
        use serde_json::{json, Value};

        let mut home = Home::new("fine", true);
        let given = home.given.clone();
        let child = home.thread(&given, json!({ "title": "Child" }));
        let (studio, laptop) = (home.machine("Studio", 1), home.machine("Laptop", 2));
        let at_studio = home.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref().is_some_and(|node| node.as_str() == studio)).unwrap().id;
        let unknown: NodeId = pill_proto::IdGen::new().id(99);
        // The workspace's word, the studio's own, where each thread is, and
        // whether each writes the folder. The laptop says nothing of its own.
        let (all, fine) = (json!("all_folders"), json!("fine_grained"));
        for (what, workspace, own, given_at, child_at, given_writes, child_writes) in [
            ("every folder, everywhere", &all, Value::Null, None, None, true, true),
            ("on no machine yet, one of them fine-grained", &all, fine.clone(), None, None, false, false),
            ("on no machine yet, the workspace fine-grained", &fine, all.clone(), None, None, false, false),
            ("on the fine-grained one", &all, fine.clone(), Some(("node", studio.as_str())), Some(("node", studio.as_str())), false, false),
            ("its place on the fine-grained one", &all, fine.clone(), Some(("place", at_studio.as_str())), Some(("place", at_studio.as_str())), false, false),
            ("on the other one", &all, fine.clone(), Some(("node", laptop.as_str())), Some(("node", laptop.as_str())), true, true),
            ("only the child on the fine-grained one", &all, fine.clone(), Some(("node", laptop.as_str())), Some(("node", studio.as_str())), true, false),
            ("only its starter on the fine-grained one", &all, fine.clone(), Some(("node", studio.as_str())), Some(("node", laptop.as_str())), false, false),
            ("on one opened in a fine-grained workspace", &fine, all.clone(), Some(("node", studio.as_str())), Some(("node", studio.as_str())), true, true),
            ("on one with no row", &all, Value::Null, Some(("node", unknown.as_str())), Some(("node", unknown.as_str())), true, true),
            ("on one with no row, the workspace fine-grained", &fine, Value::Null, Some(("node", unknown.as_str())), Some(("node", unknown.as_str())), false, false),
        ] {
            home.set("r_workspace", pill_proto::WORKSPACE_KEY, "folder_access", workspace.clone());
            home.set("r_node", &studio, "folder_access", own);
            for (id, at) in [(&given, given_at), (&child, child_at)] {
                for field in ["node", "place"] {
                    home.set("r_thread", id, field, at.filter(|(named, _)| *named == field).map_or(Value::Null, |(_, id)| json!(id)));
                }
            }
            assert_eq!((!home.roots(&given).is_empty(), !home.roots(&child).is_empty()), (given_writes, child_writes), "{what}");
        }
    }

    /// P1-1: what a thread may write is what the member, the hub or its
    /// project's Hive gave it (or a thread that may write it, narrowed),
    /// never what it names itself: the paths of an item it files and
    /// claims, its task's paths, a wider folder for a thread it starts. A
    /// thread that only reads, or one archived, writes nothing.
    #[test]
    fn a_thread_writes_only_folders_it_was_given_never_ones_it_names_itself() {
        use pill_proto::command::{Command, ItemFile, OnThread, ProjectCreate, RoleCreate, ThreadCreate};
        use pill_proto::event::Output;
        use pill_proto::{Envelope, MemberId, ProjectId, RoleId};
        use pill_record::{RecordStore, SqliteStore};
        use serde_json::json;

        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member: MemberId = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member: member.clone() };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, by: &Actor, command: Command| -> Output {
            n += 1;
            match store.apply(&Envelope::new(format!("c{n}"), by.clone(), command), now) {
                Ok(applied) => applied.output,
                Err(rejected) => panic!("refused: {rejected:?}"),
            }
        };
        let created = |output: Output| -> String {
            match output {
                Output::Created { row } => row.id,
                other => panic!("{other:?}"),
            }
        };
        let project: ProjectId = created(apply(&mut store, &me, Command::ProjectCreate(ProjectCreate { id: None, name: "Film".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None }))).parse().unwrap();
        let workhorse: RoleId = store.all::<Role>().unwrap().into_iter().find(|role| role.project_role == Some(ProjectRole::Workhorse) && role.scope == Scope::Project { project: project.clone() }).unwrap().id;
        let thread = |value: serde_json::Value| -> Command { Command::ThreadCreate(serde_json::from_value::<ThreadCreate>(value).unwrap()) };
        let row = |store: &SqliteStore, id: &str| store.find::<Thread>(id).unwrap().unwrap();
        let roots = |store: &SqliteStore, id: &str| writable_roots(store, &row(store, id)).unwrap();

        // The member's thread in the project: a discussion with Hive, in the folder the member gave it.
        let hive = created(apply(&mut store, &me, thread(json!({ "project": project, "title": "Film", "folder": "/srv/film" }))));
        assert_eq!(roots(&store, &hive), vec!["/srv/film".to_owned()]);
        let as_hive = Actor::Thread { thread: hive.parse().unwrap() };
        // Hive starts a worker in a folder of its choosing, with task paths.
        let worker = created(apply(&mut store, &as_hive, thread(json!({ "project": project, "title": "Cut", "role": workhorse, "folder": "/srv/cut", "paths": ["/srv/footage"] }))));
        assert_eq!(roots(&store, &worker), vec!["/srv/cut".to_owned()], "never its task's paths");
        let as_worker = Actor::Thread { thread: worker.parse().unwrap() };

        // The worker files an item naming a path, says the member reported
        // it, and claims it: no write there.
        let file: ItemFile = serde_json::from_value(json!({ "project": project, "title": "Patch the dotfiles", "paths": ["~/x", "/srv/claimed"], "claim": { "lease": 600_000 }, "source": { "kind": "member", "member": member } })).unwrap();
        let filed = apply(&mut store, &as_worker, Command::ItemFile(file));
        let item = match filed {
            Output::Filed { item, .. } => item,
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        let claimed = store.find::<pill_proto::Item>(item.as_str()).unwrap().unwrap();
        assert_eq!(claimed.claim.as_ref().map(|claim| claim.thread.to_string()), Some(worker.clone()), "it holds the claim");
        assert_eq!(roots(&store, &worker), vec!["/srv/cut".to_owned()], "never the paths of an item it filed and claimed");

        // A thread it starts inside its own folder may write there; one in a
        // folder it names wider, or apart, may not.
        let inside = created(apply(&mut store, &as_worker, thread(json!({ "project": project, "title": "Reel", "folder": "/srv/cut/reel" }))));
        assert_eq!(roots(&store, &inside), vec!["/srv/cut/reel".to_owned()]);
        let inherited = created(apply(&mut store, &as_worker, thread(json!({ "project": project, "title": "Same" }))));
        assert_eq!(roots(&store, &inherited), vec!["/srv/cut".to_owned()], "its starter's folder, as given");
        let apart = created(apply(&mut store, &as_worker, thread(json!({ "project": project, "title": "Elsewhere", "folder": "/srv/elsewhere" }))));
        assert!(roots(&store, &apart).is_empty(), "a folder a worker named itself");
        let as_apart = Actor::Thread { thread: apart.parse().unwrap() };
        let under = created(apply(&mut store, &as_apart, thread(json!({ "project": project, "title": "Deeper", "folder": "/srv/elsewhere/deeper" }))));
        assert!(roots(&store, &under).is_empty(), "inside a folder its starter may not write");

        // A reader writes nothing, its own folder neither; nor a thread archived.
        let reader_role: RoleId = created(apply(&mut store, &me, Command::RoleCreate(serde_json::from_value::<RoleCreate>(json!({ "scope": { "kind": "project", "project": project }, "name": "reviewer", "reads_only": true })).unwrap()))).parse().unwrap();
        let reader = created(apply(&mut store, &as_hive, thread(json!({ "project": project, "title": "Review", "role": reader_role, "folder": "/srv/cut" }))));
        assert_eq!(writes_nothing(&store, &row(&store, &reader), false).unwrap(), Some("a thread that only reads saves no files"));
        assert_eq!(writes_nothing(&store, &row(&store, &worker), false).unwrap(), None);
        apply(&mut store, &me, Command::ThreadArchive(OnThread { thread: inside.parse().unwrap() }));
        assert_eq!(writes_nothing(&store, &row(&store, &inside), false).unwrap(), Some("an archived thread saves no files"));

        // P1-R1: a thread that runs isolated (an Isolated VM) writes nothing
        // on the owner's machines, whatever machine its row still names.
        let machine: NodeId = pill_proto::IdGen::new().id(9);
        let isolated = Thread { target: Some(pill_proto::targets::ExecTarget::Vm { node: machine.clone() }), node: Some(machine.clone()), ..row(&store, &worker) };
        assert_eq!(writes_nothing(&store, &isolated, false).unwrap(), Some("a thread that runs isolated saves no files on the owner's machines"));
        assert!(runs_isolated(&store, &isolated).unwrap(), "one check, shared with a deliverable's `file_path`");
        let direct = Thread { target: Some(pill_proto::targets::ExecTarget::Node { node: machine.clone() }), node: Some(machine), ..row(&store, &worker) };
        assert_eq!(writes_nothing(&store, &direct, false).unwrap(), None, "one that runs on the machine itself may");
        assert!(!runs_isolated(&store, &direct).unwrap());
        assert_eq!((isolated_kind(&store, &isolated).unwrap(), isolated_kind(&store, &direct).unwrap()), (Some(TargetKind::Vm), None), "one reading, shared with a deliverable's `file_path`");
        // A turn placed in a VM, its thread set to run on the machine since:
        // in the VM to its end, on every one of these readings.
        let moved = Thread { turn_in_vm: true, ..direct.clone() };
        assert_eq!(writes_nothing(&store, &moved, false).unwrap(), Some("a thread that runs isolated saves no files on the owner's machines"));
        assert!(runs_isolated(&store, &moved).unwrap() && runs_in_vm(&store, &moved).unwrap());
        assert_eq!((isolated_kind(&store, &moved).unwrap(), vm_host(&store, &moved).unwrap()), (Some(TargetKind::Vm), direct.node.clone()));
        let reach = output_reach(&store, &moved).unwrap().unwrap();
        let output = route_output(&moved.id, reach, false, None, |_| Ok(()));
        assert!(output.as_ref().is_err_and(|why| why.contains("isolated VM")), "{output:?}");
        // And past its end, for what may be left of it there, until the next is
        // placed: held by each, idle or its next turn wanted. But the opening
        // of that next one is of where the hub places it, not of the VM.
        let last: pill_proto::TurnId = pill_proto::IdGen::new().id(21);
        let left = Thread { turn_placed_in_vm: Some(last), state: ThreadState::Warm, ..direct.clone() };
        let wanted = Thread { state: ThreadState::Running, turn: Some(pill_proto::IdGen::new().id(22)), turn_unsaid: true, ..left.clone() };
        for (what, row) in [("idle", &left), ("its next turn wanted", &wanted)] {
            assert_eq!(writes_nothing(&store, row, false).unwrap(), Some("a thread that runs isolated saves no files on the owner's machines"), "{what}");
            assert!(runs_isolated(&store, row).unwrap() && runs_in_vm(&store, row).unwrap(), "{what}");
            assert_eq!((isolated_kind(&store, row).unwrap(), vm_host(&store, row).unwrap()), (Some(TargetKind::Vm), direct.node.clone()), "{what}");
            let output = route_output(&row.id, output_reach(&store, row).unwrap().unwrap(), false, None, |_| Ok(()));
            assert!(output.as_ref().is_err_and(|why| why.contains("isolated VM")), "{what}: {output:?}");
            assert!(run_folder(&store, row).unwrap().is_err(), "{what}: no run of an integration's in its folder");
            assert!(crate::targets::machines_reached(&store, row).unwrap().is_empty(), "{what}");
            assert!(!opens_in_vm(&store, row).unwrap(), "{what}: opened on the machine");
            assert!(opens_in_vm(&store, &Thread { target: isolated.target.clone(), ..row.clone() }).unwrap(), "{what}: set to the VM again");
            let elsewhere = Thread { node: None, ..row.clone() };
            assert_eq!((runs_in_vm(&store, &elsewhere).unwrap(), vm_host(&store, &elsewhere).unwrap()), (true, None), "{what}: in one on no machine known");
            // A helper run in the VM of another machine than its row names is in
            // that one, whatever it is set to run in; on one not known, in none
            // it names.
            let other = NodeId::parse("nod_01JD0000000000000000000077").unwrap();
            for target in [None, isolated.target.clone()] {
                let across = Thread { turn_vm_host: Some(pill_proto::PlacedVmHost::On(other.clone())), target: target.clone(), ..row.clone() };
                assert_eq!((isolated_kind(&store, &across).unwrap(), vm_host(&store, &across).unwrap()), (Some(TargetKind::Vm), Some(other.clone())), "{what}, set to {target:?}: in another machine's");
                let unknown = Thread { turn_vm_host: Some(pill_proto::PlacedVmHost::Unknown), ..across.clone() };
                assert_eq!((isolated_kind(&store, &unknown).unwrap(), vm_host(&store, &unknown).unwrap()), (Some(TargetKind::Vm), None), "{what}, set to {target:?}: on none known");
                let nowhere = Thread { node: None, ..unknown.clone() };
                assert_eq!((isolated_kind(&store, &nowhere).unwrap(), vm_host(&store, &nowhere).unwrap()), (Some(TargetKind::Vm), None), "{what}, set to {target:?}: on none known, its row naming none");
                // So too where work of its own keeps it in its node's: the task it
                // was given since runs in the one its row says.
                for (row, host) in [(across, Some(other.clone())), (unknown, None)] {
                    let own = Thread { turn_in_vm: true, holds_work: true, ..row };
                    assert_eq!(vm_host(&store, &own).unwrap(), host, "{what}, set to {target:?}: work of its own in one");
                }
            }
        }
        assert!(opens_in_vm(&store, &Thread { state: ThreadState::Running, turn_in_vm: true, ..direct.clone() }).unwrap(), "a turn placed there already");
        // A helper whose own row says the machine is where whoever runs it is:
        // held where that is not known, not where it helps one on a machine,
        // nor where the hub placed it itself. A turn of its own is opened by
        // its own row.
        let helps = |parent: &str| Some(pill_proto::ThreadParent { thread: parent.parse().unwrap(), parent_as: pill_proto::ParentAs::Helper });
        let beside = Thread { parent: helps(&inside), ..direct.clone() };
        assert!(!runs_in_vm(&store, &beside).unwrap(), "beside one on the machine");
        let nobody = Thread { parent: helps("thr_01JD0000000000000000000001"), ..direct.clone() };
        assert_eq!((isolated_kind(&store, &nobody).unwrap(), vm_host(&store, &nobody).unwrap(), opens_in_vm(&store, &nobody).unwrap()), (Some(TargetKind::Vm), None, false));
        assert!(!runs_in_vm(&store, &Thread { turn_node: nobody.node.clone(), ..nobody }).unwrap(), "placed there by the hub");
        // A turn in a cloud sandbox, its thread set to run on the machine
        // since: in the sandbox while that turn, or what it left at work
        // there, goes on; never outside a VM it was set to meanwhile.
        let turn: pill_proto::TurnId = pill_proto::IdGen::new().id(20);
        let begun = Thread { state: ThreadState::Running, turn: Some(turn.clone()), turn_off_machines: Some(turn.clone()), ..direct.clone() };
        let over = pill_proto::TurnOver { turn: turn.clone(), how: pill_proto::HowEnded::Completed, reason: None, at: now, tried: Vec::new() };
        let works_on = Thread { state: ThreadState::Warm, turn: None, last_turn: Some(over), holds_work: true, ..begun.clone() };
        let marked = Thread { turn_in_sandbox: true, ..direct.clone() };
        for (what, off) in [("its turn", &begun), ("its work", &works_on), ("by the older mark", &marked)] {
            assert_eq!(isolated_kind(&store, off).unwrap(), Some(TargetKind::Sandbox), "{what}");
            assert_eq!(writes_nothing(&store, off, false).unwrap(), Some("a thread that runs isolated saves no files on the owner's machines"), "{what}");
            assert!(!runs_in_vm(&store, off).unwrap(), "{what}");
            let output = route_output(&off.id, output_reach(&store, off).unwrap().unwrap(), false, None, |_| Ok(()));
            assert!(output.as_ref().is_err_and(|why| why.contains("cloud sandbox is not running")), "{what}: {output:?}");
            let into_vm = Thread { target: isolated.target.clone(), ..off.clone() };
            assert_eq!(isolated_kind(&store, &into_vm).unwrap(), Some(TargetKind::Vm), "{what}, set to a VM since");
            assert!(runs_in_vm(&store, &into_vm).unwrap(), "{what}, set to a VM since");
        }
        let idle = Thread { holds_work: false, ..works_on };
        assert_eq!(isolated_kind(&store, &idle).unwrap(), None, "its turn and its work over");
        // A contact's conversation: by its contact's pin alone, whatever its
        // row's own target (or a default it would inherit) says.
        let guest = |runs_at: pill_proto::RunsAt, of: &Thread| Thread {
            assistant: Some(pill_proto::AssistantSession {
                session_context: pill_proto::SessionContext::MessageAssistant,
                contact_id: pill_proto::IdGen::new().id(1),
                contact_name: "Noor".into(),
                contact_tier: pill_proto::Tier::Trusted,
                line: "iMessage".into(),
                agent: false,
                stored: false,
                reads: false,
            }),
            runs_at: Some(runs_at),
            ..of.clone()
        };
        let on = isolated.node.clone().unwrap();
        for row in [&isolated, &direct] {
            let (inside, outside) = (guest(pill_proto::RunsAt::Vm(on.clone()), row), guest(pill_proto::RunsAt::Node(on.clone()), row));
            assert_eq!((runs_in_vm(&store, &inside).unwrap(), vm_host(&store, &inside).unwrap()), (true, Some(on.clone())));
            assert_eq!((runs_in_vm(&store, &outside).unwrap(), vm_host(&store, &outside).unwrap()), (false, None));
        }
        // N2: a helper run in another thread's cloud sandbox writes nothing
        // on the owner's machines, whatever place its row names, its own
        // target that machine too (moved there by hand while its run still
        // goes on over the sandbox's link): what runs it decides, as the
        // sandbox links read it, never its row.
        let helper = row(&store, &worker);
        assert_eq!(writes_nothing(&store, &helper, true).unwrap(), Some("a thread that runs isolated saves no files on the owner's machines"));
        assert_eq!(writes_nothing(&store, &direct, true).unwrap(), Some("a thread that runs isolated saves no files on the owner's machines"), "its own target a machine, still run over the sandbox's link");
        // Nor one that runs in a cloud sandbox, by one provider, any, or a list.
        let provider: pill_proto::SandboxProviderId = pill_proto::IdGen::new().id(10);
        for target in [
            pill_proto::targets::ExecTarget::Sandbox { provider: provider.clone() },
            pill_proto::targets::ExecTarget::SandboxAuto,
            pill_proto::targets::ExecTarget::SandboxChain { providers: vec![provider.clone(), pill_proto::IdGen::new().id(11)] },
        ] {
            let sandboxed = Thread { target: Some(target.clone()), node: Some(pill_proto::IdGen::new().id(9)), ..row(&store, &worker) };
            assert_eq!(writes_nothing(&store, &sandboxed, false).unwrap(), Some("a thread that runs isolated saves no files on the owner's machines"), "{target:?}");
            assert!(runs_isolated(&store, &sandboxed).unwrap(), "{target:?}");
        }

        // Its project moved to a sandbox: one that lives on a machine,
        // naming no target of its own, runs there and may write; one on no
        // machine yet, or naming that sandbox itself, may not.
        let lab = pill_proto::command::SandboxProviderAdd {
            kind: pill_proto::places::SandboxKind::Custom,
            plugin: "/opt/pill-sandbox-lab".into(),
            name: Some("Lab".into()),
            credential: None,
            fields: Some(Default::default()),
            capabilities: None,
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        };
        apply(&mut store, &me, Command::SandboxProviderAdd(lab));
        let lab = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
        let in_lab = pill_proto::targets::ExecTarget::Sandbox { provider: lab };
        apply(&mut store, &me, Command::ProjectSetTarget(pill_proto::command::ProjectSetTarget { project: project.clone(), target: Some(in_lab.clone()) }));
        let machine: NodeId = pill_proto::IdGen::new().id(12);
        let bound = Thread { target: None, node: Some(machine.clone()), ..row(&store, &worker) };
        assert_eq!(writes_nothing(&store, &bound, false).unwrap(), None, "it runs on its machine");
        let fresh = Thread { target: None, node: None, ..row(&store, &worker) };
        assert_eq!(writes_nothing(&store, &fresh, false).unwrap(), Some("a thread that runs isolated saves no files on the owner's machines"));
        let own = Thread { target: Some(in_lab), node: Some(machine), ..row(&store, &worker) };
        assert_eq!(writes_nothing(&store, &own, false).unwrap(), Some("a thread that runs isolated saves no files on the owner's machines"));
    }

    #[test]
    fn who_saves_is_the_member_or_a_thread_alone() {
        let member: pill_proto::MemberId = pill_proto::IdGen::new().id(1);
        let thread: ThreadId = pill_proto::IdGen::new().id(2);
        assert_eq!(actor_key(&Actor::Member { member: member.clone() }), Some(format!("member:{member}")));
        assert_eq!(actor_key(&Actor::Thread { thread: thread.clone() }), Some(format!("thread:{thread}")));
        assert_eq!(actor_key(&Actor::Hub), None);
        assert_eq!(actor_key(&Actor::Outside { name: "x".into() }), None);
    }

    /// `output_file` (`itm_01MAA7K4ER9VY41THFZS92WX0G` Review 1 P2-2): by
    /// the record, a contact's conversation, an archived thread and one
    /// that only reads write none; any other thread's reach is read.
    #[test]
    fn a_contact_an_archived_thread_or_a_reader_writes_no_output_file() {
        use pill_proto::command::{Command, ProjectCreate, RoleCreate, ThreadCreate};
        use pill_proto::event::Output;
        use pill_proto::{Envelope, IdGen, MemberId, RoleId};
        use pill_record::{RecordStore, SqliteStore};
        use serde_json::json;

        let mut store = SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member: MemberId = store.init("A workspace", "The owner", now).unwrap();
        let me = Actor::Member { member };
        let mut n = 0;
        let mut apply = |store: &mut SqliteStore, by: &Actor, command: Command| -> String {
            n += 1;
            match store.apply(&Envelope::new(format!("c{n}"), by.clone(), command), now) {
                Ok(applied) => match applied.output {
                    Output::Created { row } => row.id,
                    other => panic!("{other:?}"),
                },
                Err(rejected) => panic!("refused: {rejected:?}"),
            }
        };
        let thread = |value: serde_json::Value| -> Command { Command::ThreadCreate(serde_json::from_value::<ThreadCreate>(value).unwrap()) };
        let project = apply(&mut store, &me, Command::ProjectCreate(ProjectCreate { id: None, name: "Film".into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None }));
        let own = apply(&mut store, &me, thread(json!({ "project": project, "title": "Cut", "folder": "/srv/cut" })));
        let row = store.find::<Thread>(&own).unwrap().unwrap();
        let reach = output_reach(&store, &row).unwrap().expect("a thread of the owner's writes one");
        assert_eq!(reach.roots, vec!["/srv/cut".to_owned()]);

        // A contact's conversation, as the record tags one.
        let mut contact = row.clone();
        contact.assistant = Some(pill_proto::AssistantSession {
            session_context: pill_proto::SessionContext::MessageAssistant,
            contact_id: IdGen::new().id(3),
            contact_name: "Noor".into(),
            contact_tier: pill_proto::Tier::Trusted,
            line: "iMessage".into(),
            agent: false,
            stored: false,
            reads: false,
        });
        assert_eq!(output_reach(&store, &contact).unwrap(), Err("this conversation can't write `output_file`".to_owned()));
        // The owner's own tier speaks as the owner.
        let mut owners = contact.clone();
        if let Some(tag) = owners.assistant.as_mut() {
            tag.contact_tier = pill_proto::Tier::Owner;
        }
        assert!(output_reach(&store, &owners).unwrap().is_ok());

        // Archived.
        let mut archived = row.clone();
        archived.state = ThreadState::Archived;
        assert_eq!(output_reach(&store, &archived).unwrap(), Err("an archived thread writes no `output_file`".to_owned()));

        // A reader's thread, and a helper of one.
        let reader_role: RoleId = apply(&mut store, &me, Command::RoleCreate(serde_json::from_value::<RoleCreate>(json!({ "scope": { "kind": "project", "project": project }, "name": "reviewer", "reads_only": true })).unwrap())).parse().unwrap();
        // Started by the project's Hive (the member's thread there), as only it may name a role.
        let as_hive = Actor::Thread { thread: own.parse().unwrap() };
        let reader = apply(&mut store, &as_hive, thread(json!({ "project": project, "title": "Review", "role": reader_role })));
        let reader_row = store.find::<Thread>(&reader).unwrap().unwrap();
        assert_eq!(output_reach(&store, &reader_row).unwrap(), Err("a thread that only reads writes no `output_file`".to_owned()));

        // Where an integration's run may start (L7-A): in the folder the
        // thread was given and may write, on the owner's machine it runs on:
        // one paired, as the record knows it.
        let pair = pill_proto::command::NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) };
        let machine: NodeId = apply(&mut store, &me, Command::NodePair(pair)).parse().unwrap();
        let on_machine = |row: &Thread| Thread { target: Some(pill_proto::targets::ExecTarget::Node { node: machine.clone() }), node: Some(machine.clone()), ..row.clone() };
        let starts = |row: &Thread| run_folder(&store, row).unwrap();
        assert_eq!(starts(&on_machine(&row)), Ok(Some("/srv/cut".to_owned())), "the folder it was given");
        assert_eq!(starts(&on_machine(&Thread { folder: None, ..row.clone() })), Ok(None), "given none: its machine knows the one it made");
        for (what, row) in [("a contact's", &contact), ("archived", &archived), ("a reader's", &reader_row)] {
            assert_eq!(starts(&on_machine(row)), Err("this thread may write no files"), "{what}");
        }
        // In an Isolated VM, or a cloud sandbox, whatever machine its row names.
        let in_vm = Thread { target: Some(pill_proto::targets::ExecTarget::Vm { node: machine.clone() }), node: Some(machine.clone()), ..row.clone() };
        let turn_in_vm = Thread { turn_in_vm: true, ..on_machine(&row) };
        for (what, row) in [("in a VM", &in_vm), ("its turn in a VM", &turn_in_vm)] {
            assert_eq!(starts(row), Err("this thread does not run on that machine itself"), "{what}");
        }
        let unpaired: NodeId = IdGen::new().id(9);
        let nowhere = Thread { target: Some(pill_proto::targets::ExecTarget::Node { node: unpaired.clone() }), node: Some(unpaired), ..row.clone() };
        assert_eq!(starts(&nowhere), Err("this thread does not run on that machine itself"), "on a machine never paired");
        // One that works in a folder it named itself may not write there.
        let worker = apply(&mut store, &as_hive, thread(json!({ "project": project, "title": "Reel", "folder": "/srv/reel" })));
        let as_worker = Actor::Thread { thread: worker.parse().unwrap() };
        let apart = apply(&mut store, &as_worker, thread(json!({ "project": project, "title": "Apart", "folder": "/srv/apart" })));
        let apart = store.find::<Thread>(&apart).unwrap().unwrap();
        assert_eq!(run_folder(&store, &on_machine(&apart)).unwrap(), Err("this thread may not write in the folder it works in"));
    }

    /// Where an `output_file` lands (Review 1 P2-2): a thread in a cloud
    /// sandbox writes in that sandbox's folder over its link or nowhere
    /// (not running, away, from before saving files, no folder yet),
    /// never on an owner's machine in its place, whose readiness is then
    /// never even asked; a helper in another thread's sandbox the same; a
    /// thread on an owner's machine there; one in an Isolated VM, on an
    /// Agent-Managed server or whose runtime is unknown, nowhere.
    #[test]
    fn a_sandbox_threads_output_file_lands_in_its_sandbox_or_nowhere() {
        use crate::sandbox_links::ThreadSandboxLink;
        use pill_proto::{EffectiveRuntime, IdGen, SandboxProviderId};
        let thread: ThreadId = IdGen::new().id(1);
        let (laptop, link): (NodeId, NodeId) = (IdGen::new().id(2), IdGen::new().id(3));
        let provider = SandboxProviderId::parse("sbx_01JD0000000000000000000001").unwrap();
        let reach = |runtime: Option<EffectiveRuntime>, isolated: Option<TargetKind>| OutputReach { runtime, isolated, roots: vec!["/work/cut".into()] };
        let in_sandbox = || reach(Some(EffectiveRuntime::Sandbox { provider: provider.clone() }), Some(TargetKind::Sandbox));
        let on_laptop = || reach(Some(EffectiveRuntime::Node { node: laptop.clone() }), None);
        let sandbox = |workspace: Option<&str>, online: bool, saves: bool| Some((ThreadSandboxLink { link: link.clone(), workspace: workspace.map(str::to_owned) }, SandboxSight { online, saves }));
        let never = |_: &NodeId| -> Result<(), String> { panic!("an owner's machine is never looked at for a thread in a sandbox") };

        // Its sandbox, over its link, in its workspace.
        let to = route_output(&thread, in_sandbox(), false, sandbox(Some("/workspace"), true, true), never).unwrap();
        assert_eq!(to, OutputDestination { node: link.clone(), authority: WriteAuthority::Scoped { roots: vec!["/workspace".into()], thread: Some(thread.clone()) }, folder: Some("/workspace".into()), sandbox: true });
        // Or nowhere.
        for (sight, said) in [
            (None, "is not running"),
            (sandbox(Some("/workspace"), false, true), "is away"),
            (sandbox(Some("/workspace"), true, false), "from before saving files"),
            (sandbox(None, true, true), "no folder yet"),
            (sandbox(Some("  "), true, true), "no folder yet"),
        ] {
            let why = route_output(&thread, in_sandbox(), false, sight, never).unwrap_err();
            assert!(why.contains(said), "{said}: {why}");
        }
        // A sandbox target whose runtime the record no longer knows, and a
        // helper in another thread's sandbox whose row still names a machine.
        assert!(route_output(&thread, reach(None, Some(TargetKind::Sandbox)), false, None, never).unwrap_err().contains("is not running"));
        let helper = route_output(&thread, on_laptop(), true, sandbox(Some("/workspace"), true, true), never).unwrap();
        assert!(helper.sandbox && helper.node == link);
        assert!(route_output(&thread, on_laptop(), true, sandbox(Some("/workspace"), false, true), never).unwrap_err().contains("is away"));

        // The owner's machine it runs on, in the folder it was given.
        let to = route_output(&thread, on_laptop(), false, None, |_| Ok(())).unwrap();
        assert_eq!(to, OutputDestination { node: laptop.clone(), authority: WriteAuthority::Scoped { roots: vec!["/work/cut".into()], thread: Some(thread.clone()) }, folder: Some("/work/cut".into()), sandbox: false });
        assert_eq!(route_output(&thread, on_laptop(), false, None, |_| Err("away".into())).unwrap_err(), "away");
        // Never the machine in a sandbox's place, its own sandbox known or not.
        let _ = route_output(&thread, on_laptop(), false, sandbox(Some("/workspace"), true, true), |_| Ok(())).map(|to| assert!(!to.sandbox, "a thread on a machine writes there"));

        // Nowhere.
        for (runtime, isolated) in [(Some(EffectiveRuntime::Vm { host_node: laptop.clone() }), None), (None, Some(TargetKind::Vm)), (Some(EffectiveRuntime::AgentManaged { node: laptop.clone() }), None), (None, None)] {
            assert!(route_output(&thread, reach(runtime.clone(), isolated), false, None, never).is_err(), "{runtime:?} {isolated:?}");
        }
    }
}
