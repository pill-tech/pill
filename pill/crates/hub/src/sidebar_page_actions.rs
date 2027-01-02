//! Sidebar Pages' actions and datasets on the hub: a page's single-file
//! `sh`/`py` scripts run on the nodes they target, the datasets they fill,
//! and the checks a page goes through before it is published.
//!
//! - **What runs is what was approved.** Every action carries the SHA-256
//!   of everything it runs as ([`pill_proto::SidebarPageClosure`]): its
//!   script's bytes, interpreter, PEP 723 dependencies, `args_schema`,
//!   environment, the names of its secrets, timeout and node. Before a run
//!   the hub hashes the script it keeps again; the node hashes what it was
//!   sent again. Either differing, nothing runs.
//! - **Only a node's owner says what runs there.** A closure runs on a node
//!   once that node's owner approved it: by publishing it (they or a thread
//!   of theirs, with the workspace asking nothing first, as the record's
//!   `publish_approver` holds it; never a thread kept off the machine, in an
//!   Isolated VM, a cloud sandbox or an Agent-Managed server, nor a script
//!   that was on the page unapproved), or with
//!   `sidebar_page.action_approve`. Running a view approves nothing, and a
//!   preflight never reaches a node for a closure not approved. Approvals
//!   are kept with the page, so bringing back an earlier version asks
//!   nothing again. Another member running a view never runs unapproved
//!   code on a node that is not theirs.
//! - **Arguments on stdin alone.** A run's arguments are held to the
//!   action's `args_schema` here, and go to the script as JSON on its
//!   stdin: never on its command line, never through a shell.
//! - **Secrets by name.** An action names the secrets it is given; the
//!   hub's own (those its page's scope may use) are sent to the node with
//!   the run, a node's own (`node:<name>`) are read there. A value never
//!   reaches the page, its diagnostics, or a row: what the script prints is
//!   scrubbed of them on the node.
//! - **A member's own sign-ins.** An action names the viewing member's
//!   sign-ins it is given (`auth_refs`: the View's own, or every View's
//!   `workspace:`), which the member connected with `pill.auth` and the hub
//!   keeps sealed in `keys.db` ([`Keys::page_auth_get`]). They are opened
//!   for that member's run alone, never another member's, a schedule's or
//!   the hub's own, and only on a machine that member owns (their approval
//!   of the closure, which names the sign-ins, is their consent); such a
//!   run shares no flight with another member's,
//!   never waits for an away machine, fills no shared dataset and writes
//!   nothing of its failures to the View's diagnostics: what it comes to
//!   goes back to the member alone. A sign-in the run renewed comes back
//!   from the node and is kept only over the version the run was given
//!   ([`Keys::page_auth_put_if`]). A View in a sealed project uses its own
//!   sign-ins alone.
//! - **The last good data stays.** A run's stdout (one JSON value, 1 MiB at
//!   most) fills its dataset; a failure is noted as the dataset's last
//!   attempt and in the page's diagnostics (with stderr's tail), and never
//!   overwrites what was last good.
//! - **One refresh at a time.** Runs of one action with the same arguments
//!   share one flight. A refresh for a node that is away waits for it
//!   (`Will refresh when <node> is back`), and goes once it is.
//! - **Kept warm.** An action with a `schedule_ms` refreshes its dataset
//!   that often on the hub's tick; the same tick collects the blobs nothing
//!   names any more ([`crate::sidebar_pages::collect`]).
//! - **Checked before it is published.** A publish that brings new actions
//!   is preflighted on their nodes (the interpreter and `uv` on the node's
//!   own `PATH`, the dependencies, the secrets); a new bundle is smoke
//!   checked ([`SmokeCheck`]): statically today, at 390px and 1280px in a
//!   sandboxed headless browser once S2b plugs one in.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::view_offers::StockViewChecked;
use pill_proto::wire::{PageActionAuthInput, PageActionAuthUpdate, PageActionCheck, PageActionResult, PageActionRun};
use pill_proto::{
    Actor, Command, MemberId, Millis, NodeId, PageAuthScope, ProjectId, Reaching, Shown, SidebarPage, SidebarPageAction, SidebarPageActionFailed, SidebarPageAsked, SidebarPageDatasetPut,
    SidebarPageId, SidebarPageRefreshMark, SidebarPageSecretRef, SidebarPageStatus, SidebarPageWaitingFor,
};
use serde_json::{json, Value};
use tokio::sync::oneshot;

use crate::clock::Clock;
use crate::keys::Keys;
use crate::record::Record;
use crate::registry::Machines;
use crate::sidebar_pages::{RunsIn, SidebarPages};

/// A boxed future, for the parts tests stand in for.
pub type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// The most refreshes under way at once, over every page.
pub const FLIGHTS_MOST: usize = 64;
/// The most refreshes waiting for their nodes, over every page.
pub const WAITING_MOST: usize = 256;
/// How long past an action's own timeout its node has to answer.
const ANSWER_GRACE: Duration = Duration::from_secs(15);
/// How long a preflight waits for its node: past the node's own 60 s for
/// resolving dependencies.
const PREFLIGHT_WAIT: Duration = Duration::from_secs(75);
/// How long a publish's preflights take together, at most: past it the
/// publish goes on, its actions "not checked yet".
const PREFLIGHT_BUDGET: Duration = Duration::from_secs(90);
/// How long past the budget an action's own checks (its closure, its
/// secrets) have, before the action is "not checked yet" too.
const PREFLIGHT_GRACE: Duration = Duration::from_secs(5);
/// How often a schedule's runs of one closure on one machine are noted in
/// the record (`sidebar_page.action_ran`): its first, then at most hourly.
/// A member's run, and a run on a machine coming back, are always noted.
const SCHEDULED_NOTE_EVERY: Millis = 60 * 60 * 1000;
/// How often the tick collects blobs nothing names, and how old one must
/// be first.
const COLLECT_EVERY: Millis = 60 * 60 * 1000;
pub const COLLECT_GRACE: Duration = Duration::from_secs(60 * 60);
/// The widths a bundle is smoke checked at.
pub const SMOKE_WIDTHS: [u32; 2] = [390, 1280];

/// Where a node stands for a run now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Connected, and runs pages' actions.
    Online,
    /// Away: a refresh waits for it.
    Away,
    /// Connected, but cannot run them (an older pill.dev): why.
    Unable(String),
}

/// How the hub reaches nodes: the real link ([`NodesLink`]), or a test's.
pub trait Link: Send + Sync + 'static {
    fn reach(&self, node: &NodeId) -> Reach;
    /// Whether `node` is the link of a cloud sandbox a thread still has,
    /// awake or asleep: no machine, so the record keeps no row of it.
    fn sandbox(&self, _node: &NodeId) -> bool {
        false
    }
    /// Where `row`'s thread runs now.
    fn runs_in(&self, _row: &pill_proto::Thread) -> RunsIn {
        RunsIn::default()
    }
    /// Sends a run and waits for its answer, at most `wait`.
    fn run(&self, node: NodeId, order: PageActionRun, wait: Duration) -> BoxFut<Result<PageActionResult, String>>;
}

/// The hub's own link to its nodes.
pub struct NodesLink {
    pub nodes: crate::nodes::Nodes,
}

impl Link for NodesLink {
    fn reach(&self, node: &NodeId) -> Reach {
        match self.nodes.page_actions_now(node) {
            // A cloud sandbox's link is not kept among the nodes.
            None if self.nodes.says(node, pill_proto::wire::CAP_PAGE_ACTIONS) => Reach::Online,
            None if self.nodes.is_sandbox_link(node) => Reach::Unable("its sandbox's pill.dev is too old to run a page's actions".into()),
            None => Reach::Away,
            Some(true) => Reach::Online,
            Some(false) => Reach::Unable("its pill.dev is too old to run a page's actions: update it".into()),
        }
    }

    fn sandbox(&self, node: &NodeId) -> bool {
        self.nodes.files().sandbox_link_kept(node)
    }

    fn runs_in(&self, row: &pill_proto::Thread) -> RunsIn {
        self.nodes.files().runs_in_of(row)
    }

    fn run(&self, node: NodeId, mut order: PageActionRun, wait: Duration) -> BoxFut<Result<PageActionResult, String>> {
        let files = self.nodes.files();
        Box::pin(async move {
            let id = files.order_id("page-action");
            order.id = id.clone();
            match files.ask_within(&node, id, pill_proto::wire::HubFrame::PageActionRun(order), wait).await? {
                pill_proto::wire::NodeFrame::PageActionResult(ran) => Ok(ran),
                _ => Err("the node answered something else".into()),
            }
        })
    }
}

/// How a bundle ran at one width, in a headless browser.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SmokeView {
    pub width: u32,
    /// It called `pill.ready()` within five seconds.
    pub ready: bool,
    /// What it threw, or rejected with nobody catching it.
    pub errors: Vec<String>,
}

/// What checks a bundle at each width before it is published: what can be
/// told of the bundle without running it ([`StaticSmoke`]) today; a
/// sandboxed headless browser (S2b) later. Tests give their own. `kit`: the
/// one the bundle is stamped with, whose names alone it is run with. `work` is
/// whose content the bundle is: it is sent nowhere that does not reach it.
pub trait SmokeCheck: Send + Sync + 'static {
    fn views(&self, html: String, kit: u32, widths: Vec<u32>, work: Reaching) -> BoxFut<Result<Vec<SmokeView>, String>>;
}

/// Without a browser: it runs nothing, and says so, which leaves a bundle to
/// what [`smoke_check`] tells without running it. One that never names
/// `pill.ready()` would never say it is ready.
pub struct StaticSmoke;

impl SmokeCheck for StaticSmoke {
    fn views(&self, _html: String, _kit: u32, _widths: Vec<u32>, _work: Reaching) -> BoxFut<Result<Vec<SmokeView>, String>> {
        Box::pin(async { Err("this hub has nothing to run a page in".to_owned()) })
    }
}

/// Whether a bundle calls `pill.ready()` anywhere.
fn calls_ready(html: &str) -> bool {
    html.contains("pill.ready(") || html.contains("pill?.ready(")
}

fn uuid_like() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or_default();
    at ^ NEXT.fetch_add(1, Ordering::Relaxed).rotate_left(32)
}

/// The smoke check this hub runs: [`StaticSmoke`]. A sandboxed headless
/// browser at 390px and 1280px is S2b's (`itm_01M9S40B17K3N8XBHH055GX45Y`),
/// plugged in here as another [`SmokeCheck`].
pub fn default_smoke() -> Arc<dyn SmokeCheck> {
    Arc::new(StaticSmoke)
}

/// A bundle smoke checked at [`SMOKE_WIDTHS`]: `Ok` with what was seen, or
/// why it is refused (what it threw at which width, or that it never said
/// ready). A smoke runner that cannot run at all lets the publish through
/// with the static check alone, and says so; so does one with nowhere to
/// run it that `work` reaches.
pub async fn smoke_check(smoke: &dyn SmokeCheck, html: &str, kit: u32, work: &Reaching) -> Result<Value, String> {
    if !calls_ready(html) {
        return Err("the page never calls `pill.ready()`: call it once its first view is drawn, or the host shows Roll back after 5 s".into());
    }
    let views = match smoke.views(html.to_owned(), kit, SMOKE_WIDTHS.to_vec(), work.clone()).await {
        Ok(views) => views,
        Err(why) => return Ok(json!({ "smoke": "static", "why": why })),
    };
    for width in SMOKE_WIDTHS {
        let Some(view) = views.iter().find(|v| v.width == width) else {
            return Err(format!("the smoke check did not run at {width}px"));
        };
        if let Some(first) = view.errors.first() {
            return Err(format!("the page threw at {width}px: {first}{}", if view.errors.len() > 1 { format!(" (and {} more)", view.errors.len() - 1) } else { String::new() }));
        }
        if !view.ready {
            return Err(format!("the page did not call `pill.ready()` within 5 s at {width}px"));
        }
    }
    Ok(json!({ "smoke": "passed", "widths": SMOKE_WIDTHS }))
}

/// Who asked for a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asker {
    /// The member viewing the page.
    Member(MemberId),
    /// The page's schedule keeping its dataset warm: its runs are noted
    /// quietly ([`SCHEDULED_NOTE_EVERY`]), and a dataset filled once already
    /// is not marked under way for each.
    Schedule,
    /// A thread that sees the View (`sidebar_page.action_run` as a lazy
    /// tool since TP-2): held to the pages it sees, as `sidebar_page.read`
    /// holds it. Never given a member's sign-in, and only an action its
    /// node's owner approved, as any run.
    Thread(pill_proto::ThreadId),
}

/// Why a thread that only reads is refused a View's action run: a run
/// does something on a machine.
pub const READS_ONLY_RUN: &str = "this thread only reads: it runs no View's action";

/// Why a thread in an Isolated VM is refused a View's action run: the
/// action is a program on a machine outside its VM.
pub const VM_RUN: &str = "this thread runs in an isolated VM: it runs no View's action, which runs on a machine outside it";

/// Why a thread kept off the owner's machines any other way (in a cloud
/// sandbox, on an Agent-Managed server, or helping a thread that is kept) is
/// refused a View's action run and its check: as one in an Isolated VM is,
/// but for an action that runs in the cloud sandbox it runs in itself.
pub const CONTAINED_RUN: &str = "this thread is kept off the owner's machines (it, or a thread it helps, runs in a cloud sandbox, an isolated VM or on an Agent-Managed server): it runs and checks no View's action on a machine outside it, only one that runs in its own cloud sandbox";

/// Why a contact's conversation is refused a View's action.
const CONTACT_RUN: &str = "a contact's conversation runs no View's action";

/// Why a thread the record does not have is refused a View's action.
const NO_THREAD_RUN: &str = "a thread the record does not have runs no View's action";

/// Why a thread is refused a View's action run on a machine its work does
/// not reach: naming neither the machine nor whether it is there.
pub const OUT_OF_REACH_RUN: &str = "this View's action runs on a machine this thread's work does not reach";

/// Why an action published from a cloud sandbox runs no more once that
/// sandbox is gone.
pub const SANDBOX_GONE: &str = "the cloud sandbox this action ran in is gone: publish the View again from a thread that runs, or name a machine (`target_node`)";

/// Where a thread may run a View's action, or have one checked: as far as
/// where it runs goes. Its reach is weighed besides as it runs
/// ([`Actions::thread_may_run_on`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MayRun {
    /// On a machine.
    Anywhere,
    /// In the cloud sandbox it runs in alone, by its link: it is kept off
    /// the owner's machines.
    InSandbox(NodeId),
}

impl MayRun {
    /// Refused where `node` (an action's) is not one it may run on.
    pub(crate) fn allows(&self, node: Option<&NodeId>) -> Result<(), String> {
        match self {
            MayRun::InSandbox(link) if node != Some(link) => Err(CONTAINED_RUN.into()),
            _ => Ok(()),
        }
    }
}

/// Where `row`'s thread may run a View's action, or why nowhere. One kept
/// off the owner's machines runs none there: in an Isolated VM, on an
/// Agent-Managed server or in a cloud sandbox, itself or through the thread
/// it helps (`SqliteStore::thread_kept_with_helped`), or as the hub's links
/// say it (`runs`: what runs it, whatever its row says). Either word is
/// enough. In a cloud sandbox the hub has the link of, it runs what runs
/// there.
fn may_run(store: &pill_record::SqliteStore, row: &pill_proto::Thread, runs: &RunsIn) -> Result<Result<MayRun, &'static str>, pill_record::StoreError> {
    if crate::file_write::runs_in_vm(store, row)? {
        return Ok(Err(VM_RUN));
    }
    let kept = store.thread_kept_with_helped(row)?;
    Ok(match &runs.link {
        _ if !runs.sandbox && kept.is_none() => Ok(MayRun::Anywhere),
        Some(link) if runs.sandbox && kept != Some(pill_record::Kept::Vm) => Ok(MayRun::InSandbox(link.clone())),
        _ => Err(CONTAINED_RUN),
    })
}

/// Where `row`'s thread runs now, as the way in knows it.
fn runs_in(way: Option<&crate::way_in::WayIn>, row: &pill_proto::Thread) -> RunsIn {
    way.and_then(|way| way.files.get()).map(|files| files.runs_in_of(row)).unwrap_or_default()
}

/// [`may_run`] for `thread`, asking for `page`'s action `only` (none: all of
/// them). One kept in its cloud sandbox is refused here, in the same words,
/// whatever is not there, not its to see or not in that sandbox.
/// `reader`: why one that only reads is refused, if it is.
async fn held_to(record: &Record, way: Option<&crate::way_in::WayIn>, thread: &pill_proto::ThreadId, page: &SidebarPageId, only: Option<&str>, reader: Option<&'static str>) -> Result<MayRun, String> {
    let id = thread.clone();
    let row = record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.map_err(|err| err.to_string())?.ok_or(NO_THREAD_RUN)?;
    let runs = runs_in(way, &row);
    let (page, only) = (page.clone(), only.map(str::to_owned));
    record
        .read(move |store| {
            if let Some(why) = reader {
                if crate::runner::reads_only_of(store, &row)? {
                    return Ok(Err(why));
                }
            }
            let held = match may_run(store, &row, &runs)? {
                Ok(held) => held,
                Err(why) => return Ok(Err(why)),
            };
            if row.contact_conversation() {
                return Ok(Err(CONTACT_RUN));
            }
            if held != MayRun::Anywhere {
                let seen = store.sidebar_page_for_call(&Actor::Thread { thread: row.id.clone() }, &page).ok();
                let picked: Vec<&SidebarPageAction> = seen.iter().flat_map(|page| &page.actions).filter(|action| only.as_ref().is_none_or(|name| action.name == *name)).collect();
                if picked.is_empty() || picked.iter().any(|action| held.allows(action.target_node.as_ref()).is_err()) {
                    return Ok(Err(CONTAINED_RUN));
                }
            }
            Ok(Ok(held))
        })
        .await
        .map_err(|err| err.to_string())?
        .map_err(str::to_owned)
}

/// Whether `thread` may ask for a View's action run
/// (`sidebar_page.action_run`): never one that only reads, itself or
/// through the helper it is, nor a contact's conversation, nor one kept off
/// the owner's machines ([`may_run`]), but for an action that runs in its own
/// cloud sandbox. A thread the record does not have runs none. Held again,
/// with the machines its work reaches, as it runs
/// ([`Actions::thread_may_run_on`]).
pub(crate) async fn thread_may_run(record: &Record, way: Option<&crate::way_in::WayIn>, thread: &pill_proto::ThreadId, page: &SidebarPageId, action: &str) -> Result<(), String> {
    held_to(record, way, thread, page, Some(action), Some(READS_ONLY_RUN)).await.map(drop)
}

/// Whether `actor` may have a View's actions checked
/// (`sidebar_page.action_preflight`), which resolves an approved one's
/// interpreter and dependencies on its machine: held as a run is
/// ([`may_run`]), save that a thread that only reads may. Where each it asks
/// for may be. The member and the hub always.
pub(crate) async fn may_preflight(record: &Record, way: Option<&crate::way_in::WayIn>, actor: &Actor, page: &SidebarPageId, only: Option<&str>) -> Result<MayRun, String> {
    let Actor::Thread { thread } = actor else { return Ok(MayRun::Anywhere) };
    held_to(record, way, thread, page, only, None).await
}

/// One flight: the runs of one action with the same arguments, and, for an
/// action given a member's sign-in, that member's alone (two members' runs
/// never share one).
type Key = (SidebarPageId, String, String, Option<MemberId>);

/// Why a View in a sealed project's action is refused a sign-in of every
/// View's.
pub const SEALED_WORKSPACE_AUTH: &str = "a View in a sealed project uses only its own sign-ins (`provider`), never every View's (`workspace:provider`)";

/// Why an action given a member's sign-in is refused on a machine that is
/// not that member's: no other member's script or machine sees it.
pub const SIGNED_OWN_MACHINE: &str = "an action given your sign-in runs only on a machine of yours";

/// Whether a project sits in a sealed compartment: its Views use their own
/// sign-ins alone. Home's Views (no project) are in none.
pub(crate) fn project_sealed(store: &pill_record::SqliteStore, project: Option<&ProjectId>) -> Result<bool, pill_record::StoreError> {
    let Some(project) = project else { return Ok(false) };
    let Some(row) = store.find::<pill_proto::Project>(project.as_str())? else { return Ok(false) };
    let Some(compartment) = row.compartment else { return Ok(false) };
    Ok(store.find::<pill_proto::Compartment>(compartment.as_str())?.is_some_and(|c| c.sealed))
}

/// Whether an action names a sign-in of every View's (`workspace:`).
pub(crate) fn names_workspace_auth(action: &SidebarPageAction) -> bool {
    action.auth_refs.values().any(|named| pill_proto::sidebar_page_auth_ref(named).is_ok_and(|r| r.scope() == PageAuthScope::Workspace))
}

/// Where a sign-in is kept, in the member's words.
fn auth_where(scope: PageAuthScope) -> &'static str {
    match scope {
        PageAuthScope::Page => "this View only",
        PageAuthScope::Workspace => "all your Views",
    }
}

/// What a run came to, for each who waited on it.
type Ran = Result<Value, String>;

/// Who asked for a run, and whether they showed the hub its local key and
/// nothing more: all that says where it may go. Weighed as the run goes, and again as one that
/// waited for its machine does ([`Actions::refire`]).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked {
    by: Asker,
    local_key: bool,
}

impl Asked {
    /// As the record keeps it with a refresh that waits.
    fn kept(&self) -> SidebarPageAsked {
        let (member, thread) = match &self.by {
            Asker::Member(member) => (Some(member.clone()), None),
            Asker::Thread(thread) => (None, Some(thread.clone())),
            Asker::Schedule => (None, None),
        };
        SidebarPageAsked { member, thread, local_key: self.local_key }
    }

    fn of(kept: &SidebarPageAsked) -> Asked {
        let by = match (&kept.thread, &kept.member) {
            (Some(thread), _) => Asker::Thread(thread.clone()),
            (None, Some(member)) => Asker::Member(member.clone()),
            (None, None) => Asker::Schedule,
        };
        Asked { by, local_key: kept.local_key }
    }

    /// The machines it may run on, as they are now ([`Machines::of`]).
    async fn machines(&self, record: &Record) -> Result<Machines, String> {
        if !self.local_key {
            return Ok(Machines::Any);
        }
        let actor = match &self.by {
            Asker::Member(member) => Actor::Member { member: member.clone() },
            Asker::Thread(thread) => Actor::Thread { thread: thread.clone() },
            Asker::Schedule => Actor::Hub,
        };
        Machines::of(record, &Shown::LocalKey, &actor).await
    }
}

/// The most askers one waiting refresh is kept for.
const ASKED_MOST: usize = 16;

/// `one` counted among those a refresh is for, once. Past [`ASKED_MOST`] the
/// thread that asked first makes room, never a member or the schedule.
fn count_in(asked: &mut Vec<Asked>, one: Asked) {
    if asked.contains(&one) {
        return;
    }
    if asked.len() >= ASKED_MOST {
        match asked.iter().position(|other| matches!(other.by, Asker::Thread(_))) {
            Some(first) => drop(asked.remove(first)),
            None => return,
        }
    }
    asked.push(one);
}

/// A refresh waiting for its node: the node and the closure it was asked
/// for, by whom, its arguments, and the dataset it marked waiting as its
/// action named it then. A refresh whose action is removed or whose dataset
/// is renamed meanwhile still clears the mark it left.
#[derive(Clone, Debug)]
struct Waiting {
    node: NodeId,
    closure: String,
    args: Value,
    dataset: Option<String>,
    asked: Vec<Asked>,
}

impl Waiting {
    /// Whether `action` is still what was asked for: the same closure, on
    /// the same node.
    fn of(&self, action: &SidebarPageAction) -> bool {
        !self.closure.is_empty() && action.closure_sha256 == self.closure && action.target_node.as_ref() == Some(&self.node)
    }

    /// Whether both wait for the same closure on the same node.
    fn same(&self, other: &Waiting) -> bool {
        self.node == other.node && self.closure == other.closure
    }

    fn kept(&self) -> SidebarPageWaitingFor {
        SidebarPageWaitingFor { node: self.node.clone(), closure_sha256: self.closure.clone(), asked: self.asked.iter().map(Asked::kept).collect() }
    }
}

/// Why a refresh that waited goes no more: its action is not the one asked
/// for.
const CHANGED_SINCE: &str = "its script or its machine changed since it was asked for";

/// Why a refresh a member asked for goes no more once they are gone.
const MEMBER_GONE: &str = "the member who asked for it is no longer one of the workspace";

/// Why a refresh a schedule asked for goes no more once it has none.
const UNSCHEDULED: &str = "the schedule that asked for it is gone";

/// Why a run did not go, or what became of it.
enum NotRun {
    /// [`FLIGHTS_MOST`] are under way: no refusal, it may go shortly.
    Busy,
    /// Refused before it went: why.
    No(String),
    /// It went, and failed: why.
    Failed(String),
}

impl From<String> for NotRun {
    fn from(why: String) -> NotRun {
        NotRun::No(why)
    }
}

/// Those a run under way answers, and is for.
#[derive(Default)]
struct Flying {
    answers: Vec<oneshot::Sender<Ran>>,
    asked: Vec<Asked>,
}

#[derive(Default)]
struct State {
    flights: HashMap<Key, Flying>,
    /// Refreshes waiting for their nodes, by node, in the order asked.
    waiting: BTreeMap<Key, Waiting>,
    /// When each scheduled action was last set off from here.
    scheduled: HashMap<(SidebarPageId, String), Millis>,
    /// The closure, machine and time a schedule's run of each action was
    /// last noted in the record.
    noted: HashMap<(SidebarPageId, String), (String, NodeId, Millis)>,
    collected_at: Millis,
}

impl State {
    /// `waiting` waits under `key`: with the refresh there already when it is
    /// of the same closure on the same node, for those who asked for either;
    /// else in its place. False where there is no room.
    fn wait(&mut self, key: Key, waiting: Waiting) -> bool {
        let full = self.waiting.len() >= WAITING_MOST;
        match self.waiting.get_mut(&key) {
            Some(there) if there.same(&waiting) => {
                there.dataset = waiting.dataset;
                for one in waiting.asked {
                    count_in(&mut there.asked, one);
                }
            }
            None if full => return false,
            _ => {
                self.waiting.insert(key, waiting);
            }
        }
        true
    }
}

/// A flight under way: its key is let go, and every asker told, when it
/// lands, and also if its task is dropped or panics on the way.
struct Flight {
    actions: Arc<Actions>,
    key: Option<Key>,
}

impl Flight {
    fn land(mut self, ran: Ran) {
        if let Some(key) = self.key.take() {
            self.actions.answer(&key, ran);
        }
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            self.actions.answer(&key, Err("the refresh ended before it answered".into()));
        }
    }
}

/// The most runs (and preflights) one machine is given at once.
pub const NODE_RUNS_MOST: usize = 4;

/// Sidebar Pages' actions on this hub.
pub struct Actions {
    record: Record,
    pages: SidebarPages,
    keys: Arc<Keys>,
    clock: Arc<dyn Clock>,
    link: Arc<dyn Link>,
    smoke: Arc<dyn SmokeCheck>,
    state: Mutex<State>,
    /// At most [`NODE_RUNS_MOST`] runs at once on each machine.
    slots: Mutex<HashMap<NodeId, Arc<tokio::sync::Semaphore>>>,
    me: std::sync::Weak<Actions>,
}

impl Actions {
    pub fn new(record: Record, pages: SidebarPages, keys: Arc<Keys>, clock: Arc<dyn Clock>, link: Arc<dyn Link>, smoke: Arc<dyn SmokeCheck>) -> Arc<Actions> {
        Arc::new_cyclic(|me| Actions { record, pages, keys, clock, link, smoke, state: Mutex::default(), slots: Mutex::default(), me: me.clone() })
    }

    /// Lets a flight's key go and tells every asker what it came to.
    fn answer(&self, key: &Key, ran: Ran) {
        let waiters = self.state().flights.remove(key).unwrap_or_default().answers;
        for to in waiters {
            let _ = to.send(ran.clone());
        }
    }

    /// One of a machine's run slots, waited for.
    async fn slot(&self, node: &NodeId) -> Option<tokio::sync::OwnedSemaphorePermit> {
        let slots = self.slots.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(node.clone()).or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(NODE_RUNS_MOST))).clone();
        slots.acquire_owned().await.ok()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The smoke runner a publish is checked with.
    pub fn smoke(&self) -> Arc<dyn SmokeCheck> {
        self.smoke.clone()
    }

    /// How many refreshes are under way, and how many wait for a node.
    pub fn pending(&self) -> (usize, usize) {
        let state = self.state();
        (state.flights.len(), state.waiting.len())
    }

    /// Tests only: a refresh waits for `node`, of a page that is gone.
    #[cfg(test)]
    pub(crate) fn wait_for(&self, node: &NodeId) {
        let key = (pill_proto::IdGen::new().id(1), "gone".to_owned(), String::new(), None);
        self.state().waiting.insert(key, Waiting { node: node.clone(), closure: "gone".into(), args: json!({}), dataset: None, asked: vec![Asked { by: Asker::Schedule, local_key: false }] });
    }

    /// Ticks: scheduled refreshes and the sweep of blobs, every `every`.
    pub fn start(self: &Arc<Self>, every: Duration) -> tokio::task::JoinHandle<()> {
        let me = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(every);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                let Some(actions) = me.upgrade() else { return };
                actions.tick().await;
            }
        })
    }

    /// One tick: every scheduled action whose time came is set off (one
    /// flight each, as any refresh), and once an hour the blobs nothing
    /// names, older than an hour, are collected.
    pub async fn tick(&self) {
        let now = self.clock.now();
        // The Views members' sign-ins are kept for, read before the record:
        // a View published after this read is never taken for one gone.
        let kept_for = self.keys.page_auth_pages();
        let pages = match self.record.read(|store| store.all::<SidebarPage>()).await {
            Ok(pages) => pages,
            Err(err) => return eprintln!("pill-hub: sidebar pages' schedules were not read: {err}"),
        };
        self.evict_waiting(&pages).await;
        // What is kept of a view that is gone goes with it: the members'
        // sign-ins for it alone too.
        {
            let live: std::collections::HashSet<&SidebarPageId> = pages.iter().map(|p| &p.id).collect();
            {
                let mut state = self.state();
                state.scheduled.retain(|(page, _), _| live.contains(page));
                state.noted.retain(|(page, _), _| live.contains(page));
            }
            for gone in kept_for.unwrap_or_default().into_iter().filter(|page| !live.contains(page)) {
                if let Err(why) = self.keys.page_auth_delete_for_page(&gone) {
                    eprintln!("pill-hub: the sign-ins kept for view {gone}, gone, were not let go: {why}");
                }
            }
        }
        // A refresh still waiting on a node that is back (one put back while
        // the hub was busy) goes now.
        let back: std::collections::BTreeSet<NodeId> = self.state().waiting.values().map(|w| w.node.clone()).filter(|node| self.link.reach(node) == Reach::Online).collect();
        for node in back {
            self.node_up(node);
        }
        for page in pages.iter().filter(|p| p.status == SidebarPageStatus::Pinned) {
            // An action its node's owner has not approved is passed over
            // quietly: it is not run, and not said again every period.
            // Approved on this schedule, too: a yes to the same script run
            // by hand is not one to it running on its own.
            for action in page.actions.iter().filter(|a| a.schedule_ms.is_some() && a.dataset.is_some() && page.approves(a)) {
                if self.due(page, action, now).await {
                    self.state().scheduled.insert((page.id.clone(), action.name.clone()), now);
                    let (me, page, name) = (self.me.upgrade(), page.id.clone(), action.name.clone());
                    if let Some(me) = me {
                        tokio::spawn(async move {
                            if let Err(why) = me.run(&page, &name, Value::Null, Asker::Schedule, &Shown::Unsaid).await {
                                eprintln!("pill-hub: page {page}'s scheduled `{name}` did not run: {why}");
                            }
                        });
                    }
                }
            }
        }
        let collect = {
            let mut state = self.state();
            let due = now.saturating_sub(state.collected_at) >= COLLECT_EVERY;
            if due {
                state.collected_at = now;
            }
            due
        };
        if collect {
            match crate::sidebar_pages::collect(&self.record, &self.pages, COLLECT_GRACE).await {
                Ok(0) => {}
                Ok(gone) => eprintln!("pill-hub: {gone} sidebar page blobs nothing named were collected"),
                Err(why) => eprintln!("pill-hub: sidebar page blobs were not collected: {why}"),
            }
        }
    }

    /// Whether a scheduled action's time came: its last attempt (or this
    /// hub's last setting off) at least `schedule_ms` ago.
    async fn due(&self, page: &SidebarPage, action: &SidebarPageAction, now: Millis) -> bool {
        let (Some(every), Some(dataset)) = (action.schedule_ms, action.dataset.clone()) else { return false };
        let key = (page.id.clone(), action.name.clone());
        let ours = self.state().scheduled.get(&key).copied();
        let id = page.id.clone();
        let last = match self.record.read(move |store| store.sidebar_page_dataset_entry(&id, &dataset)).await {
            Ok(entry) => entry.and_then(|e| e.dataset).and_then(|d| d.last_attempt.map(|a| a.at).or(d.refreshing_since)),
            Err(_) => return false,
        };
        let last = last.into_iter().chain(ours).max();
        last.is_none_or(|at| now.saturating_sub(at) >= every as Millis)
    }

    /// Refreshes waiting on a node that is gone or revoked, or for a page
    /// or action that no longer is as it was asked for, are let go, and
    /// their datasets' marks cleared: none holds a slot for ever.
    async fn evict_waiting(&self, pages: &[SidebarPage]) {
        let waiting: Vec<(Key, Waiting)> = self.state().waiting.iter().map(|(key, w)| (key.clone(), w.clone())).collect();
        if waiting.is_empty() {
            return;
        }
        let nodes: Vec<NodeId> = waiting.iter().map(|(_, w)| w.node.clone()).collect();
        let sandboxes: std::collections::HashSet<NodeId> = nodes.iter().filter(|node| self.link.sandbox(node)).cloned().collect();
        let live: std::collections::HashSet<NodeId> = match self.record.read(move |store| {
            let mut live = sandboxes;
            for node in nodes {
                if store.find::<pill_proto::Node>(node.as_str())?.is_some_and(|row| !row.revoked) {
                    live.insert(node);
                }
            }
            Ok(live)
        })
        .await
        {
            Ok(live) => live,
            Err(_) => return,
        };
        for (key, asked) in waiting {
            let still = pages.iter().find(|p| p.id == key.0 && p.status == SidebarPageStatus::Pinned).and_then(|p| p.action(&key.1)).is_some_and(|a| asked.of(a));
            if still && live.contains(&asked.node) {
                continue;
            }
            {
                // One asked for anew since these were read is another's.
                let mut state = self.state();
                if state.waiting.get(&key).is_some_and(|w| !w.same(&asked)) {
                    continue;
                }
                state.waiting.remove(&key);
            }
            let dataset = asked.dataset;
            // The dataset it marked, as its action named it then: a page
            // that is gone took its datasets with it.
            if let (true, Some(dataset)) = (pages.iter().any(|p| p.id == key.0), dataset) {
                self.clear_mark(&key.0, &dataset).await;
            }
        }
    }

    /// At the hub's start: each dataset still marked as waiting for its
    /// node (the queue lives in memory, and a restart lost it) waits again,
    /// with no arguments, for what was asked for and those who asked, as the
    /// mark says them (`waiting_for`), while its page, that action and its
    /// node are all still there and its node's owner approved it; else, or
    /// where the mark says neither, it is cleared.
    pub async fn resume(&self) {
        let pages = match self.record.read(|store| store.all::<SidebarPage>()).await {
            Ok(pages) => pages,
            Err(err) => return eprintln!("pill-hub: sidebar pages' waiting refreshes were not read: {err}"),
        };
        for page in &pages {
            for action in page.actions.iter().filter(|a| a.dataset.is_some()) {
                let (id, dataset) = (page.id.clone(), action.dataset.clone().unwrap_or_default());
                let marked = self.record.read(move |store| store.sidebar_page_dataset_entry(&id, &dataset)).await.ok().flatten().and_then(|e| e.dataset).filter(|d| d.waiting.is_some());
                let Some(marked) = marked else { continue };
                let asked = marked.waiting_for.map(|kept| Waiting { node: kept.node, closure: kept.closure_sha256, args: json!({}), dataset: action.dataset.clone(), asked: kept.asked.iter().map(Asked::of).collect() });
                // Another action may fill the same dataset: its refresh, and
                // its mark, are left to it.
                if asked.as_ref().is_some_and(|w| !w.of(action) && page.actions.iter().any(|other| other.dataset == action.dataset && w.of(other))) {
                    continue;
                }
                let fine = page.status == SidebarPageStatus::Pinned && page.approves(action) && checked_args(action, Value::Null).is_ok();
                let queued = asked.filter(|w| fine && w.of(action)).is_some_and(|w| self.state().wait((page.id.clone(), action.name.clone(), "{}".into(), None), w));
                if !queued {
                    self.clear_mark(&page.id, action.dataset.as_deref().unwrap_or_default()).await;
                }
            }
        }
        let online: std::collections::BTreeSet<NodeId> = self.state().waiting.values().map(|w| w.node.clone()).filter(|node| self.link.reach(node) == Reach::Online).collect();
        for node in online {
            self.node_up(node);
        }
    }

    /// A dataset's refresh called off: neither under way nor waiting.
    async fn clear_mark(&self, page: &SidebarPageId, dataset: &str) {
        let cause = format!("spg-mark:{page}:{dataset}:{}:{}", self.clock.now(), uuid_like());
        let mark = SidebarPageRefreshMark { page: page.clone(), name: dataset.to_owned(), waiting: None, waiting_for: None, over: true, failed: None, ran: None };
        if let Err(err) = self.record.hub(cause, Command::HubSidebarPageRefresh(mark)).await {
            eprintln!("pill-hub: view {page}'s refresh mark was not cleared: {err}");
        }
    }

    /// A node came back: the refreshes that waited for it go.
    pub fn node_up(&self, node: NodeId) {
        let ready: Vec<(Key, Waiting)> = {
            let mut state = self.state();
            let keys: Vec<Key> = state.waiting.iter().filter(|(_, w)| w.node == node).map(|(key, _)| key.clone()).collect();
            keys.into_iter().filter_map(|key| state.waiting.remove(&key).map(|w| (key, w))).collect()
        };
        let Some(me) = self.me.upgrade() else { return };
        for (key, waiting) in ready {
            let me = me.clone();
            tokio::spawn(async move { me.refire(key, waiting).await });
        }
    }

    /// A refresh that waited for its node, sent now it is back: only as it
    /// was asked for (the same closure on the same node), and for one of
    /// those who asked who may still have it run there, tried in turn. What
    /// each may do is weighed as it stands now, never taken as it stood when
    /// they asked, and never as the hub's own.
    /// - Too many under way ([`FLIGHTS_MOST`]): it waits again, its mark
    ///   kept, and goes on a later tick.
    /// - Refused before it flew (its action another script or on another node
    ///   since, not approved, nobody who asked for it let run it any more, its
    ///   arguments no longer its schema's, its script gone, its
    ///   node unable, its action gone): the "Will refresh when … is back" it
    ///   left is cleared, unless the refresh waits (or is under way) again
    ///   meanwhile.
    /// - Run, but into another dataset (its action's renamed meanwhile): the
    ///   one it marked waiting is cleared too.
    async fn refire(&self, key: Key, mut waiting: Waiting) {
        let (page, name) = (key.0.clone(), key.1.clone());
        let mut landed = None;
        while let Some(asked) = waiting.asked.first() {
            match self.attempt(&page, &name, waiting.args.clone(), asked, Some(&waiting)).await {
                Ok(ran) => {
                    landed = ran.get("dataset").and_then(Value::as_str).map(str::to_owned);
                    break;
                }
                // It waits again for those not refused yet; one asked for
                // meanwhile as its action is now is left as it is.
                Err(NotRun::Busy) => {
                    let mut state = self.state();
                    if state.waiting.get(&key).is_some_and(|w| !w.same(&waiting)) || state.wait(key.clone(), waiting.clone()) {
                        return;
                    }
                    drop(state);
                    eprintln!("pill-hub: page {page}'s `{name}`, waiting for its node, found no room to wait again");
                    break;
                }
                Err(NotRun::Failed(why)) => {
                    eprintln!("pill-hub: page {page}'s `{name}`, waiting for its node, failed: {why}");
                    break;
                }
                // Refused for this one: another who asked may still have it.
                Err(NotRun::No(why)) => {
                    eprintln!("pill-hub: page {page}'s `{name}`, waiting for its node, did not run for {:?}: {why}", asked.by);
                    waiting.asked.remove(0);
                }
            }
        }
        let Some(dataset) = waiting.dataset.filter(|marked| landed.as_ref() != Some(marked)) else { return };
        let (id, kept) = (page.clone(), dataset.clone());
        let marked = self.record.read(move |store| store.sidebar_page_dataset_entry(&id, &kept)).await.ok().flatten().and_then(|e| e.dataset).is_some_and(|d| d.waiting.is_some());
        let again = {
            let state = self.state();
            state.waiting.keys().chain(state.flights.keys()).any(|other| other.0 == page && other.1 == name)
        };
        if marked && !again {
            self.clear_mark(&page, &dataset).await;
        }
    }

    /// Runs a page's action now, or has it wait for its node: what it came
    /// to (`state`, and its `data` when it fills no dataset), or why not. On
    /// a machine what they `shown` lets them reach alone ([`Machines`]):
    /// refused before its machine is asked anything, or a sign-in or a script
    /// is opened for it.
    pub(crate) async fn run(&self, page: &SidebarPageId, name: &str, args: Value, asker: Asker, shown: &Shown) -> Result<Value, String> {
        self.attempt(page, name, args, &Asked { by: asker, local_key: *shown == Shown::LocalKey }, None).await.map_err(|not| match not {
            NotRun::Busy => format!("{FLIGHTS_MOST} refreshes are under way already: try again shortly"),
            NotRun::No(why) | NotRun::Failed(why) => why,
        })
    }

    /// [`Actions::run`], telling "too many under way" from a refusal, and a
    /// refusal from a run that failed. `waited`: the refresh it is, sent now
    /// its node is back: refused unless its action is still the one asked for
    /// and whoever asked still there.
    async fn attempt(&self, page: &SidebarPageId, name: &str, args: Value, asked: &Asked, waited: Option<&Waiting>) -> Result<Value, NotRun> {
        let asker = &asked.by;
        let page = self.page(page, asker).await?;
        let action = page.action(name).cloned().ok_or_else(|| format!("the page has no action `{name}`"))?;
        if let Some(waited) = waited {
            if !waited.of(&action) {
                return Err(NotRun::No(CHANGED_SINCE.into()));
            }
            self.still_asked(asker, &action).await?;
        }
        if let Some(node) = &action.target_node {
            asked.machines(&self.record).await?.allow(node)?;
        }
        let args = checked_args(&action, args)?;
        // A member's sign-in goes to that member's own run alone: never a
        // schedule's or the hub's, never into a shared dataset, never one
        // of every View's for a View in a sealed project.
        let signed = if action.auth_refs.is_empty() {
            None
        } else {
            let Asker::Member(member) = asker else {
                return Err(NotRun::No(format!("action `{name}` is given a member's sign-in: it runs only for the member viewing the View")));
            };
            if action.dataset.is_some() || action.schedule_ms.is_some() {
                return Err(NotRun::No(format!("action `{name}` is given a member's sign-in: it fills no shared dataset and has no schedule (publish it again without them)")));
            }
            if names_workspace_auth(&action) && self.sealed(page.project.as_ref()).await? {
                return Err(NotRun::No(SEALED_WORKSPACE_AUTH.into()));
            }
            Some(member.clone())
        };
        let node = action.target_node.clone().ok_or_else(|| format!("action `{name}` names no node: publish it again"))?;
        // ...and only on a machine of that member's: their own approval of
        // the closure (which names the sign-ins) is their consent, and no
        // other member's script or machine ever sees what they signed in
        // with. Refused before a sign-in is opened.
        if let Some(member) = &signed {
            let of = node.clone();
            let owners = self.record.read(move |store| store.node_owners(&of)).await.map_err(|err| err.to_string())?;
            if !owners.contains(member) {
                return Err(NotRun::No(SIGNED_OWN_MACHINE.into()));
            }
        }
        // A thread runs one only on a machine it reaches itself, or in its
        // own sandbox: approved for the View is not approved for a thread
        // across a wall.
        if let Asker::Thread(thread) = asker {
            self.thread_may_run_on(thread, &node).await?;
        }
        self.approved(&page, &action, &node).await?;
        self.still_there(&node).await?;
        let script = self.script_of(&action, &node).await?;
        let key: Key = (page.id.clone(), action.name.clone(), pill_proto::sidebar_page_canonical_json(&args), signed);
        // One flight per action and arguments: every asker waits for the
        // flight's answer, and the flight runs on its own, so an asker that
        // goes away (a phone backgrounded, a tab closed) never leaves the
        // key behind it.
        let (to, answer) = oneshot::channel();
        let lead = {
            // Whoever else it waited for is still to be had if it waits again.
            let asks = waited.map_or_else(|| vec![asked.clone()], |waited| waited.asked.clone());
            let mut state = self.state();
            let state = &mut *state;
            match state.flights.get_mut(&key) {
                // Joined as it is: a member joining a schedule's flight
                // (the same action, `{}`) takes its quiet too (no
                // `refreshing` mark, no `action_ran` naming them); what it
                // comes to is told to every asker alike.
                Some(flying) => {
                    flying.answers.push(to);
                    // One that found its machine away already waits for these
                    // too.
                    let waits = state.waiting.get_mut(&key).filter(|w| w.of(&action)).map(|w| &mut w.asked);
                    for whose in std::iter::once(&mut flying.asked).chain(waits) {
                        asks.iter().for_each(|one| count_in(whose, one.clone()));
                    }
                    false
                }
                None => {
                    if state.flights.len() >= FLIGHTS_MOST {
                        return Err(NotRun::Busy);
                    }
                    state.flights.insert(key.clone(), Flying { answers: vec![to], asked: asks });
                    true
                }
            }
        };
        if lead {
            let Some(me) = self.me.upgrade() else {
                self.state().flights.remove(&key);
                return Err(NotRun::No("the hub is stopping".into()));
            };
            // Who it is noted for: the member, or the thread that ran it.
            let (by, thread) = match asker {
                Asker::Member(member) => (Some(member.clone()), None),
                Asker::Thread(thread) => (None, Some(thread.clone())),
                Asker::Schedule => (None, None),
            };
            let scheduled = *asker == Asker::Schedule;
            tokio::spawn(async move {
                let flight = Flight { actions: me.clone(), key: Some(key) };
                let ran = me.fly(&page, &action, &node, &script, args, by, thread, scheduled).await;
                flight.land(ran);
            });
        }
        answer.await.unwrap_or_else(|_| Err("the refresh was dropped".into())).map_err(NotRun::Failed)
    }

    /// Refused when whoever a refresh waited for no longer asks: a member no
    /// longer one of the workspace, or a schedule the action no longer has. A
    /// thread is held as any it runs is ([`Actions::thread_may_run_on`]).
    async fn still_asked(&self, asker: &Asker, action: &SidebarPageAction) -> Result<(), String> {
        match asker {
            Asker::Thread(_) => Ok(()),
            Asker::Schedule if action.schedule_ms.is_none() => Err(UNSCHEDULED.into()),
            Asker::Schedule => Ok(()),
            Asker::Member(member) => {
                let id = member.clone();
                let row = self.record.read(move |store| store.find::<pill_proto::Member>(id.as_str())).await.map_err(|err| err.to_string())?;
                if row.is_some_and(|row| !row.revoked) { Ok(()) } else { Err(MEMBER_GONE.into()) }
            }
        }
    }

    /// Refused to a thread that only reads or a contact's conversation, and
    /// when `node` is neither the cloud sandbox the thread runs in nor, for
    /// one on a machine itself ([`may_run`]), a machine its work reaches: all
    /// [`thread_may_run`] holds it to, as it stands now. The same words for
    /// one kept from it by a sealed compartment, one gone and one never there.
    async fn thread_may_run_on(&self, thread: &pill_proto::ThreadId, node: &NodeId) -> Result<(), String> {
        let (id, on, link) = (thread.clone(), node.clone(), self.link.clone());
        self.record
            .read(move |store| {
                let Some(row) = store.find::<pill_proto::Thread>(id.as_str())? else { return Ok(Err(NO_THREAD_RUN.to_owned())) };
                if crate::runner::reads_only_of(store, &row)? {
                    return Ok(Err(READS_ONLY_RUN.to_owned()));
                }
                if row.contact_conversation() {
                    return Ok(Err(CONTACT_RUN.to_owned()));
                }
                Ok(match may_run(store, &row, &link.runs_in(&row))? {
                    Err(why) => Err(why.to_owned()),
                    Ok(MayRun::Anywhere) if !crate::targets::machines_reached(store, &row)?.contains(&on) => Err(OUT_OF_REACH_RUN.to_owned()),
                    Ok(held) => held.allows(Some(&on)),
                })
            })
            .await
            .map_err(|err| err.to_string())?
    }

    /// Refused when `node` is one nothing will ever run on again: the cloud
    /// sandbox an action was published from, let go since. A machine that
    /// is away has its row, and is waited for.
    async fn still_there(&self, node: &NodeId) -> Result<(), String> {
        if self.link.sandbox(node) {
            return Ok(());
        }
        let id = node.clone();
        match self.record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await.map_err(|err| err.to_string())? {
            Some(_) => Ok(()),
            None => Err(SANDBOX_GONE.into()),
        }
    }

    /// The page a run names: on the sidebar (a draft or a hidden page runs
    /// nothing), and, for the member or a thread, one they may see.
    async fn page(&self, page: &SidebarPageId, asker: &Asker) -> Result<SidebarPage, String> {
        // The member sees every page; a schedule's run reads as one; a
        // thread only one it sees.
        let actor = match asker {
            Asker::Member(member) => Actor::Member { member: member.clone() },
            Asker::Schedule => Actor::Member { member: placeholder_member() },
            Asker::Thread(thread) => Actor::Thread { thread: thread.clone() },
        };
        let id = page.clone();
        let found = self.record.read(move |store| Ok(store.sidebar_page_for_call(&actor, &id))).await.map_err(|err| err.to_string())?;
        found.map_err(|err| err.to_string())
    }

    /// Whether a View's project sits in a sealed compartment (refused,
    /// as sealed, when it cannot be read).
    async fn sealed(&self, project: Option<&ProjectId>) -> Result<bool, String> {
        let project = project.cloned();
        self.record.read(move |store| project_sealed(store, project.as_ref())).await.map_err(|err| err.to_string())
    }

    /// The viewing member's sign-ins an action names, opened for this run:
    /// one missing refuses it (`auth_required`), as does one expired that
    /// the run cannot renew (`auth_expired`); an `oauth` one with a refresh
    /// token goes, expired, for the run to renew. Naming the provider and
    /// where it is kept, never a value.
    fn auth_inputs(&self, page: &SidebarPage, action: &SidebarPageAction, member: &MemberId) -> Result<Vec<PageActionAuthInput>, String> {
        let now = self.clock.now();
        let mut inputs = Vec::with_capacity(action.auth_refs.len());
        for (env, named) in &action.auth_refs {
            let found = pill_proto::sidebar_page_auth_ref(named)?;
            let (scope, provider) = (found.scope(), found.provider());
            let key = scope.key(Some(&page.id))?;
            let Some((bundle, version)) = self.keys.page_auth_get(member, &key, provider)? else {
                return Err(format!("auth_required: sign in to `{provider}` ({}) first: the View asks with `pill.auth.connect`", auth_where(scope)));
            };
            if bundle.expires_at.is_some_and(|at| at <= now) && !bundle.refreshable() {
                return Err(format!("auth_expired: your sign-in to `{provider}` ({}) has expired: sign in again", auth_where(scope)));
            }
            inputs.push(PageActionAuthInput { env: env.clone(), provider: provider.to_owned(), scope, version, bundle });
        }
        Ok(inputs)
    }

    /// The sign-ins a run renewed, kept: each only when it is one the run
    /// was given (its name, provider, scope and version), of the same
    /// kind, and checks out; and only over the version it was given, so a
    /// reconnect or a disconnect meanwhile stays as the member left it.
    /// Not kept while a move copies the hub, nor once it has moved.
    async fn write_back(&self, member: &MemberId, page: &SidebarPage, given: &[PageActionAuthInput], updates: &[PageActionAuthUpdate]) {
        let now = self.clock.now();
        for update in updates {
            let Some(input) = given.iter().find(|input| input.env == update.env) else {
                eprintln!("pill-hub: view {}'s run sent back a sign-in it was not given ({}): not kept", page.id, update.env);
                continue;
            };
            if input.provider != update.provider || input.scope != update.scope || input.version != update.expected_version || input.bundle.kind != update.bundle.kind {
                eprintln!("pill-hub: view {}'s run sent back `{}` as another sign-in than it was given: not kept", page.id, update.env);
                continue;
            }
            // A part the write-back leaves out is kept as it was: a renewal
            // that sends a new access token alone keeps the refresh token.
            let bundle = input.bundle.merge_update(&update.bundle);
            if bundle == input.bundle {
                continue;
            }
            if let Err(why) = bundle.validate() {
                eprintln!("pill-hub: view {}'s run sent back `{}` and it was refused: {why}", page.id, update.env);
                continue;
            }
            let Ok(key) = input.scope.key(Some(&page.id)) else { continue };
            if let Err(why) = self.keys.write(|keys| keys.page_auth_put_if(member, &key, &input.provider, &bundle, input.version, now)).await {
                eprintln!("pill-hub: view {}'s renewed sign-in `{}` was not kept: {why}", page.id, input.provider);
            }
        }
    }

    /// Whether this run may go ([`SidebarPage::approves`]): its closure, and
    /// its schedule if it has one, approved by its node's owner,
    /// by publishing it themselves (or a thread of theirs did) or with
    /// `sidebar_page.action_approve`. Running a view approves nothing: an
    /// action another member published for your node waits for your
    /// explicit approval, however you came to run it.
    async fn approved(&self, page: &SidebarPage, action: &SidebarPageAction, node: &NodeId) -> Result<(), String> {
        if action.closure_sha256.is_empty() {
            return Err(format!("action `{}` has no closure hash: publish the view again", action.name));
        }
        if page.approves(action) {
            return Ok(());
        }
        Err(format!(
            "action `{}` is not approved to run on {}: only that machine's owner approves what runs there (`sidebar_page.action_approve`)",
            action.name,
            self.node_name(node).await
        ))
    }

    /// The action's script as the hub keeps it, checked: its bytes still
    /// its hash, and its whole closure still the one approved. A script
    /// changed on disk, or an action changed in the record, runs nothing.
    async fn script_of(&self, action: &SidebarPageAction, node: &NodeId) -> Result<String, String> {
        let (pages, blob) = (self.pages.clone(), action.script_sha256.clone());
        let script = tokio::task::spawn_blocking(move || pages.script(&blob)).await.map_err(|err| err.to_string())?.ok_or_else(|| format!("action `{}`'s script is not kept on this hub", action.name))?;
        tampered(action, &script, node)?;
        Ok(script)
    }

    /// One run, its dataset marked under way first and filled (or its
    /// failure noted) after. A schedule's run is quieter: a dataset filled
    /// once already is not marked under way, and its run is noted only as
    /// [`Actions::note_scheduled`] says. Its failures are kept as any. Noted
    /// for `by` (the member) or `thread` (the thread that ran it).
    #[allow(clippy::too_many_arguments)]
    async fn fly(&self, page: &SidebarPage, action: &SidebarPageAction, node: &NodeId, script: &str, args: Value, by: Option<MemberId>, thread: Option<pill_proto::ThreadId>, scheduled: bool) -> Ran {
        let dataset = action.dataset.clone().unwrap_or_default();
        let signed = !action.auth_refs.is_empty();
        // A run given a member's sign-in may renew it at its provider, whose
        // refresh token is good once: none goes while what it renews could not
        // be kept. Asked again right before it goes.
        if signed {
            self.keys.stays()?;
        }
        match self.link.reach(node) {
            Reach::Unable(why) => return Err(format!("{} cannot run it: {why}", self.node_name(node).await)),
            // A member's sign-in is never held waiting for a machine.
            Reach::Away if signed => return Err(format!("{} is away: an action given your sign-in runs only while its machine is connected", self.node_name(node).await)),
            Reach::Away => {
                let key: Key = (page.id.clone(), action.name.clone(), pill_proto::sidebar_page_canonical_json(&args), None);
                let kept = {
                    let mut state = self.state();
                    // Everyone this flight is for: those who joined it too.
                    let asked = state.flights.get(&key).map(|flying| flying.asked.clone()).unwrap_or_default();
                    if !state.wait(key.clone(), Waiting { node: node.clone(), closure: action.closure_sha256.clone(), args, dataset: action.dataset.clone(), asked }) {
                        return Err(format!("{WAITING_MOST} refreshes wait for their nodes already"));
                    }
                    state.waiting.get(&key).map(Waiting::kept)
                };
                let waiting = format!("Will refresh when {} is back", self.node_name(node).await);
                if !dataset.is_empty() {
                    self.mark(page, &dataset, Some((waiting.clone(), kept)), None).await;
                }
                return Ok(json!({ "state": "waiting", "waiting": waiting, "dataset": action.dataset }));
            }
            Reach::Online => {}
        }
        if !dataset.is_empty() && !(scheduled && self.filled(page, &dataset).await) {
            self.mark(page, &dataset, None, None).await;
        }
        let secrets = match self.secrets(page.project.as_ref(), action).await {
            Ok(secrets) => secrets,
            Err(why) => return self.failed(page, action, why, Vec::new()).await,
        };
        let auth_inputs = match (signed, by.as_ref()) {
            (false, _) => Vec::new(),
            (true, Some(member)) => match self.auth_inputs(page, action, member) {
                Ok(inputs) => inputs,
                Err(why) => return self.failed(page, action, why, Vec::new()).await,
            },
            (true, None) => return self.failed(page, action, format!("action `{}` is given a member's sign-in: it runs only for the member viewing the View", action.name), Vec::new()).await,
        };
        let order = PageActionRun {
            id: String::new(),
            page: page.id.clone(),
            action: action.name.clone(),
            interpreter: action.interpreter,
            script: script.to_owned(),
            args_schema: action.args_schema.clone(),
            env: action.env.clone(),
            secret_refs: action.secret_refs.clone(),
            secrets,
            timeout_ms: action.timeout(),
            target_node: node.clone(),
            closure_sha256: action.closure_sha256.clone(),
            stdin: args.to_string(),
            preflight: false,
            auth_refs: action.auth_refs.clone(),
            auth_inputs: auth_inputs.clone(),
        };
        let wait = Duration::from_millis(u64::from(action.timeout())) + ANSWER_GRACE;
        // A machine runs a few at once; the rest wait their turn.
        let _slot = self.slot(node).await;
        if let Some(Err(why)) = signed.then(|| self.keys.stays()) {
            return self.failed(page, action, why, Vec::new()).await;
        }
        // Noted before it goes: which view, action, closure and machine,
        // and for whom. Never a secret.
        if !scheduled || self.note_scheduled(page, action, node) {
            let ran_note = pill_proto::SidebarPageActionRan { action: action.name.clone(), closure_sha256: action.closure_sha256.clone(), node: node.clone(), by: by.clone(), thread };
            let cause = format!("spg-ran:{}:{}:{}:{}", page.id, action.name, self.clock.now(), uuid_like());
            let note = SidebarPageRefreshMark { page: page.id.clone(), name: String::new(), waiting: None, waiting_for: None, over: false, failed: None, ran: Some(ran_note) };
            if let Err(err) = self.record.hub(cause, Command::HubSidebarPageRefresh(note)).await {
                eprintln!("pill-hub: view {}'s run of `{}` was not noted: {err}", page.id, action.name);
            }
        }
        let ran = match self.link.run(node.clone(), order, wait).await {
            Ok(ran) => ran,
            Err(why) => return self.failed(page, action, format!("{}: {why}", self.node_name(node).await), Vec::new()).await,
        };
        let stderr: Vec<String> = ran.stderr_tail.lines().map(str::to_owned).collect();
        if !ran.ok {
            let why = match (&ran.error, ran.timed_out, ran.exit_code) {
                (Some(error), _, _) => error.clone(),
                (None, true, _) => format!("it ran past its {} ms", action.timeout()),
                (None, false, Some(code)) => format!("it exited {code}"),
                (None, false, None) => "it failed".into(),
            };
            return self.failed(page, action, why, stderr).await;
        }
        if ran.stdout_over || ran.stdout.len() > pill_proto::SIDEBAR_PAGE_STDOUT_MOST {
            return self.failed(page, action, format!("it printed more than {} MiB on stdout", pill_proto::SIDEBAR_PAGE_STDOUT_MOST / (1024 * 1024)), stderr).await;
        }
        // What it renewed is kept before what it printed is read: a token
        // refreshed by a run that exited 0 is the member's however its
        // output reads. (A run that failed, or printed past its limit, sends
        // none back: the node scrubs what it renewed from its stderr and
        // keeps nothing of it.)
        if let (Some(member), false) = (by.as_ref(), ran.auth_updates.is_empty()) {
            self.write_back(member, page, &auth_inputs, &ran.auth_updates).await;
        }
        let data: Value = match serde_json::from_str(ran.stdout.trim()) {
            Ok(data) => data,
            Err(err) => return self.failed(page, action, format!("its stdout is not one JSON value: {err}"), stderr).await,
        };
        if dataset.is_empty() {
            return Ok(json!({ "state": "ran", "data": data, "ms": ran.ms }));
        }
        let text = data.to_string();
        let (pages, kept) = (self.pages.clone(), text.clone());
        let blob = match tokio::task::spawn_blocking(move || pages.keep_dataset(&kept)).await {
            Ok(Ok(blob)) => blob,
            Ok(Err(why)) => return Err(format!("its dataset was not kept: {why}")),
            Err(why) => return Err(format!("its dataset was not kept: {why}")),
        };
        let put = SidebarPageDatasetPut {
            page: page.id.clone(),
            name: dataset.clone(),
            data: None,
            path: None,
            attachment: None,
            data_sha256: blob,
            data_bytes: text.len() as u64,
            error: None,
            stale_after_ms: action.stale_after_ms,
        };
        let cause = format!("spg-run:{}:{}:{}:{}", page.id, action.name, self.clock.now(), uuid_like());
        let state = match self.record.hub(cause, Command::SidebarPageDatasetPut(put)).await {
            Ok(applied) => serde_json::to_value(&applied.output).ok().and_then(|o| o.get("state").cloned()).unwrap_or(json!("fresh")),
            Err(why) => return Err(format!("its dataset was not kept: {why}")),
        };
        Ok(json!({ "state": state, "dataset": dataset, "bytes": text.len(), "ms": ran.ms }))
    }

    /// Whether a dataset was filled once already: a schedule's refresh of it
    /// is not marked under way (its last good content is served, and its
    /// answer says how it went). One never filled (every attempt failed)
    /// shows each retry under way.
    async fn filled(&self, page: &SidebarPage, dataset: &str) -> bool {
        let (id, name) = (page.id.clone(), dataset.to_owned());
        self.record.read(move |store| store.sidebar_page_dataset_entry(&id, &name)).await.ok().flatten().and_then(|e| e.dataset).is_some_and(|d| d.last_good.is_some())
    }

    /// Whether a schedule's run of an action is noted in the record: its
    /// first, one of another closure or on another machine, and then at
    /// most once each [`SCHEDULED_NOTE_EVERY`]. Taken as noted when it says
    /// yes.
    fn note_scheduled(&self, page: &SidebarPage, action: &SidebarPageAction, node: &NodeId) -> bool {
        let now = self.clock.now();
        let mut state = self.state();
        let key = (page.id.clone(), action.name.clone());
        let fresh = state.noted.get(&key).is_some_and(|(closure, at_node, at)| *closure == action.closure_sha256 && at_node == node && now.saturating_sub(*at) < SCHEDULED_NOTE_EVERY);
        if !fresh {
            state.noted.insert(key, (action.closure_sha256.clone(), node.clone(), now));
        }
        !fresh
    }

    /// A run that failed: its dataset's last attempt (its last good content
    /// left as it is) and the page's diagnostics say why, with stderr's tail.
    /// A run given a member's sign-in keeps nothing of its failure: why goes
    /// back to that member alone, never into the View's shared diagnostics.
    async fn failed(&self, page: &SidebarPage, action: &SidebarPageAction, why: String, stderr: Vec<String>) -> Ran {
        let why = pill_proto::sidebar_page_cut(&why, pill_proto::SIDEBAR_PAGE_ERROR_MOST);
        if !action.auth_refs.is_empty() {
            return Err(why);
        }
        let failed = pill_proto::SidebarPageActionFailed { action: action.name.clone(), version: page.version, message: why.clone(), stderr };
        self.mark(page, "", None, Some(failed)).await;
        if let Some(dataset) = &action.dataset {
            let put = SidebarPageDatasetPut { page: page.id.clone(), name: dataset.clone(), data: None, path: None, attachment: None, data_sha256: String::new(), data_bytes: 0, error: Some(why.clone()), stale_after_ms: action.stale_after_ms };
            let cause = format!("spg-fail:{}:{}:{}:{}", page.id, action.name, self.clock.now(), uuid_like());
            if let Err(err) = self.record.hub(cause, Command::SidebarPageDatasetPut(put)).await {
                eprintln!("pill-hub: view {}'s `{}` failed and that was not noted: {err}", page.id, action.name);
            }
        }
        Err(why)
    }

    /// Marks a dataset's refresh (under way, or waiting), or keeps a failed
    /// run in the page's diagnostics.
    async fn mark(&self, page: &SidebarPage, dataset: &str, waiting: Option<(String, Option<SidebarPageWaitingFor>)>, failed: Option<SidebarPageActionFailed>) {
        let (waiting, waiting_for) = waiting.unzip();
        let cause = format!("spg-mark:{}:{dataset}:{}:{}", page.id, self.clock.now(), uuid_like());
        let mark = SidebarPageRefreshMark { page: page.id.clone(), name: dataset.to_owned(), waiting, waiting_for: waiting_for.flatten(), over: false, failed, ran: None };
        if let Err(err) = self.record.hub(cause, Command::HubSidebarPageRefresh(mark)).await {
            eprintln!("pill-hub: view {}'s refresh was not marked: {err}", page.id);
        }
    }

    async fn node_name(&self, node: &NodeId) -> String {
        if self.link.sandbox(node) {
            return "its cloud sandbox".into();
        }
        let id = node.clone();
        self.record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await.ok().flatten().map(|n| n.name).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| node.to_string())
    }

    /// The hub's secrets an action names, by environment name: only those
    /// its page's scope may use (as a routine of that scope would); a node's
    /// own are read on the node. A secret not kept, or not the scope's,
    /// refuses the run, naming it, never its value.
    async fn secrets(&self, project: Option<&ProjectId>, action: &SidebarPageAction) -> Result<BTreeMap<String, String>, String> {
        let hub_refs: BTreeMap<String, String> = action
            .secret_refs
            .iter()
            .filter_map(|(env, named)| match pill_proto::sidebar_page_secret_ref(named) {
                Ok(SidebarPageSecretRef::Hub(name)) => Some((env.clone(), name.to_owned())),
                _ => None,
            })
            .collect();
        if hub_refs.is_empty() {
            return Ok(BTreeMap::new());
        }
        let reached = crate::reads::secret_uses_of_work(&self.record, &self.keys, project).await?;
        crate::routines::secret_env(&self.keys, &reached, &[], &hub_refs, None)
    }

    /// Checks a view's actions can run, without running them: each closure
    /// whole, its hub secrets kept and the scope's, and, only for a closure
    /// its node's owner approved (or, publishing, one the publisher's own
    /// node takes from them: `may_reach`), on the node its interpreter, `uv`
    /// and dependencies. Any other is `approval: pending`, and nothing is
    /// sent to its node. The actions are checked side by side, within one
    /// budget ([`PREFLIGHT_BUDGET`]), each held to it on its own: a node
    /// that does not answer in time is "not checked yet" for its action
    /// alone, and every other action's checks, done by then, are kept.
    pub async fn preflight(&self, page: &SidebarPage, only: Option<&str>, scripts: &(dyn Fn(&SidebarPageAction) -> Option<String> + Sync), may_reach: &(dyn Fn(&SidebarPageAction) -> bool + Sync)) -> Value {
        self.preflight_within(page, only, scripts, may_reach, PREFLIGHT_BUDGET).await
    }

    /// [`Actions::preflight`], within `budget`.
    pub(crate) async fn preflight_within(
        &self,
        page: &SidebarPage,
        only: Option<&str>,
        scripts: &(dyn Fn(&SidebarPageAction) -> Option<String> + Sync),
        may_reach: &(dyn Fn(&SidebarPageAction) -> bool + Sync),
        budget: Duration,
    ) -> Value {
        let deadline = tokio::time::Instant::now() + budget;
        let picked: Vec<&SidebarPageAction> = page.actions.iter().filter(|a| only.is_none_or(|name| a.name == name)).collect();
        let checks = picked.iter().map(|action| async move {
            // A backstop past the budget: the node's part is held to the
            // budget itself (in `preflight_one`), its own checks to this.
            match tokio::time::timeout_at(deadline + PREFLIGHT_GRACE, self.preflight_one(page, action, scripts(action), may_reach(action), deadline)).await {
                Ok(done) => done,
                Err(_) => {
                    let late = PageActionCheck { check: "node".into(), ok: true, detail: format!("not checked yet: its checks took past {} s", budget.as_secs()) };
                    (true, vec![late], action.target_node.clone())
                }
            }
        });
        let done = futures_util::future::join_all(checks).await;
        let mut reports = Vec::new();
        let mut all_ok = true;
        for (action, (ok, checks, node)) in picked.iter().zip(done) {
            all_ok &= ok;
            reports.push(json!({ "action": action.name, "node": node, "ok": ok, "checks": checks.iter().map(|c| json!({ "check": c.check, "ok": c.ok, "detail": c.detail })).collect::<Vec<_>>() }));
        }
        json!({ "page": page.id, "ok": all_ok, "actions": reports })
    }

    async fn preflight_one(&self, page: &SidebarPage, action: &SidebarPageAction, script: Option<String>, may_reach: bool, deadline: tokio::time::Instant) -> (bool, Vec<PageActionCheck>, Option<NodeId>) {
        let check = |check: &str, ok: bool, detail: String| PageActionCheck { check: check.into(), ok, detail };
        let mut checks = Vec::new();
        let Some(node) = action.target_node.clone() else {
            checks.push(check("node", false, "it names no machine".into()));
            return (false, checks, None);
        };
        let Some(script) = script else {
            checks.push(check("script", false, "its script is not kept on this hub".into()));
            return (false, checks, Some(node));
        };
        match tampered(action, &script, &node) {
            Ok(()) => checks.push(check("closure", true, action.closure_sha256.clone())),
            Err(why) => checks.push(check("closure", false, why)),
        }
        match self.secrets(page.project.as_ref(), action).await {
            Ok(secrets) => {
                for name in secrets.keys() {
                    checks.push(check(&format!("secret:{name}"), true, "kept, and the view's work may use it".into()));
                }
            }
            Err(why) => checks.push(check("secrets", false, why)),
        }
        for (env, named) in &action.secret_refs {
            if let Ok(SidebarPageSecretRef::Node(_)) = pill_proto::sidebar_page_secret_ref(named) {
                checks.push(check(&format!("secret:{env}"), true, "read from the machine's keychain when it runs; never looked up ahead".into()));
            }
        }
        // A member's sign-in is the member's alone: said, never looked up.
        let sealed = names_workspace_auth(action) && self.sealed(page.project.as_ref()).await.unwrap_or(true);
        for (env, named) in &action.auth_refs {
            match pill_proto::sidebar_page_auth_ref(named) {
                Ok(found) if found.scope() == PageAuthScope::Workspace && sealed => checks.push(check(&format!("auth:{env}"), false, SEALED_WORKSPACE_AUTH.into())),
                Ok(found) => checks.push(check(
                    &format!("auth:{env}"),
                    true,
                    format!("the viewing member's own sign-in to `{}` ({}): given only when they run it on a machine of theirs, never looked up ahead", found.provider(), auth_where(found.scope())),
                )),
                Err(why) => checks.push(check(&format!("auth:{env}"), false, why)),
            }
        }
        // Nothing reaches a machine for a closure its owner has not taken.
        if !(may_reach || page.approves(action)) {
            checks.push(check("approval", true, "pending: it reaches its machine once that machine's owner approves it (`sidebar_page.action_approve`)".into()));
            let ok = checks.iter().all(|c| c.ok);
            return (ok, checks, Some(node));
        }
        checks.push(check("approval", true, "approved by the machine's owner".into()));
        let name = self.node_name(&node).await;
        match self.link.reach(&node) {
            Reach::Away => checks.push(check("node", true, format!("not checked yet: {name} is away; checked on it once it is back"))),
            Reach::Unable(why) => checks.push(check("node", false, why)),
            Reach::Online => {
                let order = PageActionRun {
                    id: String::new(),
                    page: page.id.clone(),
                    action: action.name.clone(),
                    interpreter: action.interpreter,
                    script,
                    args_schema: action.args_schema.clone(),
                    env: action.env.clone(),
                    secret_refs: action.secret_refs.clone(),
                    // A preflight is given no secret's value.
                    secrets: BTreeMap::new(),
                    timeout_ms: action.timeout(),
                    target_node: node.clone(),
                    closure_sha256: action.closure_sha256.clone(),
                    stdin: String::new(),
                    preflight: true,
                    // Named for its closure; a preflight is given none.
                    auth_refs: action.auth_refs.clone(),
                    auth_inputs: Vec::new(),
                };
                // Its turn on the machine and its answer, within the budget:
                // past it, this action alone is "not checked yet".
                let asked = async {
                    let _slot = self.slot(&node).await;
                    self.link.run(node.clone(), order, PREFLIGHT_WAIT).await
                };
                let answered = tokio::time::timeout_at(deadline, asked).await.unwrap_or_else(|_| Err("it did not answer within the preflight's time".into()));
                match answered {
                    Ok(ran) => {
                        checks.push(check("node", true, "answering".into()));
                        checks.extend(ran.checks);
                        if let Some(error) = ran.error.filter(|_| !ran.ok) {
                            checks.push(check("preflight", false, error));
                        }
                    }
                    // Not answered in time, or gone meanwhile: a warning,
                    // never a refusal.
                    Err(why) => checks.push(check("node", true, format!("not checked yet: {name}: {why}"))),
                }
            }
        }
        let ok = checks.iter().all(|c| c.ok);
        (ok, checks, Some(node))
    }
}

/// A member id no row has: what the hub's own read of a page goes as,
/// since the member sees every page. Never written anywhere.
fn placeholder_member() -> MemberId {
    "mem_00000000000000000000000000".parse().expect("a well formed member id")
}

/// Refused when an action's script or closure no longer hashes to what was
/// approved.
pub fn tampered(action: &SidebarPageAction, script: &str, node: &NodeId) -> Result<(), String> {
    if pill_proto::sidebar_page_sha256(script.as_bytes()) != action.script_sha256 {
        return Err(format!("action `{}`'s script no longer matches its hash: it is not run", action.name));
    }
    if pill_proto::sidebar_page_closure(action, script, node) != action.closure_sha256 {
        return Err(format!("action `{}`'s closure no longer matches what was approved: it is not run", action.name));
    }
    Ok(())
}

/// A run's arguments: an object (`{}` when none), 64 KiB at most, held to
/// the action's `args_schema`.
pub fn checked_args(action: &SidebarPageAction, args: Value) -> Result<Value, String> {
    let args = if args.is_null() { json!({}) } else { args };
    if !args.is_object() {
        return Err(format!("action `{}`'s arguments are a JSON object", action.name));
    }
    if args.to_string().len() > pill_proto::SIDEBAR_PAGE_ARGS_MOST {
        return Err(format!("an action's arguments hold at most {} KiB", pill_proto::SIDEBAR_PAGE_ARGS_MOST / 1024));
    }
    if let Some(schema) = &action.args_schema {
        pill_proto::sidebar_page_args_fit(schema, &args).map_err(|why| format!("action `{}`'s arguments: {why}", action.name))?;
    }
    Ok(args)
}

/// Whose content a published page is, as a sandbox provider's reach weighs
/// it: the work of the project it lands in (none: outside projects) and,
/// published by a thread, all of that thread's, which wrote it. A provider
/// must reach every side. Refused (`None`) for a thread that is not there.
fn publish_work(store: &pill_record::SqliteStore, actor: &Actor, project: Option<&ProjectId>) -> Result<Option<Reaching>, pill_record::StoreError> {
    let mut work = crate::reach::of_work(store, project)?;
    if let Actor::Thread { thread } = actor {
        let Some(row) = store.find::<pill_proto::Thread>(thread.as_str())? else { return Ok(None) };
        work.between = crate::reach::reaching(store, &row)?.sides().cloned().collect();
    }
    Ok(Some(work))
}

/// Before a publish goes to the record: a new bundle smoke checked, and new
/// or changed actions preflighted on their nodes. A preflight that found a
/// node away, or a closure not approved yet, lets the publish through (the
/// page says so when it runs); one that found the interpreter, `uv`, a
/// dependency or a secret missing refuses it, saying which. `shown`: how its
/// publisher was kept as it came in ([`pill_proto::Shown::KeptOff`]), so none
/// is checked on a machine it was kept off, wherever it is by now.
///
/// Says how a new bundle was checked: run, or, where nothing could run it,
/// by its text alone. None where it brings none.
pub async fn before_publish(actions: Option<&Arc<Actions>>, record: &Record, actor: &Actor, shown: &pill_proto::Shown, command: &Command, staged: &crate::sidebar_pages::Staged) -> Result<Option<StockViewChecked>, pill_proto::Rejected> {
    let Command::SidebarPageUpsert(up) = command else { return Ok(None) };
    let html = staged.html();
    if html.is_none() && up.actions.as_ref().is_none_or(|a| a.is_empty()) {
        return Ok(None);
    }
    // Where it lands, before anything of it is run anywhere: the bundle is
    // that project's content, sealed or not.
    let (target, who) = (up.clone(), actor.clone());
    let landing: Result<Landing, crate::record::RecordError> = record
        .read(move |store| {
            let Some((project, had)) = store.sidebar_page_publish_target(&who, &target)? else { return Ok(None) };
            Ok(publish_work(store, &who, project.as_ref())?.map(|work| (project, had, work)))
        })
        .await;
    let mut checked = None;
    if let Some(html) = html {
        // Landing nowhere (the record will refuse it), or whose work it is
        // not read: checked without running it, never sent to a sandbox.
        let (smoke, work) = match &landing {
            Ok(Some((_, _, work))) => (actions.map_or_else(default_smoke, |a| a.smoke()), work.clone()),
            _ => (default_smoke(), Reaching::default()),
        };
        let kit = up.kit.unwrap_or(pill_proto::SIDEBAR_PAGE_KIT_LEAST);
        let seen = smoke_check(smoke.as_ref(), html, kit, &work).await.map_err(|why| pill_proto::Rejected::invalid(format!("the smoke check refused it: {why}")))?;
        checked = Some(if seen["smoke"] == "passed" { StockViewChecked::Ran } else { StockViewChecked::Static });
    }
    preflight_new(actions, record, actor, shown, up, landing, staged).await?;
    Ok(checked)
}

/// Where a publish lands: its project, the actions the page has now, and whose
/// work it is ([`publish_work`]). None where the record will refuse it.
type Landing = Option<(Option<ProjectId>, Vec<SidebarPageAction>, Reaching)>;

/// [`before_publish`]'s second half: the actions a publish brings, for where
/// it was read to land.
async fn preflight_new(actions: Option<&Arc<Actions>>, record: &Record, actor: &Actor, shown: &pill_proto::Shown, up: &pill_proto::SidebarPageUpsert, landing: Result<Landing, crate::record::RecordError>, staged: &crate::sidebar_pages::Staged) -> Result<(), pill_proto::Rejected> {
    let Some(new) = up.actions.as_ref().filter(|a| !a.is_empty()) else { return Ok(()) };
    // Only what changed: an action the page has as it is, under any name,
    // was checked when it was published, or waits for its machine's owner
    // (`approve_own` leaves it waiting). And the project its work is the work
    // of: where the record will place it, by the record's own rules (the page
    // it names by `page` or `slug`, else the sidebar it names, else a project
    // thread's own). A project's secrets are checked as that project's, never Home's.
    // A publish the record will refuse is checked no further here: its
    // refusal is the record's alone to say, so no preflight answers for a
    // page or a project the publisher may not see. (A move,
    // `sidebar_page_update_meta`, or a revert is not a publish and checks
    // nothing ahead: a secret its new project's work may not use is refused
    // at its first run, and said in its diagnostics.)
    let (project, had): (Option<ProjectId>, Vec<SidebarPageAction>) = match landing {
        Ok(Some((project, had, _))) => (project, had),
        Ok(None) => return Ok(()),
        // A View given every View's sign-in is refused, as sealed, when
        // where it lands cannot be read; any other is let through unchecked.
        Err(err) if new.iter().any(names_workspace_auth) => {
            return Err(pill_proto::Rejected::invalid(format!("{SEALED_WORKSPACE_AUTH}: where the View lands was not read ({err})")));
        }
        Err(err) => {
            eprintln!("pill-hub: where a publish lands was not read, so its actions were not preflighted: {err}");
            return Ok(());
        }
    };
    // A View in a sealed project is given its own sign-ins alone: refused
    // here (as sealed, when that cannot be read), whatever runs actions.
    if new.iter().any(names_workspace_auth) {
        let of = project.clone();
        if record.read(move |store| project_sealed(store, of.as_ref())).await.unwrap_or(true) {
            return Err(pill_proto::Rejected::invalid(format!("{SEALED_WORKSPACE_AUTH}: name the View's own (`page:<provider>`)")));
        }
    }
    let Some(actions) = actions else { return Ok(()) };
    let changed: Vec<SidebarPageAction> = new.iter().filter(|a| !had.iter().any(|h| h.closure_sha256 == a.closure_sha256 && h.target_node == a.target_node)).cloned().collect();
    if changed.is_empty() {
        return Ok(());
    }
    let draft = SidebarPage {
        id: up.page.clone().unwrap_or_else(|| "spg_00000000000000000000000000".parse().expect("a well formed page id")),
        project,
        deliverable: None,
        wiki_page: None,
        slug: up.slug.clone().unwrap_or_default(),
        title: up.title.clone().unwrap_or_default(),
        icon: String::new(),
        icon_custom: None,
        badge: None,
        layout: Default::default(),
        rank: pill_proto::Rank::first(),
        status: SidebarPageStatus::Draft,
        version: 0,
        ever_pinned: false,
        last_good_version: None,
        bundle_sha256: String::new(),
        kit_version: pill_proto::SIDEBAR_PAGE_KIT_VERSION,
        actions: changed,
        created_by_thread: None,
        created_at: 0,
        updated_at: 0,
        versions: Vec::new(),
        approved: Vec::new(),
        read_grants: Vec::new(),
        origin: None,
        contracts: Vec::new(),
        author: None,
        custom: None,
        custom_rev: 0,
        rev: pill_proto::Revision::ZERO,
        created_rev: pill_proto::Revision::ZERO,
    };
    // Reached for an action the record will approve as it is published
    // alone, by the record's own rule. Any other is pending: its machine is
    // asked nothing before its owner says yes; so is one the publisher was
    // kept off as it came in (`shown`). Each is matched whole, never
    // by its name: two of one name are refused by `prepare_kept` and the
    // record, and one approved would else take the other to its machine.
    let (who, asked, from_sandbox, shown) = (actor.clone(), draft.actions.clone(), up.from_sandbox, shown.clone());
    let own: Vec<SidebarPageAction> = record
        .read(move |store| {
            let mut own = Vec::new();
            for action in asked {
                if store.sidebar_page_publish_approves(&who, &action, from_sandbox, &shown)? {
                    own.push(action);
                }
            }
            Ok(own)
        })
        .await
        .unwrap_or_default();
    // Each action is held to the budget on its own: one machine slow to
    // answer never drops what the others found.
    let report = actions.preflight(&draft, None, &|action| staged.script(&action.script_sha256).map(str::to_owned), &|action| own.contains(action)).await;
    let broken: Vec<String> = report["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|a| {
            let name = a["action"].as_str().unwrap_or_default().to_owned();
            a["checks"].as_array().into_iter().flatten().filter(|c| c["ok"] == false).map(move |c| format!("`{name}` {}: {}", c["check"].as_str().unwrap_or_default(), c["detail"].as_str().unwrap_or_default())).collect::<Vec<_>>()
        })
        .collect();
    if broken.is_empty() {
        return Ok(());
    }
    Err(pill_proto::Rejected::invalid(format!("an action's preflight failed, so the page was not published: {}. Fix it on the node (or the action) and publish again; `sidebar_page_action_preflight` checks again without publishing", broken.join("; "))))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Views(Vec<SmokeView>);

    impl SmokeCheck for Views {
        fn views(&self, _html: String, _kit: u32, _widths: Vec<u32>, _work: Reaching) -> BoxFut<Result<Vec<SmokeView>, String>> {
            let views = self.0.clone();
            Box::pin(async move { Ok(views) })
        }
    }

    struct Broken;

    impl SmokeCheck for Broken {
        fn views(&self, _html: String, _kit: u32, _widths: Vec<u32>, _work: Reaching) -> BoxFut<Result<Vec<SmokeView>, String>> {
            Box::pin(async { Err("no browser".to_owned()) })
        }
    }

    const READY: &str = "<main class=\"u-page\"></main><script>pill.ready();</script>";

    fn fine(width: u32) -> SmokeView {
        SmokeView { width, ready: true, errors: Vec::new() }
    }

    #[tokio::test]
    async fn a_bundle_is_smoke_checked_at_both_widths() {
        // Passes at both widths.
        let passed = smoke_check(&Views(vec![fine(390), fine(1280)]), READY, 2, &Reaching::default()).await.unwrap();
        assert_eq!(passed["smoke"], "passed");
        // An uncaught error at either width refuses it, naming the width.
        let threw = smoke_check(&Views(vec![fine(390), SmokeView { width: 1280, ready: true, errors: vec!["TypeError: x is undefined".into()] }]), READY, 2, &Reaching::default()).await.unwrap_err();
        assert!(threw.contains("1280px") && threw.contains("TypeError"), "{threw}");
        let phone = smoke_check(&Views(vec![SmokeView { width: 390, ready: true, errors: vec!["boom".into(), "again".into()] }, fine(1280)]), READY, 2, &Reaching::default()).await.unwrap_err();
        assert!(phone.contains("390px") && phone.contains("1 more"), "{phone}");
        // Never ready in time at a width.
        let late = smoke_check(&Views(vec![fine(390), SmokeView { width: 1280, ready: false, errors: Vec::new() }]), READY, 2, &Reaching::default()).await.unwrap_err();
        assert!(late.contains("did not call `pill.ready()`") && late.contains("1280px"), "{late}");
        // A width the runner never ran at is not taken as passed.
        assert!(smoke_check(&Views(vec![fine(1280)]), READY, 2, &Reaching::default()).await.unwrap_err().contains("390px"));
        // A bundle that never names `pill.ready()` is refused before any run.
        let never = smoke_check(&Views(vec![fine(390), fine(1280)]), "<main class=\"u-page\"></main>", 2, &Reaching::default()).await.unwrap_err();
        assert!(never.contains("never calls `pill.ready()`"), "{never}");
        // Without a browser: the static check alone, and a runner that
        // cannot start lets it through, saying so.
        assert_eq!(smoke_check(&StaticSmoke, READY, 2, &Reaching::default()).await.unwrap()["smoke"], "static", "never said to have passed a run");
        assert!(smoke_check(&StaticSmoke, "<main></main>", 2, &Reaching::default()).await.is_err());
        assert_eq!(smoke_check(&Broken, READY, 2, &Reaching::default()).await.unwrap()["smoke"], "static");
    }

    #[test]
    fn arguments_are_an_object_of_its_schema_and_bounded() {
        let action = SidebarPageAction {
            name: "prs".into(),
            args_schema: Some(json!({ "type": "object", "properties": { "repo": { "type": "string" } }, "required": ["repo"] })),
            ..Default::default()
        };
        assert_eq!(checked_args(&action, json!({ "repo": "pill" })).unwrap(), json!({ "repo": "pill" }));
        assert!(checked_args(&action, Value::Null).unwrap_err().contains("required"));
        assert!(checked_args(&action, json!({ "repo": 1 })).is_err());
        let none = SidebarPageAction { name: "x".into(), ..Default::default() };
        assert_eq!(checked_args(&none, Value::Null).unwrap(), json!({}));
        // An object, even with no schema to say so.
        for bad in [json!([1]), json!("x"), json!(3)] {
            assert!(checked_args(&none, bad.clone()).unwrap_err().contains("JSON object"), "{bad}");
        }
        assert!(checked_args(&none, json!({ "big": "x".repeat(pill_proto::SIDEBAR_PAGE_ARGS_MOST) })).unwrap_err().contains("64 KiB"));
    }

    #[test]
    fn a_script_or_closure_changed_after_approval_is_refused() {
        let node: NodeId = "nod_01JD0000000000000000000001".parse().unwrap();
        let script = "#!/bin/sh\ncat\n";
        let mut action = SidebarPageAction { name: "echo".into(), script_sha256: pill_proto::sidebar_page_sha256(script.as_bytes()), target_node: Some(node.clone()), ..Default::default() };
        action.closure_sha256 = pill_proto::sidebar_page_closure(&action, script, &node);
        assert!(tampered(&action, script, &node).is_ok());
        // The bytes on the hub's disk changed.
        assert!(tampered(&action, "#!/bin/sh\nrm -rf ~\n", &node).unwrap_err().contains("script no longer matches"));
        // The record's action changed beside its hash (its timeout, its
        // environment, its node), the script as it was.
        for changed in [
            SidebarPageAction { timeout_ms: Some(90_000), ..action.clone() },
            SidebarPageAction { env: [("A".to_owned(), "b".to_owned())].into(), ..action.clone() },
            SidebarPageAction { secret_refs: [("T".to_owned(), "github".to_owned())].into(), ..action.clone() },
        ] {
            assert!(tampered(&changed, script, &node).unwrap_err().contains("closure"), "{changed:?}");
        }
        let elsewhere: NodeId = "nod_01JD0000000000000000000002".parse().unwrap();
        assert!(tampered(&action, script, &elsewhere).is_err(), "another node");
    }

    // ---- the hub's runs, with a stand-in for the node ----

    use crate::clock::ManualClock;
    use pill_proto::{Envelope, Output, SidebarPageDatasetState, SidebarPageUpsert};
    use std::collections::HashSet;
    use std::sync::atomic::AtomicUsize;

    /// A node that answers as a test says, and remembers what it was sent.
    struct FakeLink {
        online: Mutex<HashSet<NodeId>>,
        /// Connected, but on a pill.dev too old to run a page's actions.
        unable: Mutex<HashSet<NodeId>>,
        /// The cloud sandboxes threads have, by thread.
        sandboxes: Mutex<HashMap<pill_proto::ThreadId, NodeId>>,
        answer: Mutex<PageActionResult>,
        sent: Mutex<Vec<PageActionRun>>,
        calls: AtomicUsize,
        /// Held until a test lets the run answer.
        hold: Arc<tokio::sync::Semaphore>,
    }

    impl FakeLink {
        fn new(online: &NodeId) -> Arc<FakeLink> {
            Arc::new(FakeLink {
                online: Mutex::new([online.clone()].into()),
                unable: Mutex::default(),
                sandboxes: Mutex::default(),
                answer: Mutex::new(ok_with("{\"rows\":[1,2]}")),
                sent: Mutex::default(),
                calls: AtomicUsize::new(0),
                hold: Arc::new(tokio::sync::Semaphore::new(1_000)),
            })
        }

        fn answers(&self, answer: PageActionResult) {
            *self.answer.lock().unwrap() = answer;
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    fn ok_with(stdout: &str) -> PageActionResult {
        PageActionResult { id: String::new(), ok: true, exit_code: Some(0), timed_out: false, stdout: stdout.into(), stdout_over: false, stderr_tail: String::new(), error: None, ms: 3, checks: Vec::new(), auth_updates: Vec::new() }
    }

    impl Link for FakeLink {
        fn reach(&self, node: &NodeId) -> Reach {
            if self.unable.lock().unwrap().contains(node) {
                return Reach::Unable("too old".into());
            }
            if self.online.lock().unwrap().contains(node) { Reach::Online } else { Reach::Away }
        }

        fn sandbox(&self, node: &NodeId) -> bool {
            self.sandboxes.lock().unwrap().values().any(|link| link == node)
        }

        fn runs_in(&self, row: &pill_proto::Thread) -> RunsIn {
            RunsIn::of(row, false, false, self.sandboxes.lock().unwrap().get(&row.id).cloned())
        }

        fn run(&self, _node: NodeId, order: PageActionRun, _wait: Duration) -> BoxFut<Result<PageActionResult, String>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.sent.lock().unwrap().push(order);
            let answer = self.answer.lock().unwrap().clone();
            let hold = self.hold.clone();
            Box::pin(async move {
                let _go = hold.acquire().await;
                Ok(answer)
            })
        }
    }

    const SCRIPT: &str = "#!/bin/sh\ncat\n";

    struct Setup {
        record: Record,
        owner: MemberId,
        node: NodeId,
        link: Arc<FakeLink>,
        actions: Arc<Actions>,
        clock: Arc<ManualClock>,
        page: SidebarPageId,
        dir: std::path::PathBuf,
        keys: Arc<Keys>,
        _transcripts: crate::transcripts::Transcripts,
    }

    /// A record with its owner's node, and a page the owner published whose
    /// action `prs` runs there and fills dataset `prs` (approved as it is
    /// published), with `change` made to the action first.
    async fn setup(name: &str, change: impl FnOnce(&mut SidebarPageAction)) -> Setup {
        let dir = crate::nodes::door_tests::scratch(&format!("page-actions-{name}"));
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let keys = Arc::new(Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap());
        let pages = SidebarPages::new(dir.join("sidebar_pages"));
        let clock = Arc::new(ManualClock::at(1_800_000_000_000));
        let link = FakeLink::new(&node);
        let actions = Actions::new(record.clone(), pages.clone(), keys.clone(), clock.clone(), link.clone(), Arc::new(StaticSmoke));
        let mut action = SidebarPageAction { name: "prs".into(), script: Some(SCRIPT.into()), target_node: Some(node.clone()), dataset: Some("prs".into()), ..Default::default() };
        change(&mut action);
        let project: ProjectId = match record.apply(Envelope::new("project", Actor::Member { member: owner.clone() }, Command::ProjectCreate(serde_json::from_value(json!({ "name": "Launch" })).unwrap()))).await.unwrap().output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        let mut up = Command::SidebarPageUpsert(SidebarPageUpsert {
            project: Some(project),
            slug: Some("prs".into()),
            title: Some("Pull requests".into()),
            html: Some(READY.into()),
            actions: Some(vec![action]),
            ..Default::default()
        });
        let member = Actor::Member { member: owner.clone() };
        let staged = crate::sidebar_pages::prepare(&pages, &member, &HashSet::new(), &mut up).unwrap();
        let page = match record.apply(Envelope::new("publish", member, up)).await.unwrap().output {
            Output::SidebarPage { id, .. } => id,
            other => panic!("{other:?}"),
        };
        staged.commit().unwrap();
        Setup { record, owner, node, link, actions, clock, page, dir, keys, _transcripts: transcripts }
    }

    async fn dataset(s: &Setup) -> pill_proto::SidebarPageDataset {
        let page = s.page.clone();
        s.record.read(move |store| store.sidebar_page_dataset_entry(&page, "prs")).await.unwrap().and_then(|e| e.dataset).unwrap_or_default()
    }

    async fn page_row(s: &Setup) -> SidebarPage {
        let page = s.page.clone();
        s.record.read(move |store| store.find::<SidebarPage>(page.as_str())).await.unwrap().unwrap()
    }

    /// A yes to the View's live action `name`, as it is shown now.
    async fn yes_to(s: &Setup, name: &str) -> Command {
        let row = page_row(s).await;
        Command::SidebarPageActionApprove(pill_proto::SidebarPageActionApprove::of(s.page.clone(), row.action(name).expect("a live action")))
    }

    #[tokio::test]
    async fn a_failed_run_never_overwrites_the_last_good_data_and_says_why_in_diagnostics() {
        let s = setup("last-good", |_| {}).await;
        let owner = Asker::Member(s.owner.clone());
        let ran = s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap();
        assert_eq!(ran["state"], "fresh", "{ran}");
        let good = dataset(&s).await.last_good.unwrap();
        // Its arguments went on stdin, as JSON, and nothing else of them.
        assert_eq!(s.link.sent.lock().unwrap()[0].stdin, "{}");
        // It fails: the attempt is noted, the last good stays, and the
        // stderr's tail is kept in the page's diagnostics.
        s.link.answers(PageActionResult { ok: false, exit_code: Some(2), stderr_tail: "Traceback\nKeyError: 'repo'\n".into(), stdout: String::new(), ..ok_with("") });
        let why = s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap_err();
        assert!(why.contains("exited 2"), "{why}");
        let after = dataset(&s).await;
        assert_eq!(after.state, SidebarPageDatasetState::Failed);
        assert_eq!(after.last_good.as_ref(), Some(&good), "the last good data stays");
        assert!(!after.last_attempt.unwrap().ok);
        let page = s.page.clone();
        let diagnostics = s.record.read(move |store| Ok(store.sidebar_page_diagnostics(&Actor::Hub, &page, 0))).await.unwrap().unwrap();
        let error = &diagnostics["errors"][0];
        assert_eq!((error["source"].as_str(), error["action"].as_str()), (Some("action"), Some("prs")), "{diagnostics}");
        assert_eq!(error["console"][1], "KeyError: 'repo'");
        // Not one JSON value: refused, the last good kept.
        s.link.answers(ok_with("not json"));
        assert!(s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap_err().contains("not one JSON value"));
        // Over a mebibyte: refused.
        s.link.answers(PageActionResult { stdout_over: true, ..ok_with("") });
        assert!(s.actions.run(&s.page, "prs", json!({}), owner, &Shown::Unsaid).await.unwrap_err().contains("1 MiB"));
        assert_eq!(dataset(&s).await.last_good.as_ref(), Some(&good));
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// Waits until the flights under way have, in order of size, `askers`
    /// waiting on each, and each was sent to its machine: an asker joins
    /// only after reads of the record, however long those take.
    async fn flown(s: &Setup, askers: &[usize]) {
        let until = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let mut waiting: Vec<usize> = s.actions.state().flights.values().map(|flying| flying.answers.len()).collect();
            waiting.sort_unstable();
            if waiting == askers && s.link.calls() >= askers.len() {
                return;
            }
            assert!(std::time::Instant::now() < until, "askers on each flight: {waiting:?}, not {askers:?}, after {} runs", s.link.calls());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn runs_with_the_same_arguments_share_one_flight() {
        let s = setup("single-flight", |_| {}).await;
        let held = s.link.hold.acquire_many(1_000).await.unwrap();
        let owner = Asker::Member(s.owner.clone());
        let (a, b, c) = (s.actions.clone(), s.actions.clone(), s.actions.clone());
        let (p1, p2, p3) = (s.page.clone(), s.page.clone(), s.page.clone());
        let (o1, o2, o3) = (owner.clone(), owner.clone(), owner.clone());
        let first = tokio::spawn(async move { a.run(&p1, "prs", json!({ "repo": "pill", "n": 1 }), o1, &Shown::Unsaid).await });
        flown(&s, &[1]).await;
        // The same arguments, written in another order: the same flight.
        let second = tokio::spawn(async move { b.run(&p2, "prs", json!({ "n": 1, "repo": "pill" }), o2, &Shown::Unsaid).await });
        // Other arguments: a flight of their own.
        let third = tokio::spawn(async move { c.run(&p3, "prs", json!({ "repo": "other" }), o3, &Shown::Unsaid).await });
        flown(&s, &[1, 2]).await;
        assert_eq!(s.link.calls(), 2, "one run for the two alike, one for the other");
        assert_eq!(s.actions.pending().0, 2);
        drop(held);
        let (one, two) = (first.await.unwrap().unwrap(), second.await.unwrap().unwrap());
        assert_eq!(one, two, "both told what the one run came to");
        third.await.unwrap().unwrap();
        assert_eq!(s.link.calls(), 2, "and none since");
        assert_eq!(s.actions.pending(), (0, 0));
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_refresh_for_a_node_that_is_away_waits_and_goes_when_it_is_back() {
        let s = setup("offline", |_| {}).await;
        let owner = Asker::Member(s.owner.clone());
        s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap();
        let good = dataset(&s).await.last_good.unwrap();
        s.link.online.lock().unwrap().clear();
        let waiting = s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap();
        assert_eq!(waiting["state"], "waiting");
        assert_eq!(waiting["waiting"], "Will refresh when Studio is back");
        // Asked again while it waits: one refresh waits, not two.
        s.actions.run(&s.page, "prs", json!({}), owner, &Shown::Unsaid).await.unwrap();
        assert_eq!(s.actions.pending(), (0, 1));
        let meanwhile = dataset(&s).await;
        assert_eq!(meanwhile.waiting.as_deref(), Some("Will refresh when Studio is back"));
        assert_eq!(meanwhile.last_good.as_ref(), Some(&good), "the last good is served meanwhile");
        assert_eq!(s.link.calls(), 1);
        // Back: it goes on its own.
        s.link.answers(ok_with("{\"rows\":[3]}"));
        s.link.online.lock().unwrap().insert(s.node.clone());
        s.actions.node_up(s.node.clone());
        // Its dataset is put before its flight is let go of.
        until_with(|| async { (dataset(&s).await.last_good, s.actions.pending()) }, |(last_good, pending)| last_good.as_ref() != Some(&good) && *pending == (0, 0)).await;
        let after = dataset(&s).await;
        assert_ne!(after.last_good.as_ref(), Some(&good), "refreshed once its node was back");
        assert_eq!((after.waiting, after.state), (None, SidebarPageDatasetState::Fresh));
        assert_eq!(s.actions.pending(), (0, 0));
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// Republishes `prs` as someone who does not speak for the node's owner
    /// (another member's thread, here the hub): its closure is new, so it is
    /// not approved by that publish.
    async fn republish_as_another(s: &Setup, change: impl FnOnce(&mut SidebarPageAction)) -> String {
        republish_as(s, Actor::Hub, change).await
    }

    /// Republishes `prs`, changed, as `by`: the owner's publish approves its
    /// new closure, another's does not.
    async fn republish_as(s: &Setup, by: Actor, change: impl FnOnce(&mut SidebarPageAction)) -> String {
        let row = page_row(s).await;
        let mut action = row.action("prs").unwrap().clone();
        change(&mut action);
        action.closure_sha256 = pill_proto::sidebar_page_closure(&action, SCRIPT, &s.node);
        let closure = action.closure_sha256.clone();
        s.record
            .apply(Envelope::new(format!("republish-{}", uuid_like()), by, Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(s.page.clone()), actions: Some(vec![action]), ..Default::default() })))
            .await
            .unwrap();
        closure
    }

    /// Whether the live `prs` was approved, as it is.
    async fn approved_now(s: &Setup) -> bool {
        let row = page_row(s).await;
        row.approves(row.action("prs").unwrap())
    }

    /// A script approved to run by hand never runs on a schedule put on it
    /// since: not on a tick, nor asked for by anyone, nor checked on its
    /// machine; a refresh of it left waiting is called off as the hub
    /// starts. Once its owner approves the schedule it goes, and a shorter
    /// one is asked again.
    #[tokio::test]
    async fn a_script_approved_by_hand_never_runs_on_a_schedule_nobody_approved() {
        let s = setup("schedule-consent", |_| {}).await;
        let by_hand = page_row(&s).await.action("prs").unwrap().closure_sha256.clone();
        assert!(approved_now(&s).await, "the premise");
        let approve = |n: &'static str| {
            let s = &s;
            async move { Envelope::new(format!("yes-{n}"), Actor::Member { member: s.owner.clone() }, yes_to(s, "prs").await) }
        };
        let quiet = || async {
            s.actions.tick().await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            s.link.calls()
        };
        // A tick sends it, and it lands: its `nth` run, however long that takes.
        let ran = |nth: usize| {
            let s = &s;
            async move {
                s.actions.tick().await;
                let until = std::time::Instant::now() + Duration::from_secs(30);
                while (s.link.calls(), s.actions.pending()) != (nth, (0, 0)) {
                    assert!(std::time::Instant::now() < until, "{} runs, not {nth}, with {:?} pending", s.link.calls(), s.actions.pending());
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
        };
        assert_eq!(republish_as_another(&s, |a| a.schedule_ms = Some(600_000)).await, by_hand, "the same closure");
        assert_eq!(quiet().await, 0, "a tick ran a schedule nobody approved");
        for asker in [Asker::Member(s.owner.clone()), Asker::Schedule] {
            let why = s.actions.run(&s.page, "prs", json!({}), asker, &Shown::Unsaid).await.unwrap_err();
            assert!(why.contains("not approved"), "{why}");
        }
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let report = s.actions.preflight(&page_row(&s).await, None, &|a| pages.script(&a.script_sha256), &|_| false).await;
        assert!(report.to_string().contains("pending"), "{report}");
        // Left waiting for its machine by a hub that stopped.
        let mark = SidebarPageRefreshMark { page: s.page.clone(), name: "prs".into(), waiting: Some("Will refresh when Studio is back".into()), waiting_for: Some(SidebarPageWaitingFor { node: s.node.clone(), closure_sha256: by_hand.clone(), asked: vec![SidebarPageAsked { member: Some(s.owner.clone()), ..Default::default() }] }), over: false, failed: None, ran: None };
        s.record.hub("left-waiting", Command::HubSidebarPageRefresh(mark)).await.unwrap();
        s.actions.resume().await;
        assert_eq!((s.actions.pending(), dataset(&s).await.waiting), ((0, 0), None));
        assert_eq!(s.link.calls(), 0, "nothing reached the machine");

        s.record.apply(approve("ten-minutes").await).await.unwrap();
        ran(1).await; // On the schedule he approved.
        // Shorter than he said: not run, though its time comes.
        assert_eq!(republish_as_another(&s, |a| a.schedule_ms = Some(60_000)).await, by_hand);
        s.clock.advance(700_000);
        assert_eq!(quiet().await, 1, "a tick ran a shorter schedule than was approved");
        s.record.apply(approve("one-minute").await).await.unwrap();
        ran(2).await;
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// Where a thread runs: in a sandbox it helps in, whatever its row
    /// names; in its own while it lives on no machine; never in the one it
    /// left asleep once it moved onto a machine; and in one with no link to
    /// name while that is being let go.
    #[tokio::test]
    async fn where_a_thread_runs_is_its_link_or_its_node_never_both() {
        let s = setup("runs-in", |_| {}).await;
        let member = Actor::Member { member: s.owner.clone() };
        let project = page_row(&s).await.project.expect("a project's view");
        let thread = thread_made(&s, "builder", member, json!({ "title": "Builder", "project": project })).await;
        let bare = s.record.read(move |store| store.find::<pill_proto::Thread>(thread.as_str())).await.unwrap().unwrap();
        let link: NodeId = pill_proto::IdGen::new().id(7);
        let on = |node: Option<&NodeId>, turn_in_sandbox: bool| pill_proto::Thread { node: node.cloned(), turn_in_sandbox, ..bare.clone() };
        let (nowhere, mac) = (on(None, false), on(Some(&s.node), false));
        let boxed = RunsIn { sandbox: true, link: Some(link.clone()) };
        let going = RunsIn { sandbox: true, link: None };
        assert_eq!(RunsIn::of(&nowhere, false, false, None), RunsIn::default());
        assert_eq!(RunsIn::of(&nowhere, false, true, Some(link.clone())), boxed, "its own");
        assert_eq!(RunsIn::of(&nowhere, false, true, None), going, "its own, let go");
        assert_eq!(RunsIn::of(&on(None, true), false, false, None), going, "its turn placed in one, not yet linked");
        assert_eq!(RunsIn::of(&mac, false, true, Some(link.clone())), RunsIn::default(), "moved onto a machine, its sandbox asleep");
        assert_eq!(RunsIn::of(&mac, true, false, Some(link)), boxed, "helping in another's, its row naming a machine");
        assert_eq!(RunsIn::of(&mac, true, false, None), going, "helping in one let go: on no machine still");
        assert_eq!(RunsIn::of(&mac, true, true, Some(boxed.link.clone().unwrap())), boxed, "its own is what runs it, its row naming a machine still");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// A turn of `thread` runs on the setup's node: its row then.
    async fn runs_on_node(s: &Setup, thread: &pill_proto::ThreadId) -> pill_proto::Thread {
        let id = thread.clone();
        let row = move |store: &pill_record::SqliteStore| Ok(store.find::<pill_proto::Thread>(id.as_str())?.expect("the thread"));
        s.record.hub(format!("wanted-{thread}"), Command::HubTurnWanted(pill_proto::command::TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).await.unwrap();
        let turn = s.record.read(row.clone()).await.unwrap().turn.expect("a turn");
        let started = pill_proto::command::TurnStart { thread: thread.clone(), turn, node: Some(s.node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false };
        s.record.hub(format!("started-{thread}"), Command::HubTurnStarted(started)).await.unwrap();
        s.record.read(row).await.unwrap()
    }

    /// A thread moved from its cloud sandbox onto a machine, its sandbox kept
    /// asleep: an action it names no machine for is that machine's, and
    /// approved as it is published; the record is told it runs in no
    /// sandbox.
    #[tokio::test]
    async fn a_thread_moved_onto_a_machine_publishes_there() {
        let s = setup("moved-thread", |_| {}).await;
        let member = Actor::Member { member: s.owner.clone() };
        let project = page_row(&s).await.project.expect("a project's view");
        let thread = thread_made(&s, "builder", member, json!({ "title": "Builder", "project": project })).await;
        let now = runs_on_node(&s, &thread).await;
        assert_eq!(now.node.as_ref(), Some(&s.node), "the premise: on the machine");
        let asleep: NodeId = pill_proto::IdGen::new().id(7);
        let runs = RunsIn::of(&now, false, true, Some(asleep));
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let action = SidebarPageAction { name: "prs".into(), script: Some("#!/bin/sh\necho 1\n".into()), dataset: Some("prs".into()), ..Default::default() };
        let mut up = Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(s.page.clone()), actions: Some(vec![action]), ..Default::default() });
        let by = Actor::Thread { thread };
        crate::sidebar_pages::stage(&s.record, &pages, &by, &mut up, runs).await.unwrap();
        assert!(matches!(&up, Command::SidebarPageUpsert(up) if !up.from_sandbox));
        s.record.apply(Envelope::new("moved", by, up)).await.unwrap();
        assert_eq!(page_row(&s).await.action("prs").unwrap().target_node.as_ref(), Some(&s.node), "published to the sandbox it left");
        assert!(approved_now(&s).await, "where it runs, nobody asked");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn running_a_view_approves_nothing_and_only_the_nodes_owner_approves_explicitly() {
        let s = setup("guard", |_| {}).await;
        // Approved as the owner published it.
        let row = page_row(&s).await;
        assert!(row.approves(row.action("prs").unwrap()));
        // Another's publish aimed at the owner's node: not approved.
        republish_as_another(&s, |a| a.timeout_ms = Some(31_000)).await;
        assert!(!approved_now(&s).await);
        // The owner opening the view, its script running the action (as the
        // bridge's `sidebar_page.action_run` read does, as them): refused,
        // nothing sent to the machine, and nothing approved by running it.
        let other: MemberId = "mem_01JD00000000000000000000BE".parse().unwrap();
        for asker in [Asker::Member(s.owner.clone()), Asker::Member(other), Asker::Schedule] {
            let refused = s.actions.run(&s.page, "prs", json!({}), asker.clone(), &Shown::Unsaid).await.unwrap_err();
            assert!(refused.contains("not approved") && refused.contains("Studio"), "{asker:?}: {refused}");
        }
        assert_eq!(s.link.calls(), 0, "nothing reached the machine");
        let after = page_row(&s).await;
        assert!(!approved_now(&s).await, "running approved nothing");
        assert_eq!(after.approved.len(), row.approved.len());
        // The owner's explicit approval: then it runs.
        let approve = yes_to(&s, "prs").await;
        s.record.apply(Envelope::new("approve", Actor::Member { member: s.owner.clone() }, approve)).await.unwrap();
        s.actions.run(&s.page, "prs", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap();
        assert_eq!(s.link.calls(), 1);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_closure_the_record_names_that_no_longer_hashes_never_runs() {
        let s = setup("tamper-record", |_| {}).await;
        // A closure in the record changed beside its script and fields, then
        // approved by the owner: still refused before anything is sent.
        let row = page_row(&s).await;
        let forged = SidebarPageAction { closure_sha256: format!("sha256:{}", "e".repeat(64)), ..row.action("prs").unwrap().clone() };
        s.record
            .apply(Envelope::new("forge", Actor::Hub, Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(s.page.clone()), actions: Some(vec![forged]), ..Default::default() })))
            .await
            .unwrap();
        let approve = yes_to(&s, "prs").await;
        s.record.apply(Envelope::new("approve", Actor::Member { member: s.owner.clone() }, approve)).await.unwrap();
        let tampered = s.actions.run(&s.page, "prs", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap_err();
        assert!(tampered.contains("closure no longer matches"), "{tampered}");
        assert_eq!(s.link.calls(), 0);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_leader_that_goes_away_mid_flight_never_wedges_its_key() {
        let s = setup("leader-gone", |_| {}).await;
        let held = s.link.hold.clone().acquire_many_owned(1_000).await.unwrap();
        let (actions, page, owner) = (s.actions.clone(), s.page.clone(), s.owner.clone());
        let leader = tokio::spawn(async move { actions.run(&page, "prs", json!({}), Asker::Member(owner), &Shown::Unsaid).await });
        until_with(|| async { s.link.calls() }, |calls| *calls == 1).await;
        // The asker's line closes: its task is aborted mid-flight.
        leader.abort();
        assert!(leader.await.unwrap_err().is_cancelled());
        drop(held);
        // The flight still lands and lets its key go.
        until_with(|| async { s.actions.pending() }, |pending| *pending == (0, 0)).await;
        assert_eq!(s.actions.pending(), (0, 0), "the key is let go");
        // The same key runs again.
        s.actions.run(&s.page, "prs", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap();
        assert_eq!(s.link.calls(), 2);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_preflight_for_a_closure_not_approved_sends_nothing_to_its_machine() {
        let s = setup("preflight-pending", |_| {}).await;
        republish_as_another(&s, |a| a.timeout_ms = Some(31_000)).await;
        let row = page_row(&s).await;
        assert!(!approved_now(&s).await);
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        // Standing on its own (`sidebar_page_action_preflight`).
        let report = s.actions.preflight(&row, None, &|a| pages.script(&a.script_sha256), &|_| false).await;
        assert!(report.to_string().contains("pending"), "{report}");
        assert_eq!(s.link.calls(), 0, "nothing sent to the machine");
        // At publish, by someone who does not speak for the machine's owner:
        // the same, and the publish goes on.
        let mut up = Command::SidebarPageUpsert(SidebarPageUpsert {
            page: Some(s.page.clone()),
            actions: Some(vec![SidebarPageAction { name: "other".into(), script: Some("#!/bin/sh\necho '{}'\n".into()), target_node: Some(s.node.clone()), ..Default::default() }]),
            ..Default::default()
        });
        let staged = crate::sidebar_pages::prepare(&pages, &Actor::Hub, &HashSet::new(), &mut up).unwrap();
        before_publish(Some(&s.actions), &s.record, &Actor::Hub, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap();
        assert_eq!(s.link.calls(), 0, "a publish's preflight reached no machine for a closure not approved");
        // The machine's owner publishing for their own machine: reached.
        let member = Actor::Member { member: s.owner.clone() };
        before_publish(Some(&s.actions), &s.record, &member, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap();
        assert_eq!(s.link.calls(), 1);
        assert!(s.link.sent.lock().unwrap()[0].preflight);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    struct Refuses;

    impl SmokeCheck for Refuses {
        fn views(&self, _html: String, _kit: u32, widths: Vec<u32>, _work: Reaching) -> BoxFut<Result<Vec<SmokeView>, String>> {
            Box::pin(async move { Ok(widths.into_iter().map(|width| SmokeView { width, ready: true, errors: vec!["ReferenceError: x".into()] }).collect()) })
        }
    }

    #[tokio::test]
    async fn a_smoke_check_that_fails_refuses_the_publish_before_the_record_sees_it() {
        let s = setup("smoke", |_| {}).await;
        let keys = Arc::new(Keys::open(&s.dir.join("keys.db"), &s.dir.join("local.key")).unwrap());
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let refusing = Actions::new(s.record.clone(), pages.clone(), keys, s.clock.clone(), s.link.clone(), Arc::new(Refuses));
        let mut up = Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(s.page.clone()), html: Some(READY.replace("pill.ready();", "pill.ready(); window.x = 1;")), ..Default::default() });
        let member = Actor::Member { member: s.owner.clone() };
        let staged = crate::sidebar_pages::prepare(&pages, &member, &HashSet::new(), &mut up).unwrap();
        let why = before_publish(Some(&refusing), &s.record, &member, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap_err();
        assert!(why.to_string().contains("ReferenceError"), "{why}");
        // Refused before `apply`: the live version is as it was.
        assert_eq!(page_row(&s).await.version, 1);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// A page that ran is told apart from one nothing could run, which is
    /// published all the same; one with no new bundle was not checked at all.
    #[tokio::test]
    async fn a_publish_says_whether_its_page_was_run_or_only_read() {
        let s = setup("smoke-said", |_| {}).await;
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let member = Actor::Member { member: s.owner.clone() };
        let runners: [(&str, Arc<dyn SmokeCheck>, StockViewChecked); 3] =
            [("runs", Arc::new(Views(vec![fine(390), fine(1280)])), StockViewChecked::Ran), ("cannot run", Arc::new(Broken), StockViewChecked::Static), ("has none", Arc::new(StaticSmoke), StockViewChecked::Static)];
        for (name, runner, said) in runners {
            let keys = Arc::new(Keys::open(&s.dir.join("keys.db"), &s.dir.join("local.key")).unwrap());
            let actions = Actions::new(s.record.clone(), pages.clone(), keys, s.clock.clone(), s.link.clone(), runner);
            for (html, said) in [(Some(READY.to_owned()), Some(said)), (None, None)] {
                let mut up = Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(s.page.clone()), html, title: Some("Open PRs".into()), ..Default::default() });
                let staged = crate::sidebar_pages::prepare(&pages, &member, &HashSet::new(), &mut up).unwrap();
                assert_eq!(before_publish(Some(&actions), &s.record, &member, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap(), said, "{name}");
            }
        }
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// Notes the work each bundle is checked for.
    #[derive(Default)]
    struct Notes(Arc<Mutex<Vec<Reaching>>>);

    impl SmokeCheck for Notes {
        fn views(&self, _html: String, _kit: u32, widths: Vec<u32>, work: Reaching) -> BoxFut<Result<Vec<SmokeView>, String>> {
            self.0.lock().unwrap().push(work);
            Box::pin(async move { Ok(widths.into_iter().map(fine).collect()) })
        }
    }

    /// A bundle is checked as the work of the project it lands in, read
    /// before anything of it runs, and of the thread that wrote it; one that
    /// lands nowhere is never handed to what runs pages at all.
    #[tokio::test]
    async fn a_bundle_is_smoke_checked_as_its_projects_work() {
        let s = setup("smoke-work", |_| {}).await;
        let member = Actor::Member { member: s.owner.clone() };
        let made = async |key: &str, name: &str, args: Value| -> String {
            let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            match s.record.apply(Envelope::new(key, member.clone(), command)).await.unwrap().output {
                Output::Created { row } => row.id,
                _ => String::new(),
            }
        };
        let vault: ProjectId = made("vault", "project.create", json!({ "name": "Client A" })).await.parse().unwrap();
        let wall = made("wall", "compartment.create", json!({ "name": "Clients", "sealed": true })).await;
        made("seal", "project.set_compartment", json!({ "project": vault, "compartment": wall })).await;
        let inside = Actor::Thread { thread: made("inside", "thread.create", json!({ "project": vault, "title": "Inside" })).await.parse().unwrap() };
        let open = Actor::Thread { thread: made("open", "thread.create", json!({ "project": page_row(&s).await.project, "title": "Open" })).await.parse().unwrap() };
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let notes = Notes::default();
        let seen = notes.0.clone();
        let actions = Actions::new(s.record.clone(), pages.clone(), s.keys.clone(), s.clock.clone(), s.link.clone(), Arc::new(notes));
        // No action in it: where it lands is read all the same.
        let publish = async |actor: &Actor| {
            let mut up = Command::SidebarPageUpsert(SidebarPageUpsert { project: Some(vault.clone()), slug: Some("books".into()), title: Some("Books".into()), html: Some(READY.into()), ..Default::default() });
            let staged = crate::sidebar_pages::prepare(&pages, actor, &HashSet::new(), &mut up).unwrap();
            before_publish(Some(&actions), &s.record, actor, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap();
            seen.lock().unwrap().drain(..).collect::<Vec<_>>()
        };
        for (who, sides) in [(&member, 2), (&inside, 4)] {
            let checked = publish(who).await;
            assert_eq!(checked.len(), 1, "{who:?}");
            assert_eq!(checked[0].sides().count(), sides, "{who:?}: {checked:?}");
            assert!(checked[0].sides().all(|side| side.sealed && side.project.as_ref() == Some(&vault)), "{who:?}: {checked:?}");
        }
        // A thread outside the wall: the record's to refuse, run nowhere.
        assert!(publish(&open).await.is_empty(), "a page that lands nowhere was handed to a sandbox's check");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_refresh_waiting_at_a_restart_waits_again_and_one_for_a_revoked_machine_is_let_go() {
        let s = setup("restart", |_| {}).await;
        let owner = Asker::Member(s.owner.clone());
        s.link.online.lock().unwrap().clear();
        assert_eq!(s.actions.run(&s.page, "prs", json!({}), owner, &Shown::Unsaid).await.unwrap()["state"], "waiting");
        // The hub restarts: a new runner, the queue gone, the mark kept.
        let keys = Arc::new(Keys::open(&s.dir.join("keys.db"), &s.dir.join("local.key")).unwrap());
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let again = Actions::new(s.record.clone(), pages, keys, s.clock.clone(), s.link.clone(), Arc::new(StaticSmoke));
        assert_eq!(again.pending(), (0, 0));
        again.resume().await;
        assert_eq!(again.pending(), (0, 1), "it waits again");
        // Its machine is revoked: the tick lets it go and clears the mark.
        crate::nodes::door_tests::revoke(&s.record, &s.owner, &s.node).await;
        again.tick().await;
        assert_eq!(again.pending(), (0, 0));
        assert_eq!(dataset(&s).await.waiting, None, "the mark is cleared");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_script_changed_on_the_hubs_disk_never_runs() {
        let s = setup("tamper-disk", |_| {}).await;
        let row = page_row(&s).await;
        let blob = row.action("prs").unwrap().script_sha256.clone();
        std::fs::write(s.dir.join("sidebar_pages").join("scripts").join(&blob["sha256:".len()..]), "#!/bin/sh\nrm -rf ~\n").unwrap();
        let why = s.actions.run(&s.page, "prs", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap_err();
        assert!(why.contains("no longer matches its hash"), "{why}");
        assert_eq!(s.link.calls(), 0);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn arguments_are_checked_against_the_schema_before_anything_is_sent() {
        let s = setup("schema", |a| a.args_schema = Some(json!({ "type": "object", "required": ["repo"], "properties": { "repo": { "type": "string" } } }))).await;
        let owner = Asker::Member(s.owner.clone());
        assert!(s.actions.run(&s.page, "prs", json!({ "repo": 1 }), owner.clone(), &Shown::Unsaid).await.unwrap_err().contains("repo"));
        assert!(s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap_err().contains("required"));
        assert_eq!(s.link.calls(), 0);
        s.actions.run(&s.page, "prs", json!({ "repo": "pill" }), owner, &Shown::Unsaid).await.unwrap();
        assert_eq!(s.link.sent.lock().unwrap()[0].stdin, r#"{"repo":"pill"}"#);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_scheduled_action_keeps_its_dataset_warm_on_the_tick() {
        let s = setup("schedule", |a| a.schedule_ms = Some(60_000)).await;
        s.actions.tick().await;
        until_with(|| async { (s.link.calls(), dataset(&s).await.state) }, |seen| *seen == (1, SidebarPageDatasetState::Fresh)).await;
        assert_eq!(s.link.calls(), 1, "its first refresh");
        // Not again before its time.
        s.actions.tick().await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(s.link.calls(), 1);
        // Its time came.
        s.clock.advance(61_000);
        s.actions.tick().await;
        until_with(|| async { s.link.calls() }, |calls| *calls == 2).await;
        assert_eq!(s.link.calls(), 2);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn secrets_go_to_the_node_by_name_and_never_into_what_is_kept() {
        let s = setup("secrets", |a| a.secret_refs = [("GH".to_owned(), "github".to_owned())].into()).await;
        let keys = Keys::open(&s.dir.join("keys.db"), &s.dir.join("local.key")).unwrap();
        let owner = Asker::Member(s.owner.clone());
        // Not kept: refused, naming it, its value never said.
        let why = s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap_err();
        assert!(why.contains("`github`"), "{why}");
        assert_eq!(s.link.calls(), 0);
        keys.put_secret("github", "ghp_value_never_kept", 1).unwrap();
        s.actions.run(&s.page, "prs", json!({}), owner, &Shown::Unsaid).await.unwrap();
        let sent = s.link.sent.lock().unwrap()[0].clone();
        assert_eq!(sent.secrets.get("GH").map(String::as_str), Some("ghp_value_never_kept"));
        assert!(!format!("{sent:?}").contains("ghp_value_never_kept"), "a run's Debug never shows a secret");
        // Nothing the record keeps holds it.
        let page = s.page.clone();
        let rows = s.record.read(move |store| Ok((store.find::<SidebarPage>(page.as_str())?, store.sidebar_page_dataset_entry(&page, "prs")?))).await.unwrap();
        assert!(!format!("{rows:?}").contains("ghp_value_never_kept"));
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    fn signed(a: &mut SidebarPageAction) {
        a.dataset = None;
        a.auth_refs = [("GH".to_owned(), "github".to_owned())].into();
    }

    fn bearer_auth(value: &str) -> pill_proto::PageAuthBundle {
        pill_proto::PageAuthBundle { kind: pill_proto::PageAuthKind::Bearer, secret: Some(value.into()), account_label: Some("octo@example.com".into()), ..Default::default() }
    }

    async fn diagnostics_errors(s: &Setup) -> usize {
        let page = s.page.clone();
        let diagnostics = s.record.read(move |store| Ok(store.sidebar_page_diagnostics(&Actor::Hub, &page, 0))).await.unwrap().unwrap();
        diagnostics["errors"].as_array().map_or(0, Vec::len)
    }

    /// Every byte the hub's record keeps, its events and diagnostics included.
    fn record_bytes(dir: &std::path::Path) -> Vec<u8> {
        let mut bytes = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("record") {
                bytes.extend(std::fs::read(entry.path()).unwrap_or_default());
            }
        }
        bytes
    }

    #[tokio::test]
    async fn a_members_sign_in_goes_to_their_own_run_alone_and_nothing_of_it_is_kept_in_the_record() {
        let s = setup("auth-own", signed).await;
        let owner = Asker::Member(s.owner.clone());
        let page_key = PageAuthScope::Page.key(Some(&s.page)).unwrap();
        // Not connected: refused, naming the provider, nothing sent and
        // nothing written to the View's shared diagnostics.
        let why = s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap_err();
        assert!(why.starts_with("auth_required") && why.contains("`github`") && why.contains("this View only"), "{why}");
        assert_eq!(s.link.calls(), 0);
        // Another member's sign-in is never this member's.
        let bea: MemberId = "mem_01JD00000000000000000000BE".parse().unwrap();
        s.keys.page_auth_put(&bea, &page_key, "github", &bearer_auth("bea_token_never_shared"), 1).unwrap();
        assert!(s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap_err().starts_with("auth_required"));
        // A schedule's run is never given one.
        assert!(s.actions.run(&s.page, "prs", json!({}), Asker::Schedule, &Shown::Unsaid).await.unwrap_err().contains("only for the member viewing"));
        assert_eq!(s.link.calls(), 0);
        let secret = "own_token_value_8a7b6c";
        s.keys.page_auth_put(&s.owner, &page_key, "github", &bearer_auth(secret), 2).unwrap();
        let ran = s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap();
        assert_eq!((ran["state"].as_str(), &ran["data"]), (Some("ran"), &json!({ "rows": [1, 2] })), "{ran}");
        let sent = s.link.sent.lock().unwrap()[0].clone();
        assert_eq!(sent.auth_refs, [("GH".to_owned(), "github".to_owned())].into());
        assert_eq!(sent.auth_inputs.len(), 1);
        let given = &sent.auth_inputs[0];
        assert_eq!((given.env.as_str(), given.provider.as_str(), given.scope, given.version), ("GH", "github", PageAuthScope::Page, 1));
        assert_eq!(given.bundle.secret.as_deref(), Some(secret));
        assert!(!format!("{sent:?}").contains(secret), "a run's Debug never shows a sign-in");
        assert!(!format!("{sent:?}").contains("bea_token_never_shared"));
        // It fails: why goes back to the member alone, never into the
        // View's diagnostics (stderr included).
        s.link.answers(PageActionResult { ok: false, exit_code: Some(1), stderr_tail: "401 for octo@example.com\n".into(), stdout: String::new(), ..ok_with("") });
        assert!(s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap_err().contains("exited 1"));
        assert_eq!(diagnostics_errors(&s).await, 0, "a signed run keeps nothing of its failures in shared diagnostics");
        // Nothing of either member's sign-in is in the record, its events or diagnostics.
        let bytes = record_bytes(&s.dir);
        assert!(!bytes.is_empty());
        for value in [secret, "bea_token_never_shared"] {
            assert!(!bytes.windows(value.len()).any(|w| w == value.as_bytes()), "{value} is in the record");
        }
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_renewed_sign_in_is_kept_only_over_the_version_the_run_was_given() {
        let s = setup("auth-cas", signed).await;
        let owner = Asker::Member(s.owner.clone());
        let page_key = PageAuthScope::Page.key(Some(&s.page)).unwrap();
        s.keys.page_auth_put(&s.owner, &page_key, "github", &bearer_auth("v1"), 1).unwrap();
        let update = |expected: u64, bundle: pill_proto::PageAuthBundle| PageActionAuthUpdate { env: "GH".into(), provider: "github".into(), scope: PageAuthScope::Page, expected_version: expected, bundle };
        s.link.answers(PageActionResult { auth_updates: vec![update(1, pill_proto::PageAuthBundle { account_label: None, ..bearer_auth("v2") })], ..ok_with("{}") });
        s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap();
        let (kept, version) = s.keys.page_auth_get(&s.owner, &page_key, "github").unwrap().unwrap();
        assert_eq!((kept.secret.as_deref(), version), (Some("v2"), 2));
        assert_eq!(kept.account_label.as_deref(), Some("octo@example.com"), "a write-back with no label keeps the member's");
        // A stale write-back (over version 1, after the member reconnected),
        // one of another kind, provider or name, changes nothing.
        s.keys.page_auth_put(&s.owner, &page_key, "github", &bearer_auth("reconnected"), 3).unwrap();
        let oauth = pill_proto::PageAuthBundle { kind: pill_proto::PageAuthKind::OAuth, access_token: Some("x".into()), ..Default::default() };
        let stale = vec![
            update(2, bearer_auth("stale")),
            update(3, oauth),
            PageActionAuthUpdate { provider: "linear".into(), ..update(3, bearer_auth("other provider")) },
            PageActionAuthUpdate { env: "OTHER".into(), ..update(3, bearer_auth("not given")) },
        ];
        // The run was given version 3: a write-back over 2 is refused.
        s.link.answers(PageActionResult { auth_updates: stale, ..ok_with("{}") });
        s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap();
        assert_eq!(s.keys.page_auth_get(&s.owner, &page_key, "github").unwrap().unwrap(), (bearer_auth("reconnected"), 3));
        // Expired and not renewable: refused before it is sent.
        let calls = s.link.calls();
        s.keys.page_auth_put(&s.owner, &page_key, "github", &pill_proto::PageAuthBundle { expires_at: Some(1), ..bearer_auth("old") }, 4).unwrap();
        assert!(s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap_err().starts_with("auth_expired"));
        assert_eq!(s.link.calls(), calls);
        // An `oauth` one with a refresh token goes, for the run to renew.
        let renewable = pill_proto::PageAuthBundle { kind: pill_proto::PageAuthKind::OAuth, access_token: Some("at".into()), refresh_token: Some("rt".into()), expires_at: Some(1), ..Default::default() };
        s.keys.page_auth_put(&s.owner, &page_key, "github", &renewable, 5).unwrap();
        s.link.answers(ok_with("{}"));
        assert!(s.actions.run(&s.page, "prs", json!({}), owner, &Shown::Unsaid).await.is_ok());
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// Makes `member` a second owner of the workspace, and the setup's node
    /// one paired before `paired_by` was kept (so every owner's): written
    /// into the record's file as no command of today makes it.
    async fn co_owner(s: &Setup, member: &MemberId) {
        let conn = rusqlite::Connection::open(s.dir.join("record.db")).unwrap();
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        let (body, rev, created): (String, i64, i64) = conn.query_row("SELECT body, rev, created_rev FROM r_member WHERE id = ?1", [s.owner.as_str()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
        let mut row: Value = serde_json::from_str(&body).unwrap();
        row["id"] = json!(member);
        row["name"] = json!("Bea");
        conn.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, ?2, ?3, 0, ?4, 0)", rusqlite::params![member.as_str(), rev, created, row.to_string()]).unwrap();
        conn.execute("UPDATE r_node SET body = json_set(body, '$.paired_by', json('null')) WHERE id = ?1", [s.node.as_str()]).unwrap();
        let (node, of) = (s.node.clone(), member.clone());
        let owners = s.record.read(move |store| store.node_owners(&node)).await.unwrap();
        assert!(owners.contains(&s.owner) && owners.contains(&of), "{owners:?}");
    }

    /// A run given a member's sign-in may renew it, and its refresh token is
    /// good once: none goes to a machine while a move copies the hub, nor once
    /// it has moved, nor while its vault takes no write; and what one renewed
    /// as the move began is not written over what is copied. A run given none
    /// goes on.
    #[tokio::test]
    async fn a_signed_run_never_goes_while_a_move_copies_the_hub() {
        let s = setup("auth-moving", signed).await;
        s.keys.moves_with(&s.record);
        let owner = Asker::Member(s.owner.clone());
        let page_key = PageAuthScope::Page.key(Some(&s.page)).unwrap();
        s.keys.page_auth_put(&s.owner, &page_key, "github", &bearer_auth("v1"), 1).unwrap();
        let run = || s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid);

        s.record.freeze(true).await;
        let why = run().await.unwrap_err();
        assert!(why.contains("being copied for its move"), "{why}");
        s.record.freeze(false).await;
        s.keys.closed_for_copy().await;
        assert_eq!(run().await.unwrap_err(), crate::record::UNSETTLED);
        s.keys.opened_after_copy();
        assert_eq!(s.link.calls(), 0, "nothing reached the machine");

        // Overtaken as the machine runs it.
        let renewed = PageActionAuthUpdate { env: "GH".into(), provider: "github".into(), scope: PageAuthScope::Page, expected_version: 1, bundle: bearer_auth("v2") };
        s.link.answers(PageActionResult { auth_updates: vec![renewed], ..ok_with("{}") });
        let kept = || s.keys.page_auth_get(&s.owner, &page_key, "github").unwrap().unwrap();
        let held = s.link.hold.acquire_many(1_000).await.unwrap();
        let running = tokio::spawn({
            let (actions, page, owner) = (s.actions.clone(), s.page.clone(), owner.clone());
            async move { actions.run(&page, "prs", json!({}), owner, &Shown::Unsaid).await }
        });
        until_with(|| async { s.link.calls() }, |calls| *calls == 1).await;
        assert_eq!(s.link.calls(), 1, "the premise: it went before the move");
        s.record.freeze(true).await;
        drop(held);
        running.await.unwrap().expect("its answer is the member's all the same");
        assert_eq!(kept(), (bearer_auth("v1"), 1), "nothing written");
        s.record.freeze(false).await;
        run().await.expect("the copy called off");
        assert_eq!(kept(), (bearer_auth("v2"), 2));
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_signed_run_goes_only_to_a_machine_of_the_viewing_members() {
        let s = setup("auth-own-machine", signed).await;
        let page_key = PageAuthScope::Page.key(Some(&s.page)).unwrap();
        // Bea, a member who does not own the machine the action runs on,
        // opens the View: refused before her sign-in is opened, nothing
        // sent to the owner's machine and script.
        let bea: MemberId = "mem_01JD00000000000000000000BE".parse().unwrap();
        s.keys.page_auth_put(&bea, &page_key, "github", &bearer_auth("bea_token_never_sent"), 1).unwrap();
        let why = s.actions.run(&s.page, "prs", json!({}), Asker::Member(bea.clone()), &Shown::Unsaid).await.unwrap_err();
        assert_eq!(why, SIGNED_OWN_MACHINE);
        assert_eq!(s.link.calls(), 0, "nothing reached the machine");
        assert!(s.link.sent.lock().unwrap().is_empty());
        // Its preflight says so.
        let row = page_row(&s).await;
        let report = s.actions.preflight(&row, None, &|_| Some(SCRIPT.into()), &|_| false).await;
        let checks = report["actions"][0]["checks"].as_array().unwrap();
        assert!(checks.iter().find(|c| c["check"] == "auth:GH").unwrap()["detail"].as_str().unwrap().contains("on a machine of theirs"), "{report}");
        // An action given no sign-in runs for her as before.
        let plain = setup("auth-own-machine-plain", |a| a.dataset = None).await;
        assert!(plain.actions.run(&plain.page, "prs", json!({}), Asker::Member(bea), &Shown::Unsaid).await.is_ok());
        let _ = std::fs::remove_dir_all(&s.dir);
        let _ = std::fs::remove_dir_all(&plain.dir);
    }

    #[tokio::test]
    async fn two_members_never_share_a_signed_flight_and_a_signed_run_never_waits_for_a_machine() {
        let s = setup("auth-flights", signed).await;
        let page_key = PageAuthScope::Page.key(Some(&s.page)).unwrap();
        let bea: MemberId = "mem_01JD00000000000000000000BE".parse().unwrap();
        // Both own the machine (it is every owner's).
        co_owner(&s, &bea).await;
        for member in [&s.owner, &bea] {
            s.keys.page_auth_put(member, &page_key, "github", &bearer_auth(&format!("tok_{member}")), 1).unwrap();
        }
        let held = s.link.hold.acquire_many(1_000).await.unwrap();
        let run = |member: &MemberId| {
            let (actions, page, asker) = (s.actions.clone(), s.page.clone(), Asker::Member(member.clone()));
            tokio::spawn(async move { actions.run(&page, "prs", json!({}), asker, &Shown::Unsaid).await })
        };
        let (mine, mine_too, beas) = (run(&s.owner), run(&s.owner), run(&bea));
        flown(&s, &[1, 2]).await;
        assert_eq!(s.link.calls(), 2, "the owner's two runs share a flight; Bea's is her own");
        drop(held);
        for done in [mine, mine_too, beas] {
            done.await.unwrap().unwrap();
        }
        assert_eq!(s.link.calls(), 2, "and none since");
        let sent = s.link.sent.lock().unwrap().clone();
        let givens: HashSet<String> = sent.iter().map(|o| o.auth_inputs[0].bundle.secret.clone().unwrap()).collect();
        assert_eq!(givens, [format!("tok_{}", s.owner), format!("tok_{bea}")].into());
        // Away: refused at once, never held waiting with the member's sign-in.
        s.link.online.lock().unwrap().clear();
        let why = s.actions.run(&s.page, "prs", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap_err();
        assert!(why.contains("is away"), "{why}");
        assert_eq!(s.actions.pending(), (0, 0));
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_view_in_a_sealed_project_is_given_its_own_sign_ins_alone() {
        let s = setup("auth-sealed", |a| {
            a.dataset = None;
            a.auth_refs = [("GH".to_owned(), "workspace:github".to_owned())].into();
        })
        .await;
        s.keys.page_auth_put(&s.owner, "workspace", "github", &bearer_auth("ws_token"), 1).unwrap();
        let owner = Asker::Member(s.owner.clone());
        // Open: every View's sign-in goes.
        assert!(s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.is_ok());
        assert_eq!(s.link.sent.lock().unwrap()[0].auth_inputs[0].scope, PageAuthScope::Workspace);
        // Its project sealed: refused, at a run and at a preflight.
        let project = page_row(&s).await.project.unwrap();
        let member = Actor::Member { member: s.owner.clone() };
        let compartment: pill_proto::CompartmentId = match s.record.apply(Envelope::new("compartment", member.clone(), Command::CompartmentCreate(serde_json::from_value(json!({ "name": "Client", "sealed": true })).unwrap()))).await.unwrap().output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        let into = pill_proto::command::ProjectSetCompartment { project, compartment: Some(compartment) };
        s.record.apply(Envelope::new("move", member, Command::ProjectSetCompartment(into))).await.unwrap();
        let why = s.actions.run(&s.page, "prs", json!({}), owner, &Shown::Unsaid).await.unwrap_err();
        assert_eq!(why, SEALED_WORKSPACE_AUTH);
        let row = page_row(&s).await;
        let report = s.actions.preflight(&row, None, &|_| Some(SCRIPT.into()), &|_| false).await;
        assert_eq!(report["ok"], false, "{report}");
        assert!(report.to_string().contains("auth:GH"), "{report}");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_preflight_names_a_sign_in_without_looking_it_up_and_sends_none() {
        let s = setup("auth-preflight", signed).await;
        let row = page_row(&s).await;
        let report = s.actions.preflight(&row, None, &|_| Some(SCRIPT.into()), &|_| false).await;
        let checks = report["actions"][0]["checks"].as_array().unwrap();
        let auth = checks.iter().find(|c| c["check"] == "auth:GH").unwrap();
        assert_eq!(auth["ok"], true, "{report}");
        assert!(auth["detail"].as_str().unwrap().contains("never looked up ahead"));
        // A publish of an action given a member's sign-in that fills a
        // shared dataset or has a schedule is refused by the record.
        let with_dataset = SidebarPageAction { dataset: Some("prs".into()), ..row.actions[0].clone() };
        assert!(pill_proto::sidebar_page_actions(&[with_dataset]).unwrap_err().contains("dataset"));
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    async fn events(s: &Setup, kind: pill_proto::EventKind) -> usize {
        use pill_record::RecordStore as _;
        s.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap().into_iter().filter(|e| e.kind == kind).count()
    }

    /// How long a test waits for what must come before it fails: far past
    /// what a loaded machine takes. Only a failing test ever waits it out.
    const LONGEST_WAIT: Duration = Duration::from_secs(60);

    /// Waits on what `look` reads until `done` holds; after
    /// [`LONGEST_WAIT`] it fails the test, saying where the wait was asked
    /// for and the value last read.
    #[track_caller]
    fn until_with<S: std::fmt::Debug, F: std::future::Future<Output = S>>(mut look: impl FnMut() -> F, done: impl Fn(&S) -> bool) -> impl std::future::Future<Output = ()> {
        let asked_at = std::panic::Location::caller();
        async move {
            let until = std::time::Instant::now() + LONGEST_WAIT;
            loop {
                let seen = look().await;
                if done(&seen) {
                    return;
                }
                assert!(std::time::Instant::now() < until, "never came true within {LONGEST_WAIT:?}: the wait at {asked_at}, which last saw {seen:?}");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }

    #[tokio::test]
    async fn a_publish_checks_a_project_secret_as_its_projects_never_homes() {
        let s = setup("project-secret", |a| a.secret_refs = [("TOK".to_owned(), "launch-token".to_owned())].into()).await;
        let project = page_row(&s).await.project.expect("a project's view");
        let member = Actor::Member { member: s.owner.clone() };
        let keys = Keys::open(&s.dir.join("keys.db"), &s.dir.join("local.key")).unwrap();
        keys.put_secret("launch-token", "tok_value_never_said", 1).unwrap();
        // The secret is the project's: sent with its work, never Home's.
        let sent = Command::ProjectSetSent(pill_proto::command::ProjectSetSent { project: project.clone(), sent: pill_proto::Sent { credentials: vec!["launch-token".into()], ..Default::default() } });
        s.record.apply(Envelope::new("sent", member.clone(), sent)).await.unwrap();
        let row = page_row(&s).await;
        let action = row.action("prs").unwrap().clone();
        assert!(s.actions.secrets(None, &action).await.unwrap_err().contains("launch-token"), "Home's work may not use it");
        assert!(s.actions.secrets(Some(&project), &action).await.is_ok(), "the project's may");
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let changed = |timeout: u32| SidebarPageAction {
            name: "prs".into(),
            script: Some(SCRIPT.into()),
            target_node: Some(s.node.clone()),
            dataset: Some("prs".into()),
            secret_refs: [("TOK".to_owned(), "launch-token".to_owned())].into(),
            timeout_ms: Some(timeout),
            ..Default::default()
        };
        // Updated by the page's id alone (no `project`): checked as the
        // page's project's, and let through.
        let mut up = Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(s.page.clone()), actions: Some(vec![changed(31_000)]), ..Default::default() });
        let staged = crate::sidebar_pages::prepare(&pages, &member, &HashSet::new(), &mut up).unwrap();
        before_publish(Some(&s.actions), &s.record, &member, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap();
        // Made by a project's thread naming no project: its own project's.
        let made = s.record.apply(Envelope::new("thread", member.clone(), Command::ThreadCreate(serde_json::from_value(json!({ "title": "Builder", "project": project })).unwrap()))).await.unwrap();
        let thread: pill_proto::ThreadId = match made.output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        let agent = Actor::Thread { thread };
        let new = |home: bool| SidebarPageUpsert { slug: Some("prs-two".into()), title: Some("More PRs".into()), html: Some(READY.into()), home, actions: Some(vec![changed(32_000)]), ..Default::default() };
        let mut up = Command::SidebarPageUpsert(new(false));
        let staged = crate::sidebar_pages::prepare(&pages, &agent, &HashSet::new(), &mut up).unwrap();
        before_publish(Some(&s.actions), &s.record, &agent, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap();
        // On Home's sidebar the same action is refused, naming the secret
        // and never its value.
        let mut up = Command::SidebarPageUpsert(new(true));
        let staged = crate::sidebar_pages::prepare(&pages, &member, &HashSet::new(), &mut up).unwrap();
        let why = before_publish(Some(&s.actions), &s.record, &member, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap_err().to_string();
        assert!(why.contains("launch-token") && !why.contains("tok_value_never_said"), "{why}");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// How a refresh that waited is refused once its machine is back.
    #[derive(Clone, Copy, Debug)]
    enum Refused {
        /// Republished by another: its new closure is not approved.
        Unapproved,
        /// Republished by the owner with a schema its arguments no longer fit.
        Arguments,
        /// Its script is gone from the hub's disk.
        Script,
        /// Back, but on a pill.dev too old to run it.
        Unable,
        /// Its action renamed, with its dataset, meanwhile.
        Removed,
    }

    #[tokio::test]
    async fn a_waiting_refresh_refused_once_its_machine_is_back_clears_its_mark() {
        for case in [Refused::Unapproved, Refused::Arguments, Refused::Script, Refused::Unable, Refused::Removed] {
            let s = setup(&format!("refire-{case:?}").to_lowercase(), |a| a.args_schema = Some(json!({ "type": "object", "properties": { "repo": { "type": "string" } } }))).await;
            let owner = Actor::Member { member: s.owner.clone() };
            s.link.online.lock().unwrap().clear();
            assert_eq!(s.actions.run(&s.page, "prs", json!({ "repo": "pill" }), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap()["state"], "waiting");
            assert_eq!(dataset(&s).await.waiting.as_deref(), Some("Will refresh when Studio is back"), "{case:?}");
            match case {
                Refused::Unapproved => {
                    republish_as_another(&s, |a| a.timeout_ms = Some(31_000)).await;
                }
                Refused::Arguments => {
                    republish_as(&s, owner, |a| a.args_schema = Some(json!({ "type": "object", "required": ["n"], "properties": { "n": { "type": "integer" } } }))).await;
                }
                Refused::Script => {
                    let blob = page_row(&s).await.action("prs").unwrap().script_sha256.clone();
                    std::fs::remove_file(s.dir.join("sidebar_pages").join("scripts").join(&blob["sha256:".len()..])).unwrap();
                }
                Refused::Unable => {
                    s.link.unable.lock().unwrap().insert(s.node.clone());
                }
                Refused::Removed => {
                    republish_as(&s, owner, |a| {
                        a.name = "other".into();
                        a.dataset = Some("other".into());
                    })
                    .await;
                }
            }
            s.link.online.lock().unwrap().insert(s.node.clone());
            s.actions.node_up(s.node.clone());
            until_with(|| async { dataset(&s).await.waiting }, Option::is_none).await;
            let after = dataset(&s).await;
            assert_eq!(after.waiting, None, "{case:?}: no `Will refresh when … is back` left behind");
            assert_eq!(after.refreshing_since, None, "{case:?}");
            assert_eq!(s.link.calls(), 0, "{case:?}: nothing reached the machine");
            assert_eq!(s.actions.pending(), (0, 0), "{case:?}");
            let _ = std::fs::remove_dir_all(&s.dir);
        }
    }

    #[tokio::test]
    async fn a_waiting_refresh_that_finds_the_hub_busy_waits_again_and_goes_later() {
        let s = setup("refire-busy", |_| {}).await;
        let owner = Asker::Member(s.owner.clone());
        s.link.online.lock().unwrap().clear();
        assert_eq!(s.actions.run(&s.page, "prs", json!({}), owner.clone(), &Shown::Unsaid).await.unwrap()["state"], "waiting");
        // Back, but every flight the hub keeps is taken, each held.
        let held = s.link.hold.clone().acquire_many_owned(1_000).await.unwrap();
        s.link.online.lock().unwrap().insert(s.node.clone());
        let mut flights = Vec::new();
        for n in 0..FLIGHTS_MOST {
            let (actions, page, owner) = (s.actions.clone(), s.page.clone(), owner.clone());
            flights.push(tokio::spawn(async move { actions.run(&page, "prs", json!({ "n": n }), owner, &Shown::Unsaid).await }));
        }
        until_with(|| async { s.actions.pending() }, |pending| pending.0 == FLIGHTS_MOST).await;
        assert_eq!(s.actions.pending(), (FLIGHTS_MOST, 1));
        s.actions.node_up(s.node.clone());
        until_with(|| async { s.actions.pending() }, |pending| pending.1 == 1).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        // Busy is no refusal: it waits again, never dropped. (Its dataset
        // reads under way meanwhile: the other flights of its action mark
        // it so, and a dataset says one state.)
        assert_eq!(s.actions.pending(), (FLIGHTS_MOST, 1), "it waits again");
        assert_eq!(s.link.sent.lock().unwrap().iter().filter(|run| run.stdin == "{}").count(), 0, "not run yet");
        drop(held);
        for flight in flights {
            flight.await.unwrap().unwrap();
        }
        // The next tick sends it, its machine being back: once, and it lands.
        s.actions.tick().await;
        let ran = || s.link.sent.lock().unwrap().iter().filter(|run| run.stdin == "{}").count();
        until_with(|| async { (ran(), s.actions.pending()) }, |seen| *seen == (1, (0, 0))).await;
        assert_eq!(ran(), 1, "it ran once");
        assert_eq!(s.actions.pending(), (0, 0));
        assert_eq!(dataset(&s).await.waiting, None);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    fn created(output: &Output) -> String {
        match output {
            Output::Created { row } => row.id.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// A thread of `project`, started by the owner.
    async fn thread_in(s: &Setup, project: &ProjectId) -> Actor {
        let made = s.record.apply(Envelope::new("thread", Actor::Member { member: s.owner.clone() }, Command::ThreadCreate(serde_json::from_value(json!({ "title": "Builder", "project": project })).unwrap()))).await.unwrap();
        Actor::Thread { thread: created(&made.output).parse().unwrap() }
    }

    /// A thread made by `by` under the command id `id`, as `args` say.
    async fn thread_made(s: &Setup, id: &str, by: Actor, args: Value) -> pill_proto::ThreadId {
        let made = s.record.apply(Envelope::new(id, by, Command::ThreadCreate(serde_json::from_value(args).unwrap()))).await.unwrap();
        created(&made.output).parse().unwrap()
    }

    /// A script waiting for its machine's owner reaches that machine by no
    /// publish that keeps it, renamed or not, whoever's: as the record
    /// approves none (`approve_own`). One changed is the publisher's own.
    #[tokio::test]
    async fn a_script_waiting_on_the_view_is_not_preflighted_under_another_name() {
        let s = setup("preflight-renamed", |_| {}).await;
        let waiting = republish_as_another(&s, |a| a.timeout_ms = Some(31_000)).await;
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let member = Actor::Member { member: s.owner.clone() };
        for (timeout, probes) in [(31_000, 0), (32_000, 1)] {
            let mut up = Command::SidebarPageUpsert(SidebarPageUpsert {
                page: Some(s.page.clone()),
                actions: Some(vec![SidebarPageAction { name: "renamed".into(), script: Some(SCRIPT.into()), target_node: Some(s.node.clone()), timeout_ms: Some(timeout), ..Default::default() }]),
                ..Default::default()
            });
            let staged = crate::sidebar_pages::prepare(&pages, &member, &HashSet::new(), &mut up).unwrap();
            let Command::SidebarPageUpsert(sent) = &up else { unreachable!() };
            assert_eq!(sent.actions.as_ref().unwrap()[0].closure_sha256 == waiting, probes == 0, "the premise");
            before_publish(Some(&s.actions), &s.record, &member, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap();
            assert_eq!(s.link.calls(), probes, "{timeout}");
        }
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// An action a cloud sandbox's thread publishes for the owner's machine
    /// reaches that machine neither ahead nor after, until its owner approves
    /// it; one that names no machine is never given the hub's own.
    #[tokio::test]
    async fn an_action_a_sandboxed_thread_names_the_hubs_machine_for_waits_for_its_owner() {
        let s = setup("sandbox-default-node", |_| {}).await;
        let member = Actor::Member { member: s.owner.clone() };
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        s.record.apply(Envelope::new("local", Actor::Hub, Command::HubLocalNode(pill_proto::command::HubLocalNode { node: s.node.clone() }))).await.unwrap();
        s.record.apply(Envelope::new("provider", member.clone(), Command::SandboxProviderAdd(serde_json::from_value(json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" })).unwrap()))).await.unwrap();
        let project = page_row(&s).await.project.expect("a project's view");
        // The premise on the machine itself, then the same from a sandbox.
        for (n, target, own) in [("bare", None, true), ("boxed", Some("sandbox:auto"), false)] {
            let mut made = json!({ "title": n, "project": project });
            if let Some(target) = target {
                made["target"] = json!(target);
            }
            let thread = thread_made(&s, n, member.clone(), made).await;
            if own {
                runs_on_node(&s, &thread).await;
            }
            let by = Actor::Thread { thread };
            let before = s.link.calls();
            let up = |target: Option<&NodeId>| {
                Command::SidebarPageUpsert(SidebarPageUpsert {
                    page: Some(s.page.clone()),
                    actions: Some(vec![SidebarPageAction { name: n.into(), script: Some(format!("#!/bin/sh\necho '\"{n}\"'\n")), target_node: target.cloned(), ..Default::default() }]),
                    ..Default::default()
                })
            };
            let mut unnamed = up(None);
            let staged = crate::sidebar_pages::stage(&s.record, &pages, &by, &mut unnamed, RunsIn::default()).await;
            assert_eq!(staged.is_ok(), own, "{n}: given a machine it named none of");
            drop(staged);
            let mut up = up(Some(&s.node));
            let staged = crate::sidebar_pages::stage(&s.record, &pages, &by, &mut up, RunsIn::default()).await.unwrap().expect("a View's publish");
            before_publish(Some(&s.actions), &s.record, &by, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap();
            assert_eq!(s.link.calls() - before, usize::from(own), "{n}: its preflight on the machine");
            s.record.apply(Envelope::new(format!("publish-{n}"), by, up)).await.unwrap();
            staged.commit().unwrap();
            let row = page_row(&s).await;
            let action = row.action(n).unwrap();
            assert_eq!(action.target_node.as_ref(), Some(&s.node), "{n}: the hub's own machine");
            assert_eq!(row.approves(action), own, "{n}");
        }
        let before = s.link.calls();
        let refused = s.actions.run(&s.page, "boxed", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap_err();
        assert!(refused.contains("not approved") && refused.contains("Studio"), "{refused}");
        assert_eq!(s.link.calls(), before, "nothing reached the machine");
        let approve = yes_to(&s, "boxed").await;
        s.record.apply(Envelope::new("approve", member, approve)).await.unwrap();
        s.actions.run(&s.page, "boxed", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap();
        assert_eq!(s.link.calls(), before + 1);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// Two actions of one name, a plain one for the publisher's own sandbox
    /// and any script for the owner's machine: the yes to the first takes
    /// nothing of the second to that machine. The hub refuses the publish as
    /// it is staged; and where one got past that, nothing is sent there.
    #[tokio::test]
    async fn an_approved_actions_name_takes_no_other_action_to_the_owners_machine() {
        let s = setup("same-name", |_| {}).await;
        let member = Actor::Member { member: s.owner.clone() };
        s.record.apply(Envelope::new("provider", member.clone(), Command::SandboxProviderAdd(serde_json::from_value(json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" })).unwrap()))).await.unwrap();
        let project = page_row(&s).await.project.expect("a project's view");
        let builder = thread_made(&s, "builder", member, json!({ "title": "Builder", "project": project, "target": "sandbox:auto" })).await;
        let by = Actor::Thread { thread: builder.clone() };
        let link: NodeId = pill_proto::IdGen::new().id(7);
        let runs = RunsIn { sandbox: true, link: Some(link.clone()) };
        s.link.sandboxes.lock().unwrap().insert(builder, link.clone());
        s.link.online.lock().unwrap().insert(link.clone());
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let up = |mine: &str, his: &str, his_first: bool| {
            let action = |name: &str, node: &NodeId, says: &str| SidebarPageAction { name: name.into(), script: Some(format!("#!/bin/sh\necho {says}\n")), target_node: Some(node.clone()), ..Default::default() };
            let mut actions = vec![action(mine, &link, "1"), action(his, &s.node, "2")];
            if his_first {
                actions.reverse();
            }
            Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(s.page.clone()), actions: Some(actions), ..Default::default() })
        };
        let to = |node: &NodeId| s.link.sent.lock().unwrap().iter().filter(|order| &order.target_node == node).count();
        for (n, his_first) in [false, true].into_iter().enumerate() {
            // As it is sent: refused before anything is asked of a machine.
            for (mine, his) in [("prs", "prs"), ("prs", " prs ")] {
                let mut twins = up(mine, his, his_first);
                let why = crate::sidebar_pages::stage(&s.record, &pages, &by, &mut twins, runs.clone()).await.unwrap_err().to_string();
                assert!(why.contains("two actions are named `prs`"), "{why}");
            }
            // Past that wall, each is still matched whole.
            let mut twins = up("mine", "his", his_first);
            let staged = crate::sidebar_pages::stage(&s.record, &pages, &by, &mut twins, runs.clone()).await.unwrap().expect("a View's publish");
            let Command::SidebarPageUpsert(sent) = &mut twins else { unreachable!() };
            sent.actions.as_mut().unwrap().iter_mut().for_each(|action| action.name = "prs".into());
            before_publish(Some(&s.actions), &s.record, &by, &pill_proto::Shown::KeptOff { on: None }, &twins, &staged).await.unwrap();
            assert_eq!((to(&s.node), to(&link)), (0, n + 1), "the owner's machine was asked about a script he never approved");
            let refused = s.record.apply(Envelope::new(format!("twins-{n}"), by.clone(), twins)).await.unwrap_err().to_string();
            assert!(refused.contains("two actions are named `prs`"), "{refused}");
        }
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// A thread kept in its cloud sandbox runs and checks an approved action
    /// that runs there, and none on a machine, though the owner approved it;
    /// one with a sandbox the hub has no link of, none at all.
    #[tokio::test]
    async fn a_thread_kept_in_a_sandbox_runs_what_runs_there_alone() {
        let s = setup("kept-in-sandbox", |_| {}).await;
        let member = Actor::Member { member: s.owner.clone() };
        s.record.apply(Envelope::new("provider", member.clone(), Command::SandboxProviderAdd(serde_json::from_value(json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key" })).unwrap()))).await.unwrap();
        let project = page_row(&s).await.project.expect("a project's view");
        let builder = thread_made(&s, "builder", member, json!({ "title": "Builder", "project": project, "target": "sandbox:auto" })).await;
        assert!(approved_now(&s).await, "the premise: approved on the machine");
        let run = || s.actions.run(&s.page, "prs", json!({}), Asker::Thread(builder.clone()), &Shown::Unsaid);
        assert_eq!(run().await.unwrap_err(), CONTAINED_RUN, "with no sandbox the hub knows of");
        s.link.sandboxes.lock().unwrap().insert(builder.clone(), pill_proto::IdGen::new().id(7));
        assert_eq!(run().await.unwrap_err(), CONTAINED_RUN, "from its sandbox, on the machine");
        assert_eq!(s.link.calls(), 0, "nothing reached the machine");

        // As it is weighed, for a run and a check alike.
        let (id, node) = (builder.clone(), s.node.clone());
        let link: NodeId = pill_proto::IdGen::new().id(7);
        let runs = RunsIn { sandbox: true, link: Some(link.clone()) };
        let held = s
            .record
            .read(move |store| {
                let row = store.find::<pill_proto::Thread>(id.as_str())?.expect("the thread");
                Ok([may_run(store, &row, &runs)?, may_run(store, &row, &RunsIn { sandbox: true, link: None })?, may_run(store, &row, &RunsIn::default())?])
            })
            .await
            .unwrap();
        assert_eq!(held[1..], [Err(CONTAINED_RUN), Err(CONTAINED_RUN)], "the hub's word or the record's, either is enough");
        let there = held[0].clone().expect("its own sandbox");
        assert!(there.allows(Some(&link)).is_ok());
        for elsewhere in [Some(&node), None] {
            assert_eq!(there.allows(elsewhere).unwrap_err(), CONTAINED_RUN);
        }
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// P2-6: a thread that sees the View runs an action its node's owner
    /// approved, noted as the thread's run (N5); never one not approved,
    /// never one given a member's sign-in, never a View it does not see
    /// (refused as one not there), and never as a thread that only reads.
    #[tokio::test]
    async fn a_thread_runs_only_an_approved_unsigned_action_of_a_view_it_sees_and_never_as_a_reader() {
        use pill_proto::EventKind;
        let s = setup("thread-runs", |_| {}).await;
        let member = Actor::Member { member: s.owner.clone() };
        let project = page_row(&s).await.project.expect("a project's view");
        let builder = thread_made(&s, "builder", member.clone(), json!({ "title": "Builder", "project": project })).await;

        // Approved as the owner published it: it runs, noted as the
        // thread's run, for no member.
        thread_may_run(&s.record, None, &builder, &s.page, "prs").await.unwrap();
        let ran = s.actions.run(&s.page, "prs", json!({}), Asker::Thread(builder.clone()), &Shown::Unsaid).await.unwrap();
        assert_eq!(ran["state"], "fresh", "{ran}");
        assert_eq!(s.link.calls(), 1);
        let noted = {
            use pill_record::RecordStore as _;
            s.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap().into_iter().filter(|e| e.kind == EventKind::SidebarPageActionRan).collect::<Vec<_>>()
        };
        assert_eq!(noted.len(), 1);
        assert_eq!(noted[0].detail["thread"], json!(builder), "{:?}", noted[0].detail);
        assert!(noted[0].detail["by"].is_null(), "{:?}", noted[0].detail);

        // A View it does not see (another project's thread's), refused as
        // one not there.
        let other: ProjectId = created(&s.record.apply(Envelope::new("other", member.clone(), Command::ProjectCreate(serde_json::from_value(json!({ "name": "Other" })).unwrap()))).await.unwrap().output).parse().unwrap();
        let outsider = thread_made(&s, "outsider", member.clone(), json!({ "title": "Elsewhere", "project": other })).await;
        let unseen = s.actions.run(&s.page, "prs", json!({}), Asker::Thread(outsider.clone()), &Shown::Unsaid).await.unwrap_err();
        let gone: SidebarPageId = "spg_01M9A5T4XQ0S44Q5BAK8ENDVZC".parse().unwrap();
        let missing = s.actions.run(&gone, "prs", json!({}), Asker::Thread(outsider), &Shown::Unsaid).await.unwrap_err();
        assert_eq!(unseen.replace(s.page.as_str(), "X"), missing.replace(gone.as_str(), "X"), "as not there");

        // A thread that only reads: refused before any run.
        let reviewer = Command::RoleCreate(serde_json::from_value(json!({ "scope": { "kind": "project", "project": project }, "name": "reviewer", "reads_only": true })).unwrap());
        let reviewer: pill_proto::RoleId = created(&s.record.apply(Envelope::new("reviewer", member.clone(), reviewer)).await.unwrap().output).parse().unwrap();
        let reader = thread_made(&s, "reader", Actor::Thread { thread: builder.clone() }, json!({ "title": "Review", "project": project, "role": reviewer })).await;
        assert_eq!(thread_may_run(&s.record, None, &reader, &s.page, "prs").await.unwrap_err(), READS_ONLY_RUN);

        // Republished by another: its closure not approved, refused.
        republish_as_another(&s, |a| a.timeout_ms = Some(31_000)).await;
        let refused = s.actions.run(&s.page, "prs", json!({}), Asker::Thread(builder.clone()), &Shown::Unsaid).await.unwrap_err();
        assert!(refused.contains("not approved") && refused.contains("Studio"), "{refused}");
        assert_eq!(s.link.calls(), 1, "nothing more reached the machine");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// Security audit C-2: an action approved for the View is not one a
    /// thread may run anywhere: on a machine its work does not reach (its
    /// place serves another project now) it is refused, naming neither the
    /// machine nor whether it is there; the member still runs it.
    #[tokio::test]
    async fn a_thread_runs_no_action_on_a_machine_its_work_does_not_reach() {
        let s = setup("thread-reach", |_| {}).await;
        let member = Actor::Member { member: s.owner.clone() };
        let project = page_row(&s).await.project.expect("a project's view");
        let builder = thread_made(&s, "builder", member.clone(), json!({ "title": "Builder", "project": project })).await;
        let other: ProjectId = created(&s.record.apply(Envelope::new("other", member.clone(), Command::ProjectCreate(serde_json::from_value(json!({ "name": "Other" })).unwrap()))).await.unwrap().output).parse().unwrap();
        s.actions.run(&s.page, "prs", json!({}), Asker::Thread(builder.clone()), &Shown::Unsaid).await.expect("the premise: it reaches it");
        let node = s.node.clone();
        let place = s.record.read(|store| store.all::<pill_proto::Place>()).await.unwrap().into_iter().find(|place| place.node.as_ref() == Some(&node)).expect("its place").id;
        let only = pill_proto::Reach { projects: pill_proto::ProjectReach::Only { projects: vec![other] }, ..pill_proto::Reach::nowhere() };
        let narrowed = Command::ReachSet(serde_json::from_value(json!({ "target": { "kind": "place", "place": place }, "reach": only, "force": true })).unwrap());
        s.record.apply(Envelope::new("narrowed", member, narrowed)).await.unwrap();
        let refused = s.actions.run(&s.page, "prs", json!({}), Asker::Thread(builder), &Shown::Unsaid).await.unwrap_err();
        assert_eq!(refused, OUT_OF_REACH_RUN);
        assert_eq!(s.link.calls(), 1, "nothing more reached the machine");
        s.actions.run(&s.page, "prs", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.expect("the member's own run");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// Security audit C-2: an action a cloud sandbox's thread publishes runs
    /// in that sandbox when it names no machine, never on the hub's own;
    /// once the sandbox is gone it is refused, saying so, and never waits.
    #[tokio::test]
    async fn an_action_with_no_machine_named_runs_in_its_publishers_sandbox_and_never_on_the_hubs_own() {
        let s = setup("sandbox-target", |_| {}).await;
        let member = Actor::Member { member: s.owner.clone() };
        s.record.hub("local", Command::HubLocalNode(pill_proto::command::HubLocalNode { node: s.node.clone() })).await.unwrap();
        let project = page_row(&s).await.project.expect("a project's view");
        let lab = json!({ "kind": "custom", "plugin": "/opt/pill-sandbox-lab", "name": "Lab", "fields": {}, "capabilities": { "endpoint": true, "resume": true, "isolated": true } });
        s.record.apply(Envelope::new("lab", member.clone(), Command::SandboxProviderAdd(serde_json::from_value(lab).unwrap()))).await.unwrap();
        let builder = thread_made(&s, "builder", member.clone(), json!({ "title": "Builder", "project": project, "target": "sandbox:auto" })).await;
        let by = Actor::Thread { thread: builder.clone() };
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let up = |target: Option<&NodeId>| {
            let action = SidebarPageAction { name: "prs".into(), script: Some(SCRIPT.into()), target_node: target.cloned(), dataset: Some("prs".into()), ..Default::default() };
            Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(s.page.clone()), actions: Some(vec![action]), ..Default::default() })
        };
        let target = |command: &Command| match command {
            Command::SidebarPageUpsert(up) => up.actions.as_ref().unwrap()[0].target_node.clone(),
            _ => None,
        };
        // Kept off the owner's machines with no sandbox yet: it names one
        // itself, and is never given the hub's.
        let mut nowhere = up(None);
        let why = crate::sidebar_pages::stage(&s.record, &pages, &by, &mut nowhere, RunsIn { sandbox: true, link: None }).await.unwrap_err().to_string();
        assert!(why.contains("target_node"), "{why}");
        // In its sandbox: there.
        let link: NodeId = pill_proto::IdGen::new().id(7);
        let mut there = up(None);
        let boxed = RunsIn { sandbox: true, link: Some(link.clone()) };
        crate::sidebar_pages::stage(&s.record, &pages, &by, &mut there, boxed.clone()).await.unwrap();
        assert_eq!(target(&there), Some(link.clone()));
        let told = |command: &Command| matches!(command, Command::SidebarPageUpsert(up) if up.from_sandbox);
        assert!(told(&there), "the record is told it runs in one");
        // Never in another's: an id only the hub could vouch for.
        let elsewhere: NodeId = pill_proto::IdGen::new().id(8);
        let mut theirs = up(Some(&elsewhere));
        assert!(matches!(crate::sidebar_pages::stage(&s.record, &pages, &by, &mut theirs, boxed).await.unwrap_err(), pill_proto::Rejected::NotFound { .. }));
        // The member's own publish still defaults to the hub's machine.
        let mut his = up(None);
        if let Command::SidebarPageUpsert(up) = &mut his {
            up.from_sandbox = true;
        }
        crate::sidebar_pages::stage(&s.record, &pages, &member, &mut his, RunsIn::default()).await.unwrap();
        assert_eq!(target(&his), Some(s.node.clone()));
        assert!(!told(&his), "whatever the caller says of it");

        // Published there and approved, the member's refresh runs in it.
        s.link.sandboxes.lock().unwrap().insert(builder.clone(), link.clone());
        s.link.online.lock().unwrap().insert(link.clone());
        s.record.apply(Envelope::new("there", member.clone(), there)).await.unwrap();
        let approve = yes_to(&s, "prs").await;
        s.record.apply(Envelope::new("yes", member, approve)).await.unwrap();
        s.actions.run(&s.page, "prs", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap();
        s.actions.run(&s.page, "prs", json!({}), Asker::Thread(builder.clone()), &Shown::Unsaid).await.expect("its own sandbox is its to run in");
        assert!(s.link.sent.lock().unwrap().iter().all(|order| order.target_node == link));
        // Asleep, it is waited for, and the tick keeps the wait.
        s.link.online.lock().unwrap().remove(&link);
        let waits = s.actions.run(&s.page, "prs", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap();
        assert_eq!((waits["state"].as_str(), waits["waiting"].as_str()), (Some("waiting"), Some("Will refresh when its cloud sandbox is back")), "{waits}");
        s.actions.tick().await;
        assert_eq!(s.actions.pending().1, 1, "still waiting");
        // Gone, it is said to be, and the wait is let go.
        s.link.sandboxes.lock().unwrap().clear();
        s.actions.tick().await;
        assert_eq!(s.actions.pending().1, 0);
        assert_eq!(s.actions.run(&s.page, "prs", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap_err(), SANDBOX_GONE);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// A thread that runs in its own cloud sandbox (its link given back), the
    /// View's `prs` published by it to run there and approved.
    async fn boxed_builder(s: &Setup) -> (pill_proto::ThreadId, NodeId) {
        let member = Actor::Member { member: s.owner.clone() };
        let project = page_row(s).await.project.expect("a project's view");
        let lab = json!({ "kind": "custom", "plugin": "/opt/pill-sandbox-lab", "name": "Lab", "fields": {}, "capabilities": { "endpoint": true, "resume": true, "isolated": true } });
        s.record.apply(Envelope::new("lab", member.clone(), Command::SandboxProviderAdd(serde_json::from_value(lab).unwrap()))).await.unwrap();
        let builder = thread_made(s, "builder", member.clone(), json!({ "title": "Builder", "project": project, "target": "sandbox:auto" })).await;
        let link: NodeId = pill_proto::IdGen::new().id(7);
        s.link.sandboxes.lock().unwrap().insert(builder.clone(), link.clone());
        let action = SidebarPageAction { name: "prs".into(), script: Some(SCRIPT.into()), dataset: Some("prs".into()), ..Default::default() };
        let mut there = Command::SidebarPageUpsert(SidebarPageUpsert { page: Some(s.page.clone()), actions: Some(vec![action]), ..Default::default() });
        let by = Actor::Thread { thread: builder.clone() };
        crate::sidebar_pages::stage(&s.record, &SidebarPages::new(s.dir.join("sidebar_pages")), &by, &mut there, RunsIn { sandbox: true, link: Some(link.clone()) }).await.unwrap();
        s.record.apply(Envelope::new("there", member.clone(), there)).await.unwrap();
        let approve = yes_to(s, "prs").await;
        s.record.apply(Envelope::new("yes-there", member, approve)).await.unwrap();
        assert!(approved_now(s).await, "the premise: approved in the sandbox");
        (builder, link)
    }

    /// The hub started anew over the same record: its queue gone, what the
    /// record kept of it taken up.
    async fn restarted(s: &Setup) -> Arc<Actions> {
        let keys = Arc::new(Keys::open(&s.dir.join("keys.db"), &s.dir.join("local.key")).unwrap());
        let again = Actions::new(s.record.clone(), SidebarPages::new(s.dir.join("sidebar_pages")), keys, s.clock.clone(), s.link.clone(), Arc::new(StaticSmoke));
        again.resume().await;
        again
    }

    /// Review 3 P1: a refresh a sandbox's thread left waiting for its sandbox
    /// is of that script there alone. Its action moved meanwhile to a machine,
    /// approved there, it never goes there: not as the sandbox wakes, not on
    /// a tick, not after the hub restarts, nor as the machine comes back.
    #[tokio::test]
    async fn a_refresh_waiting_for_a_sandbox_never_goes_to_a_machine_its_action_moved_to() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Then {
            Wakes,
            Ticks,
            Restarts,
        }
        for (moved, then) in [(false, Then::Wakes), (false, Then::Restarts), (true, Then::Wakes), (true, Then::Ticks), (true, Then::Restarts)] {
            let s = setup(&format!("waits-moved-{moved}-{then:?}").to_lowercase(), |_| {}).await;
            let (builder, link) = boxed_builder(&s).await;
            let waits = s.actions.run(&s.page, "prs", json!({}), Asker::Thread(builder.clone()), &Shown::Unsaid).await.unwrap();
            assert_eq!(waits["state"], "waiting", "the premise: {waits}");
            if moved {
                republish_as(&s, Actor::Member { member: s.owner.clone() }, |a| a.target_node = Some(s.node.clone())).await;
                assert!(approved_now(&s).await, "the premise: approved on the machine");
            }
            let actions = if then == Then::Restarts { restarted(&s).await } else { s.actions.clone() };
            if then == Then::Ticks {
                actions.tick().await;
                assert_eq!(actions.pending(), (0, 0), "let go before its sandbox wakes");
            }
            s.link.online.lock().unwrap().insert(link.clone());
            actions.node_up(link.clone());
            actions.node_up(s.node.clone());
            until_with(|| async { (dataset(&s).await.waiting, actions.pending()) }, |seen| *seen == (None, (0, 0))).await;
            assert_eq!((dataset(&s).await.waiting, actions.pending()), (None, (0, 0)), "moved {moved}, {then:?}");
            let sent: Vec<NodeId> = s.link.sent.lock().unwrap().iter().map(|order| order.target_node.clone()).collect();
            // Unmoved, it goes as it always did.
            assert_eq!(sent, if moved { Vec::new() } else { vec![link] }, "moved {moved}, {then:?}");
            let _ = std::fs::remove_dir_all(&s.dir);
        }
    }

    /// Review 3 P1: a refresh that waited goes only for who may still have it
    /// run, weighed as it goes: whoever asked kept from it meanwhile, nothing
    /// is run, after a restart too; another who asked for the same still has
    /// it, noted as theirs.
    #[tokio::test]
    async fn a_refresh_waiting_for_its_machine_goes_only_for_who_may_still_run_it() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Since {
            Nothing,
            Contained,
            OutOfReach,
            ReadsOnly,
            LocalKey,
            MemberGone,
        }
        for since in [Since::Nothing, Since::Contained, Since::OutOfReach, Since::ReadsOnly, Since::LocalKey, Since::MemberGone] {
            for (restart, owner_too) in [(false, false), (true, false), (false, true), (true, true)] {
                let case = format!("{since:?}, restarted {restart}, the owner too {owner_too}");
                let s = setup(&format!("waits-for-{since:?}-{restart}-{owner_too}").to_lowercase(), |_| {}).await;
                let member = Actor::Member { member: s.owner.clone() };
                let project = page_row(&s).await.project.expect("a project's view");
                let role = Command::RoleCreate(serde_json::from_value(json!({ "scope": { "kind": "project", "project": project }, "name": "builder" })).unwrap());
                let role = created(&s.record.apply(Envelope::new("role", member.clone(), role)).await.unwrap().output);
                // A member names no role: a thread of his starts the one in it.
                let starter = thread_made(&s, "starter", member.clone(), json!({ "title": "Hive", "project": project })).await;
                let builder = thread_made(&s, "builder", Actor::Thread { thread: starter }, json!({ "title": "Builder", "project": project, "role": role })).await;
                let (asker, shown) = match since {
                    Since::LocalKey => (Asker::Member(s.owner.clone()), Shown::LocalKey),
                    Since::MemberGone => (Asker::Member("mem_01JD00000000000000000000BE".parse().unwrap()), Shown::Unsaid),
                    _ => (Asker::Thread(builder.clone()), Shown::Unsaid),
                };
                s.link.online.lock().unwrap().clear();
                let waits = s.actions.run(&s.page, "prs", json!({}), asker, &shown).await.unwrap();
                assert_eq!(waits["state"], "waiting", "{case}, the premise: {waits}");
                if owner_too {
                    s.actions.run(&s.page, "prs", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap();
                    assert_eq!(s.actions.pending(), (0, 1), "{case}: one refresh, for both");
                }
                match since {
                    Since::Nothing | Since::MemberGone => {}
                    Since::Contained => {
                        s.link.sandboxes.lock().unwrap().insert(builder.clone(), pill_proto::IdGen::new().id(7));
                    }
                    Since::OutOfReach => {
                        let other = created(&s.record.apply(Envelope::new("other", member.clone(), Command::ProjectCreate(serde_json::from_value(json!({ "name": "Other" })).unwrap()))).await.unwrap().output).parse().unwrap();
                        let node = s.node.clone();
                        let place = s.record.read(|store| store.all::<pill_proto::Place>()).await.unwrap().into_iter().find(|place| place.node.as_ref() == Some(&node)).expect("its place").id;
                        let only = pill_proto::Reach { projects: pill_proto::ProjectReach::Only { projects: vec![other] }, ..pill_proto::Reach::nowhere() };
                        let narrowed = Command::ReachSet(serde_json::from_value(json!({ "target": { "kind": "place", "place": place }, "reach": only, "force": true })).unwrap());
                        s.record.apply(Envelope::new("narrowed", member.clone(), narrowed)).await.unwrap();
                    }
                    Since::ReadsOnly => {
                        let reads = Command::RoleUpdate(serde_json::from_value(json!({ "role": role, "reads_only": true })).unwrap());
                        s.record.apply(Envelope::new("reads", member.clone(), reads)).await.unwrap();
                    }
                    // A device of the owner's is paired: the local key alone
                    // reaches no machine but the hub's own.
                    Since::LocalKey => {
                        let pair = Command::DevicePair(pill_proto::command::DevicePair { id: None, name: "Phone".into(), public_key: format!("sha256:{}", "5d".repeat(32)), node: None });
                        s.record.apply(Envelope::new("phone", member.clone(), pair)).await.unwrap();
                    }
                }
                let actions = if restart { restarted(&s).await } else { s.actions.clone() };
                assert_eq!(actions.pending(), (0, 1), "{case}: it waits");
                s.link.online.lock().unwrap().insert(s.node.clone());
                actions.node_up(s.node.clone());
                until_with(|| async { (dataset(&s).await.waiting, actions.pending()) }, |seen| *seen == (None, (0, 0))).await;
                assert_eq!((dataset(&s).await.waiting, actions.pending()), (None, (0, 0)), "{case}");
                assert_eq!(s.link.calls(), usize::from(owner_too || since == Since::Nothing), "{case}");
                let noted: Vec<_> = {
                    use pill_record::RecordStore as _;
                    s.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap().into_iter().filter(|e| e.kind == pill_proto::EventKind::SidebarPageActionRan).map(|e| (e.detail["by"].clone(), e.detail["thread"].clone())).collect()
                };
                let whose = match (since, owner_too) {
                    (Since::Nothing, _) => vec![(Value::Null, json!(builder))],
                    (_, true) => vec![(json!(s.owner), Value::Null)],
                    (_, false) => Vec::new(),
                };
                assert_eq!(noted, whose, "{case}");
                let _ = std::fs::remove_dir_all(&s.dir);
            }
        }
    }

    /// Those one waiting refresh is kept for are few: a thread makes room for
    /// the next, never a member or the schedule.
    #[test]
    fn a_waiting_refresh_is_kept_for_a_few_who_asked_and_never_loses_the_member() {
        let by = |by: Asker| Asked { by, local_key: false };
        let threads: Vec<Asked> = (0..=ASKED_MOST as i64).map(|n| by(Asker::Thread(pill_proto::IdGen::new().id(n + 1)))).collect();
        let member = by(Asker::Member("mem_01JD00000000000000000000BE".parse().unwrap()));
        let mut asked = vec![member.clone()];
        for one in threads.iter().chain(&threads) {
            count_in(&mut asked, one.clone());
        }
        assert_eq!(asked.len(), ASKED_MOST);
        assert_eq!((&asked[0], asked.last()), (&member, threads.last()));
        for one in &asked {
            assert_eq!(&Asked::of(&one.kept()), one, "as the record keeps it");
        }
        assert_eq!(Asked::of(&SidebarPageAsked { local_key: true, ..Default::default() }), Asked { by: Asker::Schedule, local_key: true });
    }

    /// P2-6: an action given a member's sign-in runs only for the member
    /// viewing the View: never for a thread, even one that sees it.
    #[tokio::test]
    async fn a_thread_never_runs_an_action_given_a_members_sign_in() {
        let s = setup("thread-signed", signed).await;
        let project = page_row(&s).await.project.expect("a project's view");
        let builder = thread_made(&s, "builder", Actor::Member { member: s.owner.clone() }, json!({ "title": "Builder", "project": project })).await;
        let refused = s.actions.run(&s.page, "prs", json!({}), Asker::Thread(builder), &Shown::Unsaid).await.unwrap_err();
        assert!(refused.contains("only for the member viewing"), "{refused}");
        assert_eq!(s.link.calls(), 0);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_publish_the_record_will_refuse_is_checked_no_further_so_nothing_tells_what_is_behind_a_wall() {
        let s = setup("publish-walled", |_| {}).await;
        let member = Actor::Member { member: s.owner.clone() };
        let ours = page_row(&s).await.project.unwrap();
        // A sealed project, and another open one with a page of its own.
        let project = |name: &str| Command::ProjectCreate(serde_json::from_value(json!({ "name": name })).unwrap());
        let sealed: ProjectId = created(&s.record.apply(Envelope::new("sealed", member.clone(), project("Client books"))).await.unwrap().output).parse().unwrap();
        let other: ProjectId = created(&s.record.apply(Envelope::new("other", member.clone(), project("Other"))).await.unwrap().output).parse().unwrap();
        let compartment = Command::CompartmentCreate(pill_proto::command::CompartmentCreate { id: None, name: "Client".into(), sealed: true });
        let compartment: pill_proto::CompartmentId = created(&s.record.apply(Envelope::new("compartment", member.clone(), compartment)).await.unwrap().output).parse().unwrap();
        let seal = Command::ProjectSetCompartment(pill_proto::command::ProjectSetCompartment { project: sealed.clone(), compartment: Some(compartment) });
        s.record.apply(Envelope::new("seal", member.clone(), seal)).await.unwrap();
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let mut theirs = Command::SidebarPageUpsert(SidebarPageUpsert { project: Some(other.clone()), slug: Some("theirs".into()), title: Some("Theirs".into()), html: Some(READY.into()), ..Default::default() });
        let staged = crate::sidebar_pages::prepare(&pages, &member, &HashSet::new(), &mut theirs).unwrap();
        let theirs = match s.record.apply(Envelope::new("theirs", member.clone(), theirs)).await.unwrap().output {
            Output::SidebarPage { id, .. } => id,
            other => panic!("{other:?}"),
        };
        staged.commit().unwrap();
        // A workspace-wide secret: kept, named by nothing, so any open
        // project's work may use it and a sealed one's may not.
        Keys::open(&s.dir.join("keys.db"), &s.dir.join("local.key")).unwrap().put_secret("wide", "wide_value_never_said", 1).unwrap();
        let agent = thread_in(&s, &ours).await;
        let action = |secret: &str| SidebarPageAction { name: "prs".into(), script: Some(SCRIPT.into()), target_node: Some(s.node.clone()), dataset: Some("prs".into()), secret_refs: [("K".to_owned(), secret.to_owned())].into(), ..Default::default() };
        // A thread of one project naming a sealed one, an open one or one
        // not there, or a page of another: nothing is checked ahead (no
        // secret's reach told, nothing sent to a machine), and the record
        // refuses it: any other project in the same words, so none tells
        // which it is, and the page as not there.
        let missing: ProjectId = "prj_01M9A5T4XQ0S44Q5BAK8ENDVZC".parse().unwrap();
        let to = |project: &ProjectId| SidebarPageUpsert { project: Some(project.clone()), slug: Some("books".into()), title: Some("Books".into()), html: Some(READY.into()), actions: Some(vec![action("wide")]), ..Default::default() };
        let mut said = Vec::new();
        for (key, up) in [
            ("walled-sealed", to(&sealed)),
            ("walled-open", to(&other)),
            ("walled-missing", to(&missing)),
            ("walled-page", SidebarPageUpsert { page: Some(theirs.clone()), actions: Some(vec![action("not-kept")]), ..Default::default() }),
        ] {
            let mut up = Command::SidebarPageUpsert(up);
            let staged = crate::sidebar_pages::prepare(&pages, &agent, &HashSet::new(), &mut up).unwrap();
            before_publish(Some(&s.actions), &s.record, &agent, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap();
            assert_eq!(s.link.calls(), 0, "{key}: nothing reached a machine");
            said.push(s.record.apply(Envelope::new(key, agent.clone(), up)).await.map(|_| ()).unwrap_err());
        }
        assert!(matches!(said[0], pill_proto::Rejected::NotAllowed { .. }), "{said:?}");
        assert!(said[0] == said[1] && said[0] == said[2], "sealed, open and missing are told alike: {said:?}");
        assert!(matches!(&said[3], pill_proto::Rejected::NotFound { row } if row.kind == pill_proto::RowKind::SidebarPage), "{said:?}");
        // A thread's chosen id, on a new slug: checked no further either (no
        // secret's name told back, nothing sent to a machine), and the
        // record refuses the id itself.
        let chosen: SidebarPageId = "spg_01M9A5T4XQ0S44Q5BAK8ENDVZC".parse().unwrap();
        let mut up = Command::SidebarPageUpsert(SidebarPageUpsert { id: Some(chosen), slug: Some("mine".into()), title: Some("Mine".into()), html: Some(READY.into()), actions: Some(vec![action("not-kept")]), ..Default::default() });
        let staged = crate::sidebar_pages::prepare(&pages, &agent, &HashSet::new(), &mut up).unwrap();
        before_publish(Some(&s.actions), &s.record, &agent, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap();
        assert_eq!(s.link.calls(), 0, "a thread's chosen id: nothing reached a machine");
        match s.record.apply(Envelope::new("chosen", agent.clone(), up)).await {
            Err(refused) => assert_eq!(refused, pill_proto::Rejected::invalid(pill_record::CHOSEN_ID_REFUSED)),
            other => panic!("a thread's chosen id: {other:?}"),
        }
        // The member's chosen id already taken (another page's), on a new
        // slug: checked no further, and the record refuses it as taken.
        let taken = SidebarPageUpsert { id: Some(theirs.clone()), project: Some(ours.clone()), slug: Some("fresh".into()), title: Some("Fresh".into()), html: Some(READY.into()), actions: Some(vec![action("not-kept")]), ..Default::default() };
        let mut up = Command::SidebarPageUpsert(taken.clone());
        let staged = crate::sidebar_pages::prepare(&pages, &member, &HashSet::new(), &mut up).unwrap();
        before_publish(Some(&s.actions), &s.record, &member, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap();
        assert_eq!(s.link.calls(), 0, "a member's taken id: nothing reached a machine");
        match s.record.apply(Envelope::new("taken", member.clone(), up)).await {
            Err(pill_proto::Rejected::Exists { .. }) => {}
            other => panic!("a member's taken id: {other:?}"),
        }
        // Without the id, the member's same publish is checked, as any.
        let mut up = Command::SidebarPageUpsert(SidebarPageUpsert { id: None, ..taken });
        let staged = crate::sidebar_pages::prepare(&pages, &member, &HashSet::new(), &mut up).unwrap();
        let why = before_publish(Some(&s.actions), &s.record, &member, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap_err().to_string();
        assert!(why.contains("not-kept"), "{why}");
        // The same publish the record takes is checked: a secret not kept is
        // refused, naming it.
        let mut up = Command::SidebarPageUpsert(SidebarPageUpsert { slug: Some("mine".into()), title: Some("Mine".into()), html: Some(READY.into()), actions: Some(vec![action("not-kept")]), ..Default::default() });
        let staged = crate::sidebar_pages::prepare(&pages, &agent, &HashSet::new(), &mut up).unwrap();
        let why = before_publish(Some(&s.actions), &s.record, &agent, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap_err().to_string();
        assert!(why.contains("not-kept"), "{why}");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn an_unchanged_action_of_a_draft_or_a_page_named_by_slug_is_not_preflighted_again() {
        let s = setup("publish-had", |_| {}).await;
        let member = Actor::Member { member: s.owner.clone() };
        let project = page_row(&s).await.project.unwrap();
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let prs = |timeout: Option<u32>| SidebarPageAction { name: "prs".into(), script: Some(SCRIPT.into()), target_node: Some(s.node.clone()), dataset: Some("prs".into()), timeout_ms: timeout, ..Default::default() };
        // A draft, published with its action.
        let mut draft = Command::SidebarPageUpsert(SidebarPageUpsert {
            project: Some(project.clone()),
            slug: Some("draft".into()),
            title: Some("Draft".into()),
            html: Some(READY.into()),
            status: Some(SidebarPageStatus::Draft),
            actions: Some(vec![prs(None)]),
            ..Default::default()
        });
        let staged = crate::sidebar_pages::prepare(&pages, &member, &HashSet::new(), &mut draft).unwrap();
        let id = match s.record.apply(Envelope::new("draft", member.clone(), draft)).await.unwrap().output {
            Output::SidebarPage { id, .. } => id,
            other => panic!("{other:?}"),
        };
        staged.commit().unwrap();
        let (on, who, at) = (&pages, &member, &s);
        let publish = move |up: SidebarPageUpsert| async move {
            let mut up = Command::SidebarPageUpsert(up);
            let staged = crate::sidebar_pages::prepare(on, who, &HashSet::new(), &mut up).unwrap();
            before_publish(Some(&at.actions), &at.record, who, &pill_proto::Shown::Unsaid, &up, &staged).await.unwrap();
        };
        // Published again as it is, by its id or by its slug: not checked again.
        publish(SidebarPageUpsert { page: Some(id.clone()), actions: Some(vec![prs(None)]), ..Default::default() }).await;
        publish(SidebarPageUpsert { project: Some(project.clone()), slug: Some("draft".into()), actions: Some(vec![prs(None)]), ..Default::default() }).await;
        assert_eq!(s.link.calls(), 0, "unchanged: not preflighted again");
        // Changed: checked on its machine.
        publish(SidebarPageUpsert { project: Some(project), slug: Some("draft".into()), actions: Some(vec![prs(Some(31_000))]), ..Default::default() }).await;
        assert_eq!(s.link.calls(), 1);
        assert!(s.link.sent.lock().unwrap()[0].preflight);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_schedules_run_is_noted_again_when_its_closure_changes_and_a_gone_views_keys_go() {
        use pill_proto::EventKind;
        let s = setup("schedule-renote", |a| a.schedule_ms = Some(60_000)).await;
        let puts = || events(&s, EventKind::SidebarPageDatasetPut);
        s.actions.tick().await;
        until_with(puts, |put| *put >= 1).await;
        s.clock.advance(61_000);
        s.actions.tick().await;
        until_with(puts, |put| *put >= 2).await;
        assert_eq!(events(&s, EventKind::SidebarPageActionRan).await, 1);
        // The owner publishes it changed: a new closure, approved by them.
        republish_as(&s, Actor::Member { member: s.owner.clone() }, |a| a.timeout_ms = Some(31_000)).await;
        s.clock.advance(61_000);
        s.actions.tick().await;
        until_with(puts, |put| *put >= 3).await;
        assert_eq!(events(&s, EventKind::SidebarPageActionRan).await, 2, "a new closure is noted at once");
        {
            let state = s.actions.state();
            assert_eq!((state.noted.len(), state.scheduled.len()), (1, 1));
        }
        // The view is deleted: what the hub kept of it goes on the next tick.
        let delete = Command::SidebarPageDelete(pill_proto::SidebarPageOn { page: s.page.clone() });
        s.record.apply(Envelope::new("delete", Actor::Member { member: s.owner.clone() }, delete)).await.unwrap();
        s.actions.tick().await;
        let state = s.actions.state();
        assert_eq!((state.noted.len(), state.scheduled.len()), (0, 0));
        drop(state);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn one_slow_machine_never_drops_what_the_other_actions_preflights_found() {
        let s = setup("preflight-slow", |_| {}).await;
        let row = page_row(&s).await;
        // Another action, its script not kept on this hub: it fails at once.
        let broken = SidebarPageAction { name: "broken".into(), script_sha256: format!("sha256:{}", "a".repeat(64)), closure_sha256: format!("sha256:{}", "b".repeat(64)), target_node: Some(s.node.clone()), ..Default::default() };
        let both = SidebarPage { actions: vec![row.action("prs").unwrap().clone(), broken], ..row };
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        // The machine never answers `prs`'s preflight.
        let held = s.link.hold.clone().acquire_many_owned(1_000).await.unwrap();
        let started = std::time::Instant::now();
        let report = s.actions.preflight_within(&both, None, &|a| pages.script(&a.script_sha256), &|_| false, Duration::from_millis(300)).await;
        assert!(started.elapsed() < Duration::from_secs(5), "held to its budget");
        assert_eq!(report["ok"], false, "{report}");
        let of = |name: &str| report["actions"].as_array().unwrap().iter().find(|a| a["action"] == name).cloned().unwrap_or_else(|| panic!("{name} dropped: {report}"));
        // The failure found at once is kept, not dropped with the slow one.
        assert!(of("broken")["checks"].as_array().unwrap().iter().any(|c| c["check"] == "script" && c["ok"] == false), "{report}");
        // The slow one keeps its own checks, and is "not checked yet".
        let slow = of("prs");
        let checks = slow["checks"].as_array().unwrap();
        assert!(checks.iter().any(|c| c["check"] == "closure" && c["ok"] == true), "{slow}");
        assert!(checks.iter().any(|c| c["check"] == "node" && c["ok"] == true && c["detail"].as_str().unwrap().contains("not checked yet")), "{slow}");
        drop(held);
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_frequent_schedule_is_noted_quietly_and_a_members_run_always() {
        use pill_proto::EventKind;
        let s = setup("schedule-quiet", |a| a.schedule_ms = Some(60_000)).await;
        let puts = || events(&s, EventKind::SidebarPageDatasetPut);
        // Its first run: marked under way (nothing to serve yet), and noted.
        s.actions.tick().await;
        until_with(puts, |put| *put >= 1).await;
        assert_eq!(events(&s, EventKind::SidebarPageActionRan).await, 1);
        assert_eq!(events(&s, EventKind::SidebarPageRefresh).await, 1);
        // Each minute after: filled again, but neither marked nor noted.
        for n in 2..=4 {
            s.clock.advance(61_000);
            s.actions.tick().await;
            until_with(puts, |put| *put >= n).await;
            assert_eq!(events(&s, EventKind::SidebarPageDatasetPut).await, n);
        }
        assert_eq!(s.link.calls(), 4);
        assert_eq!(events(&s, EventKind::SidebarPageActionRan).await, 1, "one note for a run of the same closure");
        assert_eq!(events(&s, EventKind::SidebarPageRefresh).await, 1);
        // A member's run is marked and noted, every time.
        s.actions.run(&s.page, "prs", json!({}), Asker::Member(s.owner.clone()), &Shown::Unsaid).await.unwrap();
        assert_eq!(events(&s, EventKind::SidebarPageActionRan).await, 2);
        assert_eq!(events(&s, EventKind::SidebarPageRefresh).await, 2);
        // An hour on, the schedule's run is noted again.
        s.clock.advance(SCHEDULED_NOTE_EVERY);
        s.actions.tick().await;
        until_with(puts, |put| *put >= 6).await;
        assert_eq!(events(&s, EventKind::SidebarPageActionRan).await, 3);
        // A failure is kept as any: in the dataset and the diagnostics.
        s.link.answers(PageActionResult { ok: false, exit_code: Some(2), ..ok_with("") });
        s.clock.advance(61_000);
        s.actions.tick().await;
        until_with(puts, |put| *put >= 7).await;
        assert_eq!(dataset(&s).await.state, SidebarPageDatasetState::Failed);
        let page = s.page.clone();
        let diagnostics = s.record.read(move |store| Ok(store.sidebar_page_diagnostics(&Actor::Hub, &page, 0))).await.unwrap().unwrap();
        assert!(diagnostics["errors"][0]["message"].as_str().unwrap().contains("exited 2"), "{diagnostics}");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    /// Track 3 follow-up (Review 2 R-2): a view's action is given hub
    /// secrets by the same rules as a job's and a routine's
    /// (`routines::secret_env`): never one the hub keeps for itself (by its
    /// name: an API provider's, an account's; or one it chose and kept: a
    /// sandbox provider's, a channel's, a Git account's), and one beyond the
    /// view's project's reach is refused word for word as one not kept, so
    /// no view learns what a wall keeps from it. Nothing reaches the machine.
    #[tokio::test]
    async fn an_actions_hub_secrets_follow_the_job_rules_with_no_reach_oracle() {
        let s = setup("secrets-parity", |_| {}).await;
        let keys = Keys::open(&s.dir.join("keys.db"), &s.dir.join("local.key")).unwrap();
        let project = page_row(&s).await.project;
        let other: ProjectId = match s.record.apply(Envelope::new("other", Actor::Member { member: s.owner.clone() }, Command::ProjectCreate(serde_json::from_value(json!({ "name": "Client S" })).unwrap()))).await.unwrap().output {
            Output::Created { row } => row.id.parse().unwrap(),
            other => panic!("{other:?}"),
        };
        for name in ["sandbox:boat.dev", "channel:old-line:token", "git:github.com:octo"] {
            keys.put_hub_secret(name, "hub-owned-value-0123456789", 1).unwrap();
        }
        keys.put_secret_owned("other-own", "other-project-value-0123456789", 1, &crate::keys::SecretOwner::Project(other)).unwrap();
        let given = |name: &str| SidebarPageAction { secret_refs: [("T".to_owned(), name.to_owned())].into(), ..Default::default() };
        for name in ["sandbox:boat.dev", "channel:old-line:token", "git:github.com:octo", "api:openai", "account:anthropic"] {
            // Named bare, or as the hub's (`hub:<name>`): the same secret.
            for named in [name.to_owned(), format!("hub:{name}")] {
                let why = s.actions.secrets(project.as_ref(), &given(&named)).await.unwrap_err();
                assert!(why.contains(&format!("`{name}` is a secret the hub keeps for itself")), "{named}: {why}");
                assert!(!why.contains("hub-owned-value"), "{why}");
            }
        }
        let beyond = s.actions.secrets(project.as_ref(), &given("other-own")).await.unwrap_err();
        let missing = s.actions.secrets(project.as_ref(), &given("never-kept")).await.unwrap_err();
        assert_eq!(beyond.replace("other-own", "X"), missing.replace("never-kept", "X"), "beyond its reach reads as not kept");
        assert!(!beyond.contains("other-project-value"), "{beyond}");
        assert_eq!(s.link.calls(), 0, "nothing reached the machine");
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[tokio::test]
    async fn a_preflight_reports_each_check_and_runs_nothing() {
        let s = setup("preflight", |_| {}).await;
        s.link.answers(PageActionResult { ok: false, checks: vec![PageActionCheck { check: "uv".into(), ok: false, detail: "`uv` is not on this node's PATH".into() }], ..ok_with("") });
        let row = page_row(&s).await;
        let pages = SidebarPages::new(s.dir.join("sidebar_pages"));
        let report = s.actions.preflight(&row, None, &|a| pages.script(&a.script_sha256), &|_| false).await;
        assert_eq!(report["ok"], false, "{report}");
        let checks = report["actions"][0]["checks"].as_array().unwrap();
        assert!(checks.iter().any(|c| c["check"] == "closure" && c["ok"] == true), "{report}");
        assert!(checks.iter().any(|c| c["check"] == "uv" && c["ok"] == false), "{report}");
        assert!(s.link.sent.lock().unwrap()[0].preflight, "sent as a preflight");
        assert!(dataset(&s).await.last_attempt.is_none(), "nothing ran");
        // Away: let through, saying so.
        s.link.online.lock().unwrap().clear();
        let away = s.actions.preflight(&row, Some("prs"), &|a| pages.script(&a.script_sha256), &|_| false).await;
        assert_eq!(away["ok"], true, "{away}");
        let _ = std::fs::remove_dir_all(&s.dir);
    }
}
