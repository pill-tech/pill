//! The feed's own copy of the rows clients hold.
//!
//! The feed is the record's first client. It reads each collection whole
//! once, when it starts, and after that reads what changed every time the
//! revision moves. Every client is served from this copy: a client with
//! nothing is sent it, a client some revisions behind is sent the rows that
//! changed since, and every connected client is sent each batch of changes
//! as the copy takes it. So fifty clients cost the record one read, not
//! fifty.
//!
//! Each row is kept as the JSON it is sent as, made once. Beside the rows
//! the copy keeps the few facts the choice of warm threads is made from.
//!
//! A row that left a collection stays as a marker, so a client that was
//! away can be told it went. A row has one marker at most, for the last
//! time it left, and none once it is back (the row as it is now says
//! more), so the markers are bounded by the rows that left, never by how
//! far the revision moved: a phone asleep for a day behind half a million
//! revisions that touched two hundred threads is sent those two hundred.
//! The copy knows these markers only from the revision it started at (the
//! `floor`), which moves on only when the oldest marker is let go past the
//! bound; a client behind that is answered from the record instead.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use bytes::Bytes;
use pill_proto::client::{slim_thread, Have, ThreadPageBucket};
use pill_proto::reads::ThreadSearchKind;
use pill_proto::{
    seen_key, Actor, AnyRow, AskId, Change, Holder, IntegrationRequestId, IntegrationRequestState, ItemId, Job, JobId, MemberId, MemberRole, Millis, NoticeId, OutcomeId,
    ProjectId, ProjectRole, ProjectState, Rank, ReactionScope, Revision, Role, RowKind, RowRef, Scope, SeenList, SyncCollection, ParentAs, Thread,
    ThreadId, ThreadOrigin, ThreadState, WakeId, WakeState, WakeTarget,
};
use pill_proto::ids::{ContactId, RoleId, RoutineId};

use crate::codec::{pack, Packing};
use crate::needs::RevGap;

/// The place of a collection in the copy.
pub(crate) fn index(collection: SyncCollection) -> usize {
    match collection {
        SyncCollection::Core => 0,
        SyncCollection::Open => 1,
        SyncCollection::Threads => 2,
    }
}

/// The collection a kind of row is in, if clients hold it at all.
pub(crate) fn collection_of(kind: RowKind) -> Option<usize> {
    static BY_KIND: OnceLock<HashMap<RowKind, usize>> = OnceLock::new();
    BY_KIND
        .get_or_init(|| {
            let mut by_kind = HashMap::new();
            for collection in SyncCollection::ALL {
                for kind in collection.kinds() {
                    by_kind.insert(*kind, index(collection));
                }
            }
            by_kind
        })
        .get(&kind)
        .copied()
}

/// The most Home threads at rest a first screen is sent ([`Mirror::first_threads`]).
pub(crate) const FIRST_HOME_MOST: usize = 200;
/// The most of a project's discussions at rest a first screen is sent.
pub(crate) const FIRST_PROJECT_MOST: usize = 500;

/// A client with a working set (`working_set`) is sent at most so many
/// listed discussions of the place on screen at rest ([`Mirror::working_set_of`]),
pub(crate) const WORKING_SET_ACTIVE_PLACE_MOST: usize = 150;
/// so many of Home's when Home is not on screen,
pub(crate) const WORKING_SET_HOME_MOST: usize = 25;
/// so many of every other project's (each not archived),
pub(crate) const WORKING_SET_OTHER_PLACE_MOST: usize = 10;
/// the latest so many notices,
pub(crate) const WORKING_SET_NOTICES_MOST: usize = 100;
/// and of the notices it has not seen past those, so many at most.
pub(crate) const WORKING_SET_UNREAD_NOTICES_CAP: usize = 500;
/// Of the jobs of other threads that wake a thread it holds and have ended,
/// it is sent the newest so many: as many as the record gives the copy of a
/// thread's own (`JOBS_HELD`), which bounds those that wake it not at all (a
/// coordinator may be woken by every worker's).
pub(crate) const WORKING_SET_WAKING_JOBS_MOST: usize = 20;

/// What the choice of warm threads needs to know of a thread.
#[derive(Clone, Debug)]
pub(crate) struct ThreadFacts {
    pub project: Option<ProjectId>,
    pub state: ThreadState,
    pub last_at: Option<Millis>,
    /// A discussion with the project's Hive: the member or the hub opened
    /// it in its project. Hive is every such discussion, not one thread.
    pub discussion: bool,
    pub created: Revision,
    /// How a list orders it (`THREAD_ORDER` in the client's `lists.ts`):
    /// pinned first, then the member's order, then the last one bumped,
    /// then newest first ([`ThreadFacts::listed_order`]).
    pub pinned: bool,
    pub rank: Option<Rank>,
    pub bumped_rev: Option<Revision>,
    /// A list shows it (the app's `listedThread`): not a hidden check-in,
    /// a worker the hub dispatched, a routine's run that is not listed,
    /// nor a helper of another thread.
    pub listed: bool,
    /// Its harness holds background work now (commands or tool calls left
    /// running, or agents of its own): it is not at rest, whatever its state.
    pub holds_work: bool,
    /// It waits in the background on helpers it handed work to
    /// (`waits_on_helpers`), or on its helpers with no end
    /// (`helper_wait_indefinite`). Parked or asleep, it is still not at rest:
    /// a list's Waiting section shows it, when the list shows it at all
    /// (`listed`).
    pub waiting: bool,
    /// Its title, lower-cased, as a page's `query` reads it: made again
    /// each time the row comes (a rename).
    pub title_lower: String,
    /// A check-in the hub opened for itself, hidden from every list.
    pub hidden_hub: bool,
    /// The line and contact a channel began it with.
    pub channel_origin: Option<(String, ContactId)>,
    /// The contact and line of the Assistant's session with a person (never
    /// their linked agent's).
    pub assistant_contact: Option<(ContactId, String)>,
    /// The routine that opened it.
    pub routine: Option<RoutineId>,
    /// The thread that started it.
    pub origin_thread: Option<ThreadId>,
    /// What a hub's worker reacts to (`origin.scope`): a page's `outcome`
    /// reads it.
    pub hub_scope: Option<ReactionScope>,
    /// The outcomes it is linked to.
    pub outcomes: Vec<OutcomeId>,
    /// The role it runs in.
    pub role: Option<RoleId>,
    /// A helper of another thread.
    pub is_helper: bool,
    /// Another thread began it and holds it still (a helper or a handoff).
    pub has_parent: bool,
    /// A Hive discussion the member made theirs ([`pill_proto::Thread::members_discussion`]).
    pub members_discussion: bool,
    /// The member opened it.
    pub member_origin: bool,
}

/// How a list orders its threads: pinned, rank, last bumped, newest made, id.
type ListedOrder<'a> = (Reverse<bool>, &'a Option<Rank>, Reverse<Option<Revision>>, Reverse<Revision>, &'a ThreadId);

impl ThreadFacts {
    /// Its place in a list, as the client's `THREAD_ORDER` sorts it.
    fn listed_order<'a>(&'a self, thread: &'a ThreadId) -> ListedOrder<'a> {
        (Reverse(self.pinned), &self.rank, Reverse(self.bumped_rev), Reverse(self.created), thread)
    }
}

/// What a page's `search_kind` needs to know of a role.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RoleFacts {
    /// A project's Hive.
    pub is_hive: bool,
    /// A role of the whole workspace, not of one project.
    pub is_workspace: bool,
}

/// Whether a thread is one of a project's Discussions as the app lists
/// them, as `threads.search` tells them apart (`thread_search::is_discussion`
/// in the hub, `isSearchDiscussion` in the app): never a hidden check-in, a
/// routine's run or a helper; Hive's (or of no role) when it is the
/// member's own; or a member's own thread under a workspace role, with no
/// outcomes.
pub(crate) fn is_search_discussion(facts: &ThreadFacts, roles: &HashMap<RoleId, RoleFacts>) -> bool {
    if facts.project.is_none() || facts.hidden_hub || facts.routine.is_some() || facts.is_helper {
        return false;
    }
    let role = facts.role.as_ref().and_then(|id| roles.get(id));
    let hive = facts.role.is_none() || role.is_some_and(|r| r.is_hive);
    if hive && facts.members_discussion {
        return true;
    }
    facts.member_origin && facts.outcomes.is_empty() && role.is_some_and(|r| r.is_workspace)
}

/// What the copy keeps of a thread ([`ThreadFacts`]).
fn thread_facts(thread: &Thread) -> ThreadFacts {
    ThreadFacts {
        project: thread.project.clone(),
        state: thread.state,
        last_at: thread.last_at,
        // A hub's hidden check-in is never a project's
        // discussion; one of the same name from before they
        // were hidden is.
        // A project's setup discussion is the member's from the start,
        // whoever made the project.
        discussion: thread.project.is_some()
            && (thread.project_setup || match &thread.origin {
                ThreadOrigin::Member { .. } => true,
                // A worker the hub started on an item is a task.
                ThreadOrigin::Hub { hidden, .. } => !hidden && !thread.origin.is_dispatched_worker(),
                _ => false,
            }),
        created: thread.created_rev,
        pinned: thread.pinned,
        rank: thread.rank.clone(),
        bumped_rev: thread.bumped_rev,
        listed: !thread.origin.is_hidden_hub()
            && !thread.origin.is_dispatched_worker()
            && !matches!(thread.origin, ThreadOrigin::Routine { listed: false, .. })
            && !thread.parent.as_ref().is_some_and(|parent| parent.parent_as == ParentAs::Helper),
        holds_work: thread.holds_work,
        waiting: !thread.waits_on_helpers.is_empty() || thread.helper_wait_indefinite,
        title_lower: thread.title.to_lowercase(),
        hidden_hub: thread.origin.is_hidden_hub(),
        channel_origin: match &thread.origin {
            ThreadOrigin::Channel { channel, contact } => Some((channel.clone(), contact.clone())),
            _ => None,
        },
        assistant_contact: thread
            .assistant
            .as_ref()
            .filter(|session| !session.agent)
            .map(|session| (session.contact_id.clone(), session.line.clone())),
        routine: match &thread.origin {
            ThreadOrigin::Routine { routine, .. } => Some(routine.clone()),
            _ => None,
        },
        origin_thread: match &thread.origin {
            ThreadOrigin::Thread { thread } => Some(thread.clone()),
            _ => None,
        },
        hub_scope: thread.origin.hub_scope().cloned(),
        outcomes: thread.outcomes.clone(),
        role: thread.role.clone(),
        is_helper: thread.parent.as_ref().is_some_and(|parent| parent.parent_as == ParentAs::Helper),
        has_parent: thread.parent.is_some(),
        members_discussion: thread.members_discussion(),
        member_origin: matches!(thread.origin, ThreadOrigin::Member { .. }),
    }
}

/// What the copy keeps of a role ([`RoleFacts`]).
fn role_facts(role: &Role) -> RoleFacts {
    RoleFacts { is_hive: role.project_role == Some(ProjectRole::Hive), is_workspace: matches!(role.scope, Scope::Workspace) }
}

/// How a page's `search_kind` reads a thread, from its row and the roles:
/// none for a hidden check-in. The same as the hub's `threads.search`
/// (`thread_search::kind_of`), which a test there holds it to.
pub fn search_kind_of(thread: &Thread, roles: &HashMap<RoleId, Role>) -> Option<ThreadSearchKind> {
    let facts = thread_facts(thread);
    if facts.hidden_hub {
        return None;
    }
    let roles: HashMap<RoleId, RoleFacts> = roles.iter().map(|(id, role)| (id.clone(), role_facts(role))).collect();
    Some(if is_search_discussion(&facts, &roles) { ThreadSearchKind::Discussions } else { ThreadSearchKind::Threads })
}

/// What a page of threads is narrowed by
/// ([`pill_proto::client::THREADS_PAGE_FILTERS_FEATURE`]): each one given
/// must hold. None given, the page is the bucket's, as before.
#[derive(Clone, Debug, Default)]
pub(crate) struct ThreadsPageFilters<'a> {
    /// Lower-cased and trimmed; never empty.
    pub query: Option<String>,
    pub hidden_hub: Option<bool>,
    pub contact: Option<&'a ContactId>,
    pub channel: Option<&'a str>,
    pub routine: Option<&'a RoutineId>,
    pub origin_thread: Option<&'a ThreadId>,
    /// Scopes ([`pill_proto::client::THREADS_PAGE_SCOPES_FEATURE`]): the
    /// hub's workers that bear on this outcome, its parts or their tasks,
    pub outcome: Option<&'a OutcomeId>,
    /// and the Discussions, or every other thread, as search reads them.
    pub search_kind: Option<ThreadSearchKind>,
}

/// What a page's scopes are read against, made once a page: the outcome
/// asked and its parts at any depth, and the copy's items and roles.
pub(crate) struct ScopeFacts<'m> {
    outcomes: Option<HashSet<OutcomeId>>,
    items: &'m HashMap<ItemId, ItemFacts>,
    roles: &'m HashMap<RoleId, RoleFacts>,
}

impl<'a> ThreadsPageFilters<'a> {
    /// The filters a page asks for, or why the page is refused: a `query`
    /// past [`pill_proto::client::THREADS_PAGE_QUERY_MAX`] characters once
    /// trimmed.
    pub fn read(
        query: Option<&str>,
        hidden_hub: Option<bool>,
        contact: Option<&'a ContactId>,
        channel: Option<&'a str>,
        routine: Option<&'a RoutineId>,
        origin_thread: Option<&'a ThreadId>,
    ) -> Result<Self, String> {
        let query = match query.map(str::trim).filter(|q| !q.is_empty()) {
            Some(q) if q.chars().count() > pill_proto::client::THREADS_PAGE_QUERY_MAX => {
                return Err(format!("a query of threads is {} characters at most", pill_proto::client::THREADS_PAGE_QUERY_MAX));
            }
            Some(q) => Some(q.to_lowercase()),
            None => None,
        };
        Ok(Self { query, hidden_hub, contact, channel, routine, origin_thread, outcome: None, search_kind: None })
    }

    /// With the scopes a page asks for too.
    pub fn scoped(self, outcome: Option<&'a OutcomeId>, search_kind: Option<ThreadSearchKind>) -> Self {
        Self { outcome, search_kind, ..self }
    }

    /// Whether a thread holds to every filter given.
    fn holds(&self, facts: &ThreadFacts, scopes: &ScopeFacts<'_>) -> bool {
        if let Some(q) = &self.query {
            if !facts.title_lower.contains(q.as_str()) {
                return false;
            }
        }
        if let Some(hidden) = self.hidden_hub {
            if facts.hidden_hub != hidden {
                return false;
            }
        }
        if self.contact.is_some() || self.channel.is_some() {
            // A contact's conversations are never a routine's runs, nor a
            // thread a conversation began (a helper, a handoff, or one whose
            // parent went): those carry its tag only to stay apart from work.
            // Both given, the same source says both.
            if self.contact.is_some() && (facts.routine.is_some() || facts.has_parent || facts.origin_thread.is_some()) {
                return false;
            }
            let from_channel = facts.channel_origin.as_ref().is_some_and(|(channel, contact)| {
                self.contact.is_none_or(|c| c == contact) && self.channel.is_none_or(|l| l == channel)
            });
            let from_assistant = facts.assistant_contact.as_ref().is_some_and(|(contact, line)| {
                self.contact.is_none_or(|c| c == contact) && self.channel.is_none_or(|l| l == line)
            });
            if !from_channel && !from_assistant {
                return false;
            }
        }
        if let Some(routine) = self.routine {
            if facts.routine.as_ref() != Some(routine) {
                return false;
            }
        }
        if let Some(thread) = self.origin_thread {
            if facts.origin_thread.as_ref() != Some(thread) {
                return false;
            }
        }
        if let Some(outcomes) = &scopes.outcomes {
            let bears = match &facts.hub_scope {
                Some(ReactionScope::Outcome { outcome }) => outcomes.contains(outcome),
                // A task's worker is linked to its task's outcome; an open
                // task's outcome is read too, for one linked before it moved.
                Some(ReactionScope::Item { item }) => {
                    facts.outcomes.iter().any(|o| outcomes.contains(o))
                        || scopes.items.get(item).and_then(|i| i.outcome.as_ref()).is_some_and(|o| outcomes.contains(o))
                }
                Some(ReactionScope::Project { .. }) | None => false,
            };
            if !bears {
                return false;
            }
        }
        if let Some(kind) = self.search_kind {
            // A hidden check-in is neither (`thread_search::kind_of`).
            if facts.hidden_hub {
                return false;
            }
            let discussion = is_search_discussion(facts, scopes.roles);
            if discussion != (kind == ThreadSearchKind::Discussions) {
                return false;
            }
        }
        true
    }
}

/// What a working set and a page of items need to know of an open item.
#[derive(Clone, Debug)]
pub(crate) struct ItemFacts {
    pub project: Option<ProjectId>,
    pub outcome: Option<OutcomeId>,
    pub rank: Rank,
    pub created: Revision,
    /// The thread that holds its claim, while it is owed.
    pub claim: Option<ThreadId>,
    /// Said to be stuck, while it is owed.
    pub stuck: bool,
    /// Held by a member (on them, not an agent), while it is owed.
    pub held_by_member: bool,
}

impl ItemFacts {
    /// Whether a working set holds it whatever place is on screen: claimed,
    /// stuck, or on a member. A project's page says how many of each there
    /// are from the rows held alone, so a device opened on another place
    /// must not lack one.
    fn held_anywhere(&self) -> bool {
        self.claim.is_some() || self.stuck || self.held_by_member
    }

    /// The project whose "Other" it is in: a project's item in no outcome.
    fn other_of(&self) -> Option<&ProjectId> {
        self.project.as_ref().filter(|_| self.outcome.is_none())
    }
}

/// What a working set needs to know of a job.
#[derive(Clone, Debug)]
pub(crate) struct JobFacts {
    pub thread: ThreadId,
    /// The thread its end wakes.
    pub notify_thread: Option<ThreadId>,
    pub created: Revision,
    /// The revision by which it had ended; none while it is under way
    /// (queued or running). Exact when the copy saw it end, else the
    /// revision its row was at when the copy first took it, which is never
    /// earlier: a job that may have been under way at a revision is never
    /// taken for one that had ended by it.
    pub ended: Option<Revision>,
}

impl JobFacts {
    /// The facts of a job's row, given those of the row before it.
    fn of(job: &Job, was: Option<&JobFacts>) -> JobFacts {
        let ended = job.state.ended().then(|| was.and_then(|was| was.ended).unwrap_or(job.rev));
        JobFacts { thread: job.thread.clone(), notify_thread: job.notify_thread.clone(), created: job.created_rev, ended }
    }

    fn live(&self) -> bool {
        self.ended.is_none()
    }

    /// The threads it is a job of: its own, and the one its end wakes.
    fn threads(&self) -> impl Iterator<Item = &ThreadId> {
        std::iter::once(&self.thread).chain(self.notify_thread.as_ref().filter(|thread| **thread != self.thread))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct AskFacts {
    pub thread: Option<ThreadId>,
    /// The item it is about, when it is about one.
    pub item: Option<ItemId>,
    pub rev: Revision,
}

/// What a working set needs to know of a notice.
#[derive(Clone, Debug)]
pub(crate) struct NoticeFacts {
    pub project: Option<ProjectId>,
    pub at: Millis,
    pub rev: Revision,
    pub created: Revision,
    /// The thread that posted it, else (the hub's, a member's) the one it
    /// is about: a list of notices names its project through it.
    pub thread: Option<ThreadId>,
    /// The Inbox lists it ([`notice_listed`]): a working set and a page of
    /// notices hold only these.
    pub listed: bool,
}

/// Whether the Inbox lists a notice (the app's `listedNotice`): one not
/// past, of anyone but the hub, or the hub's for the member
/// (`for_member`). The hub's own operational alerts stay out, so they never
/// take a listed notice's place in a working set, count in a page's total,
/// nor are pushed to a device as a new notice. The one rule for the feed's
/// copy, its catch-ups and the hub's pushes.
// Keep in sync with the client's listedNotice (rowAnswer.ts): widened with itm_01M9KXY0DS's `Notice::for_member`.
pub fn notice_listed(notice: &pill_proto::Notice) -> bool {
    !notice.past && (!matches!(notice.from, Actor::Hub) || notice.for_member)
}

#[derive(Clone, Debug)]
pub(crate) struct ProjectFacts {
    pub state: ProjectState,
    pub rank: Rank,
}

/// Which of the facts a row is behind, so they go when the row does.
#[derive(Clone, Debug)]
pub(crate) enum Fact {
    Thread(ThreadId),
    Outcome(OutcomeId),
    Role(RoleId),
    Ask(AskId),
    Project(ProjectId),
    Seen(MemberId, ThreadId),
    Notice(NoticeId),
    Item(ItemId),
    /// An item's link to a thing, by its item.
    ItemThing(ItemId),
    Job(JobId),
    Wake(WakeId),
    AccessRequest(IntegrationRequestId),
    /// A member's mark on what needs them: no thread's.
    SeenList(MemberId),
    /// A member's draft not sent, by its id.
    Draft(String),
}

struct Held {
    rev: Revision,
    /// The row as a change, in JSON.
    json: Arc<str>,
    /// A thread row cut to what a list draws, as a change in JSON.
    slim: Option<Arc<str>>,
    fact: Option<Fact>,
}

#[derive(Default)]
struct Collection {
    rows: HashMap<RowRef, Held>,
    by_rev: BTreeSet<(Revision, RowRef)>,
    /// The rows that left and are not back, each once with the last time
    /// it left, and the same in the order they left: what left after a
    /// revision is a range of the second. The two share each key; the
    /// change is written out only when it is sent.
    gone: HashMap<Arc<RowRef>, Revision>,
    gone_by_rev: BTreeSet<(Revision, Arc<RowRef>)>,
    /// Rows that left at or before this revision are not known here.
    floor: Revision,
    /// Moves each time the collection does (a row put or gone, or the
    /// copy made afresh): a snapshot made of it is good while this holds.
    stamp: u64,
}

/// The least key at a revision, where a range of `(Revision, RowRef)`
/// from that revision on starts.
fn from_rev(rev: Revision) -> (Revision, RowRef) {
    (rev, RowRef::new(RowKind::Workspace, ""))
}

/// [`from_rev`] for the markers' order.
fn gone_from_rev(rev: Revision) -> (Revision, Arc<RowRef>) {
    (rev, Arc::new(RowRef::new(RowKind::Workspace, "")))
}

/// How one collection of a client is brought up to date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tier {
    /// The client has nothing of it, or too little to build on: all of it.
    Whole,
    /// From the copy: what changed after the client's revision.
    Memory,
    /// The client is behind what the copy knows of rows that left: the
    /// record is asked.
    Store,
    /// The client says it is ahead of the copy, or at a revision a rollback
    /// of the record left dead ([`RevGap`]).
    Ahead,
}

pub(crate) struct Mirror {
    pub rev: Revision,
    /// The revisions no client can be brought up to date from
    /// ([`crate::needs::Rows::rev_gaps`]).
    rev_gaps: Vec<RevGap>,
    collections: [Collection; 3],
    /// The most markers of rows that left kept for each collection.
    tombs_most: usize,
    /// The last stamp given a collection ([`Collection::stamp`]).
    stamped: u64,
    packing: Packing,
    pub threads: HashMap<ThreadId, ThreadFacts>,
    /// Each outcome's parent: a page's `outcome` reads its parts by it.
    pub outcomes: HashMap<OutcomeId, Option<OutcomeId>>,
    /// What a page's `search_kind` needs of each role.
    pub roles: HashMap<RoleId, RoleFacts>,
    /// The members who own the workspace, none of them removed.
    pub owners: HashSet<MemberId>,
    pub asks: HashMap<AskId, AskFacts>,
    pub projects: HashMap<ProjectId, ProjectFacts>,
    /// For each member, the threads they have a `seen` row for, with the
    /// revision that row last changed at and when the look was (UTC
    /// milliseconds; zero for a row that does not say).
    pub seen: HashMap<MemberId, HashMap<ThreadId, (Revision, Millis)>>,
    pub notices: HashMap<NoticeId, NoticeFacts>,
    /// For each member, the revision up to which they have seen what needs
    /// them (`SeenList::NeedsYou`): the mark the Inbox reads notices by.
    /// The older `what_changed` mark is no longer written by any screen,
    /// so it says nothing of what was read.
    pub needs_you_seen: HashMap<MemberId, Revision>,
    pub items: HashMap<ItemId, ItemFacts>,
    /// How many of `items` each project has in no outcome
    /// ([`ItemFacts::other_of`]): only projects with any.
    other_items: BTreeMap<ProjectId, u32>,
    /// The projects whose count moved since the batch being taken began
    /// ([`Mirror::apply`]), with what it was then.
    other_was: BTreeMap<ProjectId, u32>,
    pub jobs: HashMap<JobId, JobFacts>,
    /// The jobs of each thread ([`JobFacts::threads`]).
    jobs_by_thread: HashMap<ThreadId, HashSet<JobId>>,
    /// The jobs under way ([`JobFacts::live`]): a few hundred, of the tens
    /// of thousands `jobs` may hold.
    live_jobs: HashSet<JobId>,
    /// The item each pending wake is for.
    pub wake_items: HashMap<WakeId, ItemId>,
    /// The thread of each open request for an integration.
    pub access_request_threads: HashMap<IntegrationRequestId, ThreadId>,
    /// The drafts not sent the copy holds, by id: each member's together.
    drafts: BTreeSet<String>,
}

/// A row as a device is given it. A held request's files are named, never
/// addressed (a line's signed links are the hub's alone), and a change to
/// the Assistant is its words, never the command it was nor the rows as
/// they were before (which keep what a block cleared).
pub fn for_sync(row: AnyRow) -> AnyRow {
    match row {
        AnyRow::AssistantRequest(request) => AnyRow::AssistantRequest(request.for_sync()),
        AnyRow::AuditEntry(entry) => AnyRow::AuditEntry(entry.for_sync()),
        other => other,
    }
}

/// A change as a device is given it ([`for_sync`]).
pub fn change_for_sync(change: Change) -> Change {
    match change {
        Change::Put { row } => Change::Put { row: for_sync(row) },
        gone => gone,
    }
}

/// The member whose own screens alone are given a row, by its key: the one
/// a draft not sent (`composer_draft`) is kept for
/// (`pill_proto::composer_draft_member`; a key that names none is no one's).
/// None: every member's are. The key alone tells, so a row that left is told
/// to those who could hold it and no one else.
fn kept_for(row: &RowRef) -> Option<&str> {
    (row.kind == RowKind::ComposerDraft).then(|| pill_proto::composer_draft_member(&row.id).unwrap_or_default())
}

/// Whether a member's screens are given a row, by its key.
pub(crate) fn given_to(row: &RowRef, member: &MemberId) -> bool {
    row.kind != RowKind::ComposerDraft || pill_proto::composer_draft_is_of(&row.id, member)
}

fn put_json(row: &AnyRow) -> Arc<str> {
    // A row is plain data: it always has a JSON form.
    let row = serde_json::to_string(row).unwrap_or_else(|_| "null".into());
    Arc::from(format!(r#"{{"change":"put","row":{row}}}"#))
}

/// A change as a device is given it, in JSON; with `slim`, a thread put
/// cut to what a list draws ([`slim_thread`]). For changes read from the
/// record.
pub(crate) fn change_json(change: Change, slim: bool) -> Option<Arc<str>> {
    match change_for_sync(change) {
        Change::Put { row } if slim => slim_json(&row).or_else(|| Some(put_json(&row))),
        Change::Put { row } => Some(put_json(&row)),
        Change::Gone { row, rev } => Some(gone_json(&row, rev)),
    }
}

/// A thread row cut to [`SLIM_THREAD`], as a change in JSON.
fn slim_json(row: &AnyRow) -> Option<Arc<str>> {
    let AnyRow::Thread(thread) = row else {
        return None;
    };
    let fields = slim_thread(thread);
    Some(Arc::from(format!(r#"{{"change":"put","row":{{"kind":"thread","row":{fields}}}}}"#)))
}

/// The row of a change put in JSON (`put_json`).
fn row_of_put(json: &str) -> &str {
    const HEAD: &str = r#"{"change":"put","row":"#;
    json.strip_prefix(HEAD).and_then(|rest| rest.strip_suffix('}')).unwrap_or("null")
}

fn gone_json(row: &RowRef, rev: Revision) -> Arc<str> {
    let change = Change::Gone { row: row.clone(), rev };
    Arc::from(serde_json::to_string(&change).unwrap_or_else(|_| "null".into()))
}

impl Mirror {
    pub(crate) fn new(packing: Packing, tombs_most: usize) -> Mirror {
        Mirror {
            rev: Revision::ZERO,
            rev_gaps: Vec::new(),
            collections: Default::default(),
            tombs_most: tombs_most.max(1),
            stamped: 0,
            packing,
            threads: HashMap::new(),
            outcomes: HashMap::new(),
            roles: HashMap::new(),
            owners: HashSet::new(),
            asks: HashMap::new(),
            projects: HashMap::new(),
            seen: HashMap::new(),
            notices: HashMap::new(),
            needs_you_seen: HashMap::new(),
            items: HashMap::new(),
            other_items: BTreeMap::new(),
            other_was: BTreeMap::new(),
            jobs: HashMap::new(),
            jobs_by_thread: HashMap::new(),
            live_jobs: HashSet::new(),
            wake_items: HashMap::new(),
            access_request_threads: HashMap::new(),
            drafts: BTreeSet::new(),
        }
    }

    /// The revisions rollbacks left dead. The copy taken afresh keeps them.
    pub(crate) fn set_rev_gaps(&mut self, gaps: Vec<RevGap>) {
        self.rev_gaps = gaps;
    }

    /// Whether a rollback left `rev` dead: what changed after it says nothing
    /// of the rows a client that has it holds.
    pub(crate) fn rev_is_dead(&self, rev: Revision) -> bool {
        self.rev_gaps.iter().any(|gap| gap.contains(rev))
    }

    /// Whether no client can be brought up to date from `rev`: the copy is
    /// not there yet, or it is dead.
    pub(crate) fn rev_invalid(&self, rev: Revision) -> bool {
        rev > self.rev || self.rev_is_dead(rev)
    }

    /// Takes every row afresh, as of `rev`.
    pub(crate) fn load(&mut self, rows: Vec<AnyRow>, rev: Revision) {
        self.collections = Default::default();
        self.threads.clear();
        self.outcomes.clear();
        self.roles.clear();
        self.owners.clear();
        self.asks.clear();
        self.projects.clear();
        self.seen.clear();
        self.notices.clear();
        self.needs_you_seen.clear();
        self.items.clear();
        self.other_items.clear();
        self.jobs.clear();
        self.jobs_by_thread.clear();
        self.live_jobs.clear();
        self.wake_items.clear();
        self.access_request_threads.clear();
        self.drafts.clear();
        for row in rows {
            self.put(row);
        }
        for n in 0..self.collections.len() {
            self.collections[n].floor = rev;
            self.touch(n);
        }
        // What the copy was loaded with is no batch's change.
        self.other_was.clear();
        self.rev = rev;
    }

    /// Whether a thread is there and not archived.
    pub(crate) fn lives(&self, thread: &ThreadId) -> bool {
        self.threads.get(thread).is_some_and(|facts| facts.state != ThreadState::Archived)
    }

    /// Notes that collection `n` moved.
    fn touch(&mut self, n: usize) {
        self.stamped += 1;
        self.collections[n].stamp = self.stamped;
    }

    fn put(&mut self, row: AnyRow) -> Option<Arc<str>> {
        let n = collection_of(row.kind())?;
        let row = for_sync(row);
        let key = row.row_ref();
        let rev = row.rev();
        let json = put_json(&row);
        let slim = slim_json(&row);
        let fact = self.learn(&row);
        self.touch(n);
        let collection = &mut self.collections[n];
        if let Some(old) = collection.rows.get(&key) {
            collection.by_rev.remove(&(old.rev, key.clone()));
        }
        // Back after it left: the row as it is now is all a client behind
        // the marker needs, since the row came back after it left.
        if collection.gone.get(&key).is_some_and(|gone| *gone <= rev) {
            if let Some((shared, gone)) = collection.gone.remove_entry(&key) {
                collection.gone_by_rev.remove(&(gone, shared));
            }
        }
        collection.by_rev.insert((rev, key.clone()));
        collection.rows.insert(key, Held { rev, json: json.clone(), slim, fact });
        Some(json)
    }

    /// Notes that a row left its collection at `rev`: one marker for each
    /// row, at the last time it left. Past the bound the oldest marker is
    /// let go and the floor moves to it, so a client behind it asks the
    /// record.
    fn bury(&mut self, n: usize, key: &RowRef, rev: Revision) -> Arc<str> {
        let json = gone_json(key, rev);
        self.touch(n);
        let most = self.tombs_most;
        let collection = &mut self.collections[n];
        match collection.gone.get_key_value(key) {
            // Told of an older leaving after a later one: the later stands.
            Some((_, gone)) if *gone > rev => {}
            Some((shared, gone)) => {
                let (shared, gone) = (shared.clone(), *gone);
                collection.gone_by_rev.remove(&(gone, shared.clone()));
                collection.gone_by_rev.insert((rev, shared.clone()));
                collection.gone.insert(shared, rev);
            }
            None => {
                let shared = Arc::new(key.clone());
                collection.gone_by_rev.insert((rev, shared.clone()));
                collection.gone.insert(shared, rev);
            }
        }
        while collection.gone.len() > most {
            let Some((dropped, key)) = collection.gone_by_rev.pop_first() else {
                break;
            };
            collection.gone.remove(&*key);
            collection.floor = collection.floor.max(dropped);
        }
        json
    }

    /// Takes a row out. What comes back is for the clients connected now;
    /// nothing when the copy never held the row, since none of them can,
    /// but for an ask: a closed one is still read on its own page.
    fn remove(&mut self, key: &RowRef, rev: Revision) -> Option<Arc<str>> {
        let n = collection_of(key.kind)?;
        let Some(old) = self.collections[n].rows.remove(key) else {
            // A row this copy never held came and went between two looks
            // at the record. A client that catches up from the record may
            // have been given it, so it is kept for those.
            let gone = self.bury(n, key, rev);
            // A closed ask that moved on is out of the copy still, and a
            // screen may show the record of it: told, it reads that again.
            // No other screen holds the row, and each passes over it.
            return (key.kind == RowKind::Ask).then_some(gone);
        };
        self.collections[n].by_rev.remove(&(old.rev, key.clone()));
        if let Some(fact) = &old.fact {
            self.forget(fact);
        }
        if key.kind == RowKind::Member {
            self.owners.retain(|member| member.as_str() != key.id);
        }
        Some(self.bury(n, key, rev))
    }

    fn learn(&mut self, row: &AnyRow) -> Option<Fact> {
        match row {
            AnyRow::Thread(thread) => {
                self.threads.insert(thread.id.clone(), thread_facts(thread));
                Some(Fact::Thread(thread.id.clone()))
            }
            AnyRow::Outcome(outcome) => {
                self.outcomes.insert(outcome.id.clone(), outcome.parent.clone());
                Some(Fact::Outcome(outcome.id.clone()))
            }
            AnyRow::Role(role) => {
                self.roles.insert(role.id.clone(), role_facts(role));
                Some(Fact::Role(role.id.clone()))
            }
            AnyRow::Member(member) => {
                if member.role == MemberRole::Owner && !member.revoked {
                    self.owners.insert(member.id.clone());
                } else {
                    self.owners.remove(&member.id);
                }
                None
            }
            AnyRow::Ask(ask) => {
                self.asks.insert(
                    ask.id.clone(),
                    AskFacts { thread: ask.thread.clone(), item: ask.item.clone(), rev: ask.rev },
                );
                Some(Fact::Ask(ask.id.clone()))
            }
            AnyRow::Project(project) => {
                self.projects.insert(
                    project.id.clone(),
                    ProjectFacts { state: project.state, rank: project.rank.clone() },
                );
                Some(Fact::Project(project.id.clone()))
            }
            AnyRow::Seen(seen) if seen.row.kind == RowKind::Thread => {
                let thread = ThreadId::parse(&seen.row.id).ok()?;
                self.seen.entry(seen.member.clone()).or_default().insert(thread.clone(), (seen.rev, seen.at));
                Some(Fact::Seen(seen.member.clone(), thread))
            }
            AnyRow::Seen(seen) if seen.list == Some(SeenList::NeedsYou) => {
                self.needs_you_seen.insert(seen.member.clone(), seen.seen_rev);
                Some(Fact::SeenList(seen.member.clone()))
            }
            AnyRow::Notice(notice) => {
                self.notices.insert(
                    notice.id.clone(),
                    NoticeFacts {
                        project: notice.project.clone(),
                        at: notice.at,
                        rev: notice.rev,
                        created: notice.created_rev,
                        thread: notice.from.thread().or(notice.thread.as_ref()).cloned(),
                        listed: notice_listed(notice),
                    },
                );
                Some(Fact::Notice(notice.id.clone()))
            }
            AnyRow::Item(item) => {
                let facts = ItemFacts {
                    project: item.project.clone(),
                    outcome: item.outcome.clone(),
                    rank: item.rank.clone(),
                    created: item.created_rev,
                    claim: item.claim.as_ref().filter(|_| item.state.owed()).map(|claim| claim.thread.clone()),
                    stuck: item.state.owed() && item.stuck.is_some(),
                    held_by_member: item.state.owed() && matches!(item.holder, Holder::Member { .. }),
                };
                let is = facts.other_of().cloned();
                let was = self.items.insert(item.id.clone(), facts).and_then(|was| was.other_of().cloned());
                self.count_other(was, is);
                Some(Fact::Item(item.id.clone()))
            }
            AnyRow::ItemThing(link) => Some(Fact::ItemThing(link.item.clone())),
            AnyRow::Job(job) => {
                let was = self.forget_job(&job.id);
                let facts = JobFacts::of(job, was.as_ref());
                for thread in facts.threads() {
                    self.jobs_by_thread.entry(thread.clone()).or_default().insert(job.id.clone());
                }
                if facts.live() {
                    self.live_jobs.insert(job.id.clone());
                }
                self.jobs.insert(job.id.clone(), facts);
                Some(Fact::Job(job.id.clone()))
            }
            AnyRow::Wake(wake) => {
                match (&wake.target, wake.state) {
                    (WakeTarget::Item { item }, WakeState::Pending) => {
                        self.wake_items.insert(wake.id.clone(), item.clone());
                    }
                    _ => {
                        self.wake_items.remove(&wake.id);
                    }
                }
                Some(Fact::Wake(wake.id.clone()))
            }
            AnyRow::IntegrationAccessRequest(request) => {
                if matches!(request.state, IntegrationRequestState::Open) {
                    self.access_request_threads.insert(request.id.clone(), request.thread.clone());
                } else {
                    self.access_request_threads.remove(&request.id);
                }
                Some(Fact::AccessRequest(request.id.clone()))
            }
            AnyRow::ComposerDraft(draft) => {
                self.drafts.insert(draft.id.clone());
                Some(Fact::Draft(draft.id.clone()))
            }
            _ => None,
        }
    }

    /// An item left the "Other" of project `was` for that of `is` (none: it
    /// was, or is, in no project's).
    fn count_other(&mut self, was: Option<ProjectId>, is: Option<ProjectId>) {
        if was == is {
            return;
        }
        for (project, comes) in [(was, false), (is, true)] {
            let Some(project) = project else { continue };
            let count = self.other_items.get(&project).copied().unwrap_or(0);
            self.other_was.entry(project.clone()).or_insert(count);
            match if comes { count.saturating_add(1) } else { count.saturating_sub(1) } {
                0 => {
                    self.other_items.remove(&project);
                }
                now => {
                    self.other_items.insert(project, now);
                }
            }
        }
    }

    /// How many open items each project has in no outcome: a project left
    /// out has none ([`pill_proto::client::CaughtUp::other_items`]).
    pub(crate) fn other_item_counts(&self) -> BTreeMap<ProjectId, u32> {
        self.other_items.clone()
    }

    /// Lets go of what is known of a job, and gives it.
    fn forget_job(&mut self, job: &JobId) -> Option<JobFacts> {
        let was = self.jobs.remove(job)?;
        self.live_jobs.remove(job);
        for thread in was.threads() {
            if let Some(jobs) = self.jobs_by_thread.get_mut(thread) {
                jobs.remove(job);
                if jobs.is_empty() {
                    self.jobs_by_thread.remove(thread);
                }
            }
        }
        Some(was)
    }

    fn forget(&mut self, fact: &Fact) {
        match fact {
            Fact::Thread(thread) => {
                self.threads.remove(thread);
            }
            Fact::Outcome(outcome) => {
                self.outcomes.remove(outcome);
            }
            Fact::Role(role) => {
                self.roles.remove(role);
            }
            Fact::Ask(ask) => {
                self.asks.remove(ask);
            }
            Fact::Project(project) => {
                self.projects.remove(project);
            }
            Fact::Seen(member, thread) => {
                if let Some(seen) = self.seen.get_mut(member) {
                    seen.remove(thread);
                }
            }
            Fact::Notice(notice) => {
                self.notices.remove(notice);
            }
            Fact::Item(item) => {
                let was = self.items.remove(item).and_then(|was| was.other_of().cloned());
                self.count_other(was, None);
            }
            Fact::ItemThing(_) => {}
            Fact::Job(job) => {
                self.forget_job(job);
            }
            Fact::Wake(wake) => {
                self.wake_items.remove(wake);
            }
            Fact::AccessRequest(request) => {
                self.access_request_threads.remove(request);
            }
            Fact::SeenList(member) => {
                self.needs_you_seen.remove(member);
            }
            Fact::Draft(draft) => {
                self.drafts.remove(draft);
            }
        }
    }

    /// Takes what changed up to `to`, and gives the same as a batch for
    /// every connected client: what every member's are given, and apart from
    /// it what one member's alone are ([`given_to`]).
    pub(crate) fn apply(&mut self, changes: Vec<Change>, to: Revision) -> Batch {
        let from = self.rev;
        let mut common = Vec::new();
        let mut keys = Vec::new();
        let mut own: HashMap<String, Own> = HashMap::new();
        self.other_was.clear();
        for change in changes {
            let key = change.row_ref();
            let taken = match change {
                Change::Put { row } => self.put(row),
                Change::Gone { row, rev } => self.remove(&row, rev),
            };
            let Some(taken) = taken else { continue };
            match kept_for(&key) {
                Some(member) => {
                    let own = own.entry(member.to_owned()).or_default();
                    own.changes.push(taken);
                    own.keys.push(key);
                }
                None => {
                    common.push(taken);
                    keys.push(key);
                }
            }
        }
        self.rev = self.rev.max(to);
        // Only the projects whose count is not what it was before the batch: zero, when none is left.
        let mut other_items = std::mem::take(&mut self.other_was);
        other_items.retain(|project, count| {
            let was = std::mem::replace(count, self.other_items.get(project).copied().unwrap_or(0));
            was != *count
        });
        let other_items = (!other_items.is_empty()).then_some(other_items);
        Batch { from, to: self.rev, common, keys, own, other_items, packing: self.packing, shared: OnceLock::new(), shared_counts: OnceLock::new() }
    }

    /// How each collection of a client that has `have` is brought up to
    /// date.
    pub(crate) fn plan(&self, have: &Have) -> [Tier; 3] {
        let mut plan = [Tier::Whole; 3];
        for collection in SyncCollection::ALL {
            let n = index(collection);
            let rev = have.of(collection);
            plan[n] = if rev == Revision::ZERO {
                Tier::Whole
            } else if self.rev_invalid(rev) {
                Tier::Ahead
            } else if rev >= self.collections[n].floor {
                Tier::Memory
            } else {
                Tier::Store
            };
        }
        plan
    }

    /// Whether what left collection `n` after `rev` is known here.
    pub(crate) fn knows_since(&self, n: usize, rev: Revision) -> bool {
        rev >= self.collections[n].floor && !self.rev_invalid(rev)
    }

    /// Whether the copy holds a row only `member`'s screens are given: theirs
    /// are then sent a snapshot of their own (`SnapKey::member`). Read along
    /// the drafts alone.
    pub(crate) fn keeps_for(&self, member: &MemberId) -> bool {
        let own = format!("{member}:");
        self.drafts.range(own.clone()..).next().is_some_and(|id| id.starts_with(&own))
    }

    /// Every row of a collection `member`'s screens are given.
    pub(crate) fn whole(&self, n: usize, member: &MemberId) -> Vec<Arc<str>> {
        let collection = &self.collections[n];
        collection.by_rev.iter().filter(|(_, key)| given_to(key, member)).filter_map(|(_, key)| collection.rows.get(key)).map(|held| held.json.clone()).collect()
    }

    /// [`Mirror::whole`] in two: the rows `first` picks, then the
    /// rest. With `slim`, thread rows are cut to what a list draws.
    pub(crate) fn whole_split(&self, n: usize, member: &MemberId, slim: bool, first: &dyn Fn(&RowRef, &Fact) -> bool) -> [Vec<Arc<str>>; 2] {
        let collection = &self.collections[n];
        let mut out: [Vec<Arc<str>>; 2] = Default::default();
        for (_, key) in collection.by_rev.iter().filter(|(_, key)| given_to(key, member)) {
            let Some(held) = collection.rows.get(key) else { continue };
            let json = match (&held.slim, slim) {
                (Some(cut), true) => cut.clone(),
                _ => held.json.clone(),
            };
            let picked = held.fact.as_ref().is_some_and(|fact| first(key, fact));
            out[usize::from(!picked)].push(json);
        }
        out
    }

    /// The threads a first screen draws, for a catch-up taken in parts
    /// (`Part::First`): what the place's list shows at its top. On Home
    /// (`on_screen` none) the listed threads in no project; on a project
    /// its listed discussions. Neither archived, ordered as the list
    /// orders them (pinned, then the member's `rank`, then the last one
    /// bumped, then newest made: never by a turn), the first
    /// [`FIRST_HOME_MOST`] or [`FIRST_PROJECT_MOST`]; every pinned one
    /// besides; and every one of the place that runs. A warm thread is at rest: any that ran a turn
    /// stays so for good. Everything else (archived
    /// threads, hidden check-ins, workers and routine runs at rest) comes
    /// with `Part::Threads`, which sends every thread the first did not.
    pub(crate) fn first_threads(&self, on_screen: Option<&ProjectId>) -> HashSet<ThreadId> {
        let mut out = HashSet::new();
        let mut listed: Vec<(&ThreadId, &ThreadFacts)> = Vec::new();
        for (thread, facts) in &self.threads {
            if facts.project.as_ref() != on_screen {
                continue;
            }
            if facts.state == ThreadState::Running {
                out.insert(thread.clone());
                continue;
            }
            if facts.state == ThreadState::Archived || !facts.listed {
                continue;
            }
            if facts.pinned {
                out.insert(thread.clone());
                continue;
            }
            if on_screen.is_none() || facts.discussion {
                listed.push((thread, facts));
            }
        }
        let most = if on_screen.is_none() { FIRST_HOME_MOST } else { FIRST_PROJECT_MOST };
        if listed.len() > most {
            listed.sort_unstable_by(|a, b| a.1.listed_order(a.0).cmp(&b.1.listed_order(b.0)));
            listed.truncate(most);
        }
        out.extend(listed.into_iter().map(|(thread, _)| thread.clone()));
        out
    }

    /// The rows of these open items, each followed by its links to things
    /// (`item_thing`), in JSON (`{"kind":…,"row":…}`), for those the copy
    /// holds.
    pub(crate) fn item_rows<'a>(&self, items: impl IntoIterator<Item = &'a ItemId>) -> Vec<String> {
        let items: Vec<&ItemId> = items.into_iter().collect();
        let wanted: HashSet<&ItemId> = items.iter().copied().collect();
        let mut links: HashMap<&ItemId, Vec<String>> = HashMap::new();
        if !wanted.is_empty() {
            for held in self.collections[index(SyncCollection::Open)].rows.values() {
                if let Some(Fact::ItemThing(item)) = &held.fact {
                    if let Some(item) = wanted.get(item) {
                        links.entry(*item).or_default().push(row_of_put(&held.json).to_string());
                    }
                }
            }
        }
        let mut rows = Vec::with_capacity(items.len() * 2);
        for item in items {
            let Some(json) = self.row_json(&RowRef::new(RowKind::Item, item.to_string()), false) else { continue };
            rows.push(json);
            rows.extend(links.remove(item).unwrap_or_default());
        }
        rows
    }

    /// The rows of these threads whole, in JSON, for those the copy holds.
    pub(crate) fn thread_rows(&self, threads: &[ThreadId]) -> Vec<String> {
        let collection = &self.collections[index(SyncCollection::Threads)];
        threads
            .iter()
            .filter_map(|thread| collection.rows.get(&RowRef::new(RowKind::Thread, thread.to_string())))
            .map(|held| row_of_put(&held.json).to_string())
            .collect()
    }

    /// The jobs of a thread the copy holds ([`JobFacts::threads`]), in no
    /// order.
    fn jobs_of<'a>(&'a self, thread: &ThreadId) -> impl Iterator<Item = (&'a JobId, &'a JobFacts)> {
        self.jobs_by_thread.get(thread).into_iter().flatten().filter_map(|job| self.jobs.get_key_value(job))
    }

    /// The rows of a thread's jobs ([`JobFacts::threads`]), in JSON: its own
    /// first, each the newest first (made at one revision: the later id),
    /// `most` at most. None for a thread the copy does not hold, as
    /// [`Mirror::thread_rows`] leaves it out. (The record gives the copy a
    /// thread's newest `JOBS_HELD` alone: only those that wake one thread
    /// from many others can pass `most`, and of them only the `most` given
    /// are put in order.)
    pub(crate) fn thread_job_rows(&self, thread: &ThreadId, most: usize) -> Vec<String> {
        if !self.threads.contains_key(thread) {
            return Vec::new();
        }
        let mut jobs = newest_jobs(thread, self.jobs_of(thread).collect(), most);
        jobs.sort_unstable_by(|a, b| job_order(thread, a, b));
        jobs.into_iter().filter_map(|(job, _)| self.row_json(&RowRef::new(RowKind::Job, job.to_string()), false)).collect()
    }

    /// What changed in a collection after `after`, of what `member`'s
    /// screens are given: the rows that left first, then the rows as they
    /// are now, each row once. With `slim`, thread rows are cut to what a
    /// list draws.
    pub(crate) fn delta(&self, n: usize, member: &MemberId, after: Revision, slim: bool) -> Vec<Arc<str>> {
        self.delta_keep(n, member, after, slim, &|_, _| true)
    }

    /// How many rows of a collection changed or left after `after`, each
    /// once, counting no further than `most` (a count past it is `most +
    /// 1`): what [`Mirror::delta`] would send, whatever the revisions
    /// between.
    pub(crate) fn changed_since(&self, n: usize, after: Revision, most: usize) -> usize {
        let collection = &self.collections[n];
        let cap = most.saturating_add(1);
        let gone = collection.gone_by_rev.range(gone_from_rev(after.next())..).take(cap).count();
        gone + collection.by_rev.range(from_rev(after.next())..).take(cap - gone).count()
    }

    /// Whether so many rows of collection `n` changed or left after
    /// `after` that a client there is sent it whole: more than
    /// `whole_over`, each row counted once however often it changed, and
    /// however far the revision moved.
    pub(crate) fn too_changed(&self, n: usize, after: Revision, whole_over: usize) -> bool {
        self.changed_since(n, after, whole_over) > whole_over
    }

    /// The markers of rows that left collection `n` kept now, and the
    /// revision at or before which leavings are not known: for tests and
    /// measures.
    pub(crate) fn tombs(&self, n: usize) -> (usize, Revision) {
        (self.collections[n].gone.len(), self.collections[n].floor)
    }

    /// What a snapshot is good while: its collection's stamp. A cut by
    /// what a first screen draws depends on nothing else: open's on its
    /// asks, the thread index's on its threads and what was seen of them.
    ///
    /// A working set's cut depends on every collection (the asks and items
    /// that name threads are open's, the marks of what a member has seen
    /// the thread index's, the projects core's): it is good while none
    /// moved. Every stamp is given once, so the newest of the three moves
    /// whenever any does.
    pub(crate) fn stamp_of(&self, key: &SnapKey) -> u64 {
        match key.cut {
            Cut::WsAll(_) | Cut::WsFirst(_) | Cut::WsRest(_) => self.collections.iter().map(|c| c.stamp).max().unwrap_or(0),
            _ => self.collections[key.n].stamp,
        }
    }

    /// How many rows each collection holds.
    pub(crate) fn sizes(&self) -> [usize; 3] {
        [self.collections[0].rows.len(), self.collections[1].rows.len(), self.collections[2].rows.len()]
    }

    /// The notices a working set holds for `member`, of those the Inbox
    /// lists ([`notice_listed`]): the latest
    /// [`WORKING_SET_NOTICES_MOST`] (newest first, by when, then revision,
    /// then id), and those newer than their mark on what needs them
    /// (`needs_you`, the mark the Inbox reads them by), the newest
    /// [`WORKING_SET_UNREAD_NOTICES_CAP`] at most (none for a member who
    /// never looked, so a new member is not sent every notice). Also
    /// whether the second added any: only then does the set differ by
    /// member. Cheap: it reads the notices alone, never the threads.
    pub(crate) fn working_set_notices(&self, member: &MemberId) -> (HashSet<NoticeId>, bool) {
        let order = |a: &(&NoticeId, &NoticeFacts)| (Reverse(a.1.at), Reverse(a.1.rev), a.0.clone());
        let newest = |mut all: Vec<(&NoticeId, &NoticeFacts)>, most: usize| -> Vec<NoticeId> {
            if all.len() > most {
                all.select_nth_unstable_by(most, |a, b| order(a).cmp(&order(b)));
                all.truncate(most);
            }
            all.into_iter().map(|(id, _)| id.clone()).collect()
        };
        let listed = || self.notices.iter().filter(|(_, facts)| facts.listed);
        let mut out: HashSet<NoticeId> = newest(listed().collect(), WORKING_SET_NOTICES_MOST).into_iter().collect();
        let mut extra = false;
        if let Some(seen) = self.needs_you_seen.get(member) {
            let unread: Vec<(&NoticeId, &NoticeFacts)> = listed().filter(|(_, facts)| facts.rev > *seen).collect();
            for notice in newest(unread, WORKING_SET_UNREAD_NOTICES_CAP) {
                extra |= out.insert(notice);
            }
        }
        (out, extra)
    }

    /// What a working set of `member` with `on_screen` on screen is cut by,
    /// and its notices: worked out without reading every thread, so a
    /// working set already made is found at once.
    pub(crate) fn working_set_key(&self, on_screen: Option<&ProjectId>, member: &MemberId) -> (WsKey, HashSet<NoticeId>) {
        let (notices, extra) = self.working_set_notices(member);
        (WsKey { on_screen: on_screen.cloned(), member: extra.then(|| member.clone()) }, notices)
    }

    /// The threads a working set holds, with the place on screen and the
    /// notices it holds: every thread running or queued (a warm one is at
    /// rest: any that ran a turn stays so for good), every one
    /// that holds background work and is not archived, every listed one that
    /// waits on its helpers and is not archived, every one pinned,
    /// every one an ask, a claimed item, an open request for an integration,
    /// a job under way (its own thread, and the one its end wakes) or one
    /// of `notices` (as its thread) names; and of the listed
    /// discussions not archived the first of each place as a list orders
    /// them: [`WORKING_SET_ACTIVE_PLACE_MOST`] of the place on screen,
    /// [`WORKING_SET_HOME_MOST`] of Home and [`WORKING_SET_OTHER_PLACE_MOST`]
    /// of each project not archived. Never the thousands of workers and
    /// check-ins at rest, nor archived threads nothing names: those are
    /// asked for a page at a time.
    pub(crate) fn working_set_threads(&self, on_screen: Option<&ProjectId>, notices: &HashSet<NoticeId>) -> HashSet<ThreadId> {
        let mut out = HashSet::new();
        let mut places: HashMap<Option<&ProjectId>, Vec<(&ThreadId, &ThreadFacts)>> = HashMap::new();
        for (thread, facts) in &self.threads {
            let moving = matches!(facts.state, ThreadState::Running | ThreadState::Queued)
                || ((facts.holds_work || (facts.waiting && facts.listed)) && facts.state != ThreadState::Archived);
            if moving || facts.pinned {
                out.insert(thread.clone());
                continue;
            }
            if facts.state == ThreadState::Archived || !listed_discussion(facts) {
                continue;
            }
            let place = facts.project.as_ref();
            let shown = place == on_screen || place.is_none_or(|project| self.projects.get(project).is_none_or(|p| p.state != ProjectState::Archived));
            if shown {
                places.entry(place).or_default().push((thread, facts));
            }
        }
        out.extend(self.asks.values().filter_map(|ask| ask.thread.clone()));
        out.extend(self.items.values().filter_map(|item| item.claim.clone()));
        out.extend(self.access_request_threads.values().cloned());
        out.extend(self.live_jobs.iter().filter_map(|job| self.jobs.get(job)).flat_map(JobFacts::threads).cloned());
        out.extend(notices.iter().filter_map(|notice| self.notices.get(notice)?.thread.clone()));
        for (place, mut listed) in places {
            let most = match place {
                _ if place == on_screen => WORKING_SET_ACTIVE_PLACE_MOST,
                None => WORKING_SET_HOME_MOST,
                Some(_) => WORKING_SET_OTHER_PLACE_MOST,
            };
            if listed.len() > most {
                listed.select_nth_unstable_by(most, |a, b| a.1.listed_order(a.0).cmp(&b.1.listed_order(b.0)));
                listed.truncate(most);
            }
            out.extend(listed.into_iter().map(|(thread, _)| thread.clone()));
        }
        out
    }

    /// The open items a working set holds: those of the place on screen
    /// (Home's, with none), every one claimed, stuck or on a member, and
    /// every one an open ask or a pending wake is for. The rest of a
    /// project's are asked for a page at a time.
    pub(crate) fn working_set_items(&self, on_screen: Option<&ProjectId>) -> HashSet<ItemId> {
        let mut out: HashSet<ItemId> =
            self.items.iter().filter(|(_, facts)| facts.project.as_ref() == on_screen || facts.held_anywhere()).map(|(item, _)| item.clone()).collect();
        out.extend(self.asks.values().filter_map(|ask| ask.item.clone()).filter(|item| self.items.contains_key(item)));
        out.extend(self.wake_items.values().filter(|item| self.items.contains_key(*item)).cloned());
        out
    }

    /// The jobs a working set that holds `threads` holds: every one under
    /// way, every one of those threads' own, and of those ended elsewhere
    /// that wake one of them the newest [`WORKING_SET_WAKING_JOBS_MOST`]. The
    /// rest are asked for as their thread is opened
    /// ([`Mirror::thread_job_rows`]). Read by thread, never along every job.
    pub(crate) fn working_set_jobs(&self, threads: &HashSet<ThreadId>) -> HashSet<JobId> {
        let mut out = self.live_jobs.clone();
        for thread in threads {
            let (own, waking): (Vec<_>, Vec<_>) = self.jobs_of(thread).filter(|(_, facts)| !facts.live()).partition(|(_, facts)| facts.thread == *thread);
            out.extend(own.into_iter().chain(newest_jobs(thread, waking, WORKING_SET_WAKING_JOBS_MOST)).map(|(job, _)| job.clone()));
        }
        out
    }

    /// Whether a client with a working set that was at `since` may hold a
    /// job as it no longer is, though the working set does not hold it now:
    /// it was made by then, and had not ended by then (every job under way
    /// is in a working set). One that had ended by then (in a thread not
    /// held, or waking one that is behind its newest) says no more to a
    /// screen that has not opened its thread, and is read afresh as it is
    /// opened: a change made to thousands of them at once (their place
    /// deleted) is never sent.
    pub(crate) fn job_ended_after(&self, job: &JobId, since: Revision) -> bool {
        self.jobs.get(job).is_some_and(|facts| facts.created <= since && facts.ended.is_none_or(|ended| ended > since))
    }

    /// The working set cut by `key`, with its notices.
    pub(crate) fn working_set_of(&self, key: WsKey, notices: HashSet<NoticeId>) -> WorkingSet {
        let threads = self.working_set_threads(key.on_screen.as_ref(), &notices);
        let items = self.working_set_items(key.on_screen.as_ref());
        let jobs = self.working_set_jobs(&threads);
        WorkingSet { threads, notices, items, jobs }
    }

    /// Whether a thread came after `since`: a client at `since` never held it.
    pub(crate) fn thread_made_after(&self, thread: &ThreadId, since: Revision) -> bool {
        self.threads.get(thread).is_some_and(|facts| facts.created > since)
    }

    /// How many notices the Inbox lists now came after `since`.
    pub(crate) fn notices_made_after(&self, since: Revision) -> usize {
        self.notices.values().filter(|facts| facts.listed && facts.created > since).count()
    }

    /// Whether the Inbox lists a notice held ([`notice_listed`]).
    pub(crate) fn notice_listed(&self, notice: &NoticeId) -> bool {
        self.notices.get(notice).is_some_and(|facts| facts.listed)
    }

    /// Whether a notice came after `since`.
    pub(crate) fn notice_made_after(&self, notice: &NoticeId, since: Revision) -> bool {
        self.notices.get(notice).is_some_and(|facts| facts.created > since)
    }

    /// Whether an item came after `since`.
    pub(crate) fn item_made_after(&self, item: &ItemId, since: Revision) -> bool {
        self.items.get(item).is_some_and(|facts| facts.created > since)
    }

    /// Every row of a collection `member`'s screens are given, put into `buckets` by `pick`, by its key
    /// and fact (none: left out). With `slim`, thread rows are cut.
    pub(crate) fn whole_pick(&self, n: usize, member: &MemberId, slim: bool, buckets: usize, pick: &dyn Fn(&RowRef, Option<&Fact>) -> Option<usize>) -> Vec<Vec<Arc<str>>> {
        let collection = &self.collections[n];
        let mut out: Vec<Vec<Arc<str>>> = vec![Vec::new(); buckets.max(1)];
        let last = out.len() - 1;
        for (_, key) in collection.by_rev.iter().filter(|(_, key)| given_to(key, member)) {
            let Some(held) = collection.rows.get(key) else { continue };
            let Some(bucket) = pick(key, held.fact.as_ref()) else { continue };
            let json = match (&held.slim, slim) {
                (Some(cut), true) => cut.clone(),
                _ => held.json.clone(),
            };
            out[bucket.min(last)].push(json);
        }
        out
    }

    /// [`Mirror::delta`], keeping only the rows `keep` says: every marker
    /// of a row that left that `member`'s screens could hold is kept.
    pub(crate) fn delta_keep(&self, n: usize, member: &MemberId, after: Revision, slim: bool, keep: &dyn Fn(&RowRef, Option<&Fact>) -> bool) -> Vec<Arc<str>> {
        let collection = &self.collections[n];
        let gone = collection.gone_by_rev.range(gone_from_rev(after.next())..);
        let mut out: Vec<Arc<str>> = gone.filter(|(_, key)| given_to(key, member)).map(|(rev, key)| gone_json(key, *rev)).collect();
        for (_, key) in collection.by_rev.range(from_rev(after.next())..).filter(|(_, key)| given_to(key, member)) {
            if let Some(held) = collection.rows.get(key) {
                if !keep(key, held.fact.as_ref()) {
                    continue;
                }
                let json = match (&held.slim, slim) {
                    (Some(cut), true) => cut.clone(),
                    _ => held.json.clone(),
                };
                out.push(json);
            }
        }
        out
    }

    /// A row the copy holds, as `{"kind":…,"row":…}`; with `slim`, a thread
    /// cut to what a list draws.
    fn row_json(&self, key: &RowRef, slim: bool) -> Option<String> {
        let n = collection_of(key.kind)?;
        let held = self.collections[n].rows.get(key)?;
        let json = match (&held.slim, slim) {
            (Some(cut), true) => cut,
            _ => &held.json,
        };
        Some(row_of_put(json).to_string())
    }

    /// One page of threads ([`pill_proto::client::Wanted::ThreadsPage`]):
    /// their rows cut, each followed by `member`'s `seen` row of it. The
    /// cursor (`after`) was read before the copy was locked
    /// ([`PageKey::read`]). Narrowed by `filters`, each on its own, before
    /// it is cut: `total`, `has_more` and the cursor are of what matches.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn threads_page(
        &self,
        member: &MemberId,
        project: Option<&ProjectId>,
        home_only: bool,
        bucket: ThreadPageBucket,
        after: Option<&PageKey>,
        limit: Option<u32>,
        filters: &ThreadsPageFilters<'_>,
    ) -> Result<PageOut, String> {
        if bucket == ThreadPageBucket::Unknown {
            return Err("this hub does not know that bucket of threads".into());
        }
        let listed_order = bucket == ThreadPageBucket::Listed;
        if after.is_some_and(|after| matches!(after, PageKey::Listed(..)) != listed_order || matches!(after, PageKey::Item(..))) {
            return Err("that cursor is no cursor of this page".into());
        }
        let scopes = ScopeFacts { outcomes: filters.outcome.map(|root| self.outcome_subtree(root)), items: &self.items, roles: &self.roles };
        let keyed: Vec<(PageKey, &ThreadId)> = self
            .threads
            .iter()
            .filter(|(_, facts)| match (project, home_only) {
                (Some(project), _) => facts.project.as_ref() == Some(project),
                (None, true) => facts.project.is_none(),
                (None, false) => true,
            })
            .filter(|(_, facts)| match bucket {
                ThreadPageBucket::Settled => listed_discussion(facts) && facts.state == ThreadState::Archived,
                ThreadPageBucket::Listed => listed_discussion(facts) && facts.state != ThreadState::Archived,
                ThreadPageBucket::Agent => !listed_discussion(facts),
                ThreadPageBucket::All | ThreadPageBucket::Unknown => true,
            })
            .filter(|(_, facts)| filters.holds(facts, &scopes))
            .map(|(thread, facts)| {
                let key = if listed_order {
                    let (pinned, rank, bumped, created, thread) = facts.listed_order(thread);
                    PageKey::Listed(pinned, rank.clone(), bumped, created, thread.to_string())
                } else {
                    PageKey::Recent(Reverse(facts.last_at.unwrap_or(0)), Reverse(facts.created), thread.to_string())
                };
                (key, thread)
            })
            .collect();
        let total = u32::try_from(keyed.len()).unwrap_or(u32::MAX);
        let (page, has_more) = page_of(keyed, after, page_limit(limit));
        let mut rows = Vec::with_capacity(page.len() * 2);
        for (_, thread) in &page {
            let row = RowRef::new(RowKind::Thread, thread.to_string());
            if let Some(json) = self.row_json(&row, true) {
                rows.push(json);
            }
            if let Some(json) = self.row_json(&RowRef::new(RowKind::Seen, seen_key(member, &row)), false) {
                rows.push(json);
            }
        }
        let next_cursor = if has_more { page.last().map(|(key, _)| key.cursor()) } else { None };
        Ok(PageOut { rows, total, has_more, next_cursor })
    }

    /// An outcome and its parts at any depth, as the copy knows them: the
    /// outcome itself even when the copy does not hold it. A loop of
    /// parents is read once round.
    pub(crate) fn outcome_subtree(&self, root: &OutcomeId) -> HashSet<OutcomeId> {
        let mut children: HashMap<&OutcomeId, Vec<&OutcomeId>> = HashMap::new();
        for (id, parent) in &self.outcomes {
            if let Some(parent) = parent {
                children.entry(parent).or_default().push(id);
            }
        }
        let mut out = HashSet::from([root.clone()]);
        let mut next = vec![root];
        while let Some(at) = next.pop() {
            for child in children.get(at).into_iter().flatten() {
                if out.insert((*child).clone()) {
                    next.push(child);
                }
            }
        }
        out
    }

    /// The project a notice is shown under, as the Inbox places it: its
    /// own, else that of its thread ([`NoticeFacts::thread`]). The app's
    /// rule (`noticeProject.ts`), so its lists and this page agree.
    fn notice_project<'a>(&'a self, facts: &'a NoticeFacts) -> Option<&'a ProjectId> {
        facts.project.as_ref().or_else(|| facts.thread.as_ref().and_then(|thread| self.threads.get(thread)?.project.as_ref()))
    }

    /// One page of notices, newest first
    /// ([`pill_proto::client::Wanted::NoticesPage`]), of a project as the
    /// Inbox places them ([`Mirror::notice_project`]), with the rows (cut)
    /// of their threads ([`NoticeFacts::thread`]), each once. Only the notices the
    /// Inbox lists ([`notice_listed`]) are paged or counted in `total`: the
    /// hub's own alerts never make a page the Inbox shows empty.
    pub(crate) fn notices_page(&self, project: Option<&ProjectId>, home_only: bool, after: Option<&PageKey>, limit: Option<u32>) -> Result<PageOut, String> {
        if after.is_some_and(|after| !matches!(after, PageKey::Recent(..))) {
            return Err("that cursor is no cursor of this page".into());
        }
        let keyed: Vec<(PageKey, (&NoticeId, &NoticeFacts))> = self
            .notices
            .iter()
            .filter(|(_, facts)| facts.listed)
            .filter(|(_, facts)| match (project, home_only) {
                (Some(project), _) => self.notice_project(facts) == Some(project),
                (None, true) => self.notice_project(facts).is_none(),
                (None, false) => true,
            })
            .map(|(notice, facts)| (PageKey::Recent(Reverse(facts.at), Reverse(facts.rev), notice.to_string()), (notice, facts)))
            .collect();
        let total = u32::try_from(keyed.len()).unwrap_or(u32::MAX);
        let (page, has_more) = page_of(keyed, after, page_limit(limit));
        let mut rows = Vec::with_capacity(page.len() + 8);
        let mut threads: Vec<&ThreadId> = Vec::new();
        for (_, (notice, facts)) in &page {
            if let Some(json) = self.row_json(&RowRef::new(RowKind::Notice, notice.to_string()), false) {
                rows.push(json);
            }
            if let Some(thread) = &facts.thread {
                if !threads.contains(&thread) {
                    threads.push(thread);
                }
            }
        }
        for thread in threads {
            if let Some(json) = self.row_json(&RowRef::new(RowKind::Thread, thread.to_string()), true) {
                rows.push(json);
            }
        }
        let next_cursor = if has_more { page.last().map(|(key, _)| key.cursor()) } else { None };
        Ok(PageOut { rows, total, has_more, next_cursor })
    }

    /// One page of open items ([`pill_proto::client::Wanted::ItemsPage`]):
    /// of `project` (Home's alone with `home_only`; every project's when
    /// neither), of `outcome` within them when one is named, or those in no
    /// outcome with `no_outcome` (never both), in their order (`rank`, then
    /// the oldest made), each followed by its links to things.
    pub(crate) fn items_page(
        &self,
        project: Option<&ProjectId>,
        home_only: bool,
        outcome: Option<&OutcomeId>,
        no_outcome: bool,
        after: Option<&PageKey>,
        limit: Option<u32>,
    ) -> Result<PageOut, String> {
        if no_outcome && outcome.is_some() {
            return Err("name either an outcome or no_outcome, not both".into());
        }
        if after.is_some_and(|after| !matches!(after, PageKey::Item(..))) {
            return Err("that cursor is no cursor of this page".into());
        }
        let keyed: Vec<(PageKey, &ItemId)> = self
            .items
            .iter()
            .filter(|(_, facts)| match (project, home_only) {
                (Some(project), _) => facts.project.as_ref() == Some(project),
                (None, true) => facts.project.is_none(),
                (None, false) => true,
            })
            .filter(|(_, facts)| if no_outcome { facts.outcome.is_none() } else { outcome.is_none_or(|outcome| facts.outcome.as_ref() == Some(outcome)) })
            .map(|(item, facts)| (PageKey::Item(facts.rank.clone(), facts.created, item.to_string()), item))
            .collect();
        let total = u32::try_from(keyed.len()).unwrap_or(u32::MAX);
        let (page, has_more) = page_of(keyed, after, page_limit(limit));
        let rows = self.item_rows(page.iter().map(|(_, item)| *item));
        let next_cursor = if has_more { page.last().map(|(key, _)| key.cursor()) } else { None };
        Ok(PageOut { rows, total, has_more, next_cursor })
    }

    /// The bytes of JSON the copy holds.
    pub(crate) fn bytes(&self) -> usize {
        self.collections.iter().map(|c| c.rows.values().map(|held| held.json.len()).sum::<usize>()).sum()
    }
}

/// Which rows of a collection a snapshot holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Cut {
    /// All of them.
    All,
    /// Taken in parts, with this project on screen: what a first screen
    /// draws, or the rest.
    First(Option<ProjectId>),
    Rest(Option<ProjectId>),
    /// A working set's rows ([`Mirror::working_set_of`]): all of them, or
    /// taken in parts what a first screen draws, or the rest.
    WsAll(WsKey),
    WsFirst(WsKey),
    WsRest(WsKey),
}

/// What a working set is cut by: the place on screen, and the member whose
/// notices not seen go past the latest (none when no member's do: the same
/// for every client then).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct WsKey {
    pub on_screen: Option<ProjectId>,
    pub member: Option<MemberId>,
}

/// The rows a client with a working set holds of the threads, the notices,
/// the open items and the jobs ([`Mirror::working_set_of`]).
pub(crate) struct WorkingSet {
    pub threads: HashSet<ThreadId>,
    pub notices: HashSet<NoticeId>,
    pub items: HashSet<ItemId>,
    pub jobs: HashSet<JobId>,
}

impl WorkingSet {
    /// Whether a row of the copy, by its fact, is in the working set: a
    /// thread, its `seen` rows, a notice, an item and its links to things,
    /// and a job only if picked; every other row (a list's `seen` mark among them,
    /// which names no thread) always.
    pub(crate) fn holds(&self, fact: Option<&Fact>) -> bool {
        match fact {
            Some(Fact::Thread(thread) | Fact::Seen(_, thread)) => self.threads.contains(thread),
            Some(Fact::Notice(notice)) => self.notices.contains(notice),
            Some(Fact::Item(item) | Fact::ItemThing(item)) => self.items.contains(item),
            Some(Fact::Job(job)) => self.jobs.contains(job),
            _ => true,
        }
    }
}

/// The order a page goes in, which its cursor is read by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageOrder {
    Recent,
    Listed,
    Item,
}

/// Where a page of threads, notices or items starts: after the row the
/// cursor names, in the page's order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PageKey {
    /// The most lately active first, then the newest made.
    Recent(Reverse<Millis>, Reverse<Revision>, String),
    /// As a list orders its threads: pinned first, then the member's order
    /// (none before any), then the last one bumped (any before none), then
    /// the newest made.
    Listed(Reverse<bool>, Option<Rank>, Reverse<Option<Revision>>, Reverse<Revision>, String),
    /// As a project orders its items: by rank, then the oldest made.
    Item(Rank, Revision, String),
}

impl PageKey {
    fn cursor(&self) -> String {
        let value = match self {
            PageKey::Recent(Reverse(at), Reverse(rev), id) => serde_json::json!([at, rev.0, id]),
            PageKey::Listed(Reverse(pinned), rank, Reverse(bumped), Reverse(rev), id) => {
                serde_json::json!([pinned, rank.as_ref().map(|r| r.as_str()), bumped.map(|r| r.0), rev.0, id])
            }
            PageKey::Item(rank, rev, id) => serde_json::json!([rank.as_str(), rev.0, id]),
        };
        value.to_string()
    }

    /// The cursor a page gave, read back in `order`, or why it cannot be.
    /// Read before the copy is locked: a client's words never hold it up.
    pub(crate) fn read(cursor: &str, order: PageOrder) -> Result<PageKey, String> {
        let bad = || format!("`{cursor}` is no cursor of this page");
        let value: serde_json::Value = serde_json::from_str(cursor).map_err(|_| bad())?;
        let parts = value.as_array().ok_or_else(bad)?;
        let id = |v: &serde_json::Value| v.as_str().map(str::to_string).ok_or_else(bad);
        let rev = |v: &serde_json::Value| v.as_u64().map(Revision).ok_or_else(bad);
        match (order, parts.as_slice()) {
            (PageOrder::Recent, [at, created, thread]) => Ok(PageKey::Recent(Reverse(at.as_i64().ok_or_else(bad)?), Reverse(rev(created)?), id(thread)?)),
            (PageOrder::Item, [rank, created, item]) => {
                let rank = serde_json::from_value::<Rank>(rank.clone()).map_err(|_| bad())?;
                Ok(PageKey::Item(rank, rev(created)?, id(item)?))
            }
            (PageOrder::Listed, [pinned, rank, rest @ .., created, thread]) if rest.len() <= 1 => {
                let rank = match rank {
                    serde_json::Value::Null => None,
                    other => Some(serde_json::from_value::<Rank>(other.clone()).map_err(|_| bad())?),
                };
                // One given before threads were bumped names no bump.
                let bumped = match rest.first() {
                    None | Some(serde_json::Value::Null) => None,
                    Some(bumped) => Some(rev(bumped)?),
                };
                Ok(PageKey::Listed(Reverse(pinned.as_bool().ok_or_else(bad)?), rank, Reverse(bumped), Reverse(rev(created)?), id(thread)?))
            }
            _ => Err(bad()),
        }
    }
}

/// A page of rows a client does not hold, in JSON (`{"kind":…,"row":…}`).
pub(crate) struct PageOut {
    pub rows: Vec<String>,
    pub total: u32,
    pub has_more: bool,
    pub next_cursor: Option<String>,
}

/// The first `limit` of `keyed` in order, past `after`, and whether more
/// follow.
fn page_of<T>(mut keyed: Vec<(PageKey, T)>, after: Option<&PageKey>, limit: usize) -> (Vec<(PageKey, T)>, bool) {
    if let Some(after) = after {
        keyed.retain(|(key, _)| key > after);
    }
    let has_more = keyed.len() > limit;
    if has_more {
        keyed.select_nth_unstable_by(limit, |a, b| a.0.cmp(&b.0));
        keyed.truncate(limit);
    }
    keyed.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    (keyed, has_more)
}

/// How a thread's jobs go: its own before those that wake it, each the
/// newest first, and of those made at one revision the later id.
fn job_order(thread: &ThreadId, a: &(&JobId, &JobFacts), b: &(&JobId, &JobFacts)) -> std::cmp::Ordering {
    let key = |(_, facts): &(&JobId, &JobFacts)| (facts.thread != *thread, Reverse(facts.created));
    key(a).cmp(&key(b)).then_with(|| b.0.cmp(a.0))
}

/// The first `most` of a thread's jobs in [`job_order`], in no order
/// themselves: however many there are, they are never all put in order.
fn newest_jobs<'a>(thread: &ThreadId, mut jobs: Vec<(&'a JobId, &'a JobFacts)>, most: usize) -> Vec<(&'a JobId, &'a JobFacts)> {
    if jobs.len() > most {
        jobs.select_nth_unstable_by(most, |a, b| job_order(thread, a, b));
        jobs.truncate(most);
    }
    jobs
}

/// How many a page holds: as asked, 1 to `PAGE_ROWS_MOST`, else the default.
pub(crate) fn page_limit(limit: Option<u32>) -> usize {
    limit.unwrap_or(pill_proto::client::PAGE_ROWS_DEFAULT).clamp(1, pill_proto::client::PAGE_ROWS_MOST) as usize
}

/// A thread a list shows: Home's threads, or a project's discussions.
fn listed_discussion(facts: &ThreadFacts) -> bool {
    facts.listed && (facts.project.is_none() || facts.discussion)
}

/// What a snapshot is of, and how its frames are cut.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct SnapKey {
    pub n: usize,
    pub slim: bool,
    pub chunk: usize,
    /// How hard its frames are deflated ([`Packing::level`]): a line on a
    /// slow link is sent frames of its own.
    pub level: u32,
    pub cut: Cut,
    /// Whose rows it holds besides every member's ([`given_to`]). None: no
    /// one's, so every client whose member has none ([`Mirror::keeps_for`])
    /// is sent the same.
    pub member: Option<MemberId>,
}

/// A collection sent whole, as its frames were made once: every client
/// sent the same state of it is sent the same bytes, never deflated again.
pub(crate) struct Snapshot {
    /// The state of the copy it was made of ([`Mirror::stamp_of`]).
    pub stamp: u64,
    /// The rows of its first frame. That frame says the reset and how many
    /// rows follow, which differ by client: it is made for what it says
    /// (`head_packed`).
    pub head: Vec<Arc<str>>,
    /// Every frame after the first, packed.
    pub tail: Arc<Vec<Bytes>>,
    /// How many rows it sends.
    pub count: usize,
    /// The bytes it keeps.
    pub bytes: usize,
    /// Its first frame as last packed, with what that frame said: the next
    /// client told the same (every client that takes the same catch-up from
    /// nothing) is sent the same bytes, never deflated again. A working set
    /// is often all head.
    head_packed: std::sync::Mutex<Option<(HeadSaid, Bytes)>>,
}

/// What a snapshot's first frame says besides its rows: the collections it
/// empties, the counts of the catch-up and of its part, and whether its
/// thread rows are cut.
pub(crate) type HeadSaid = (Vec<SyncCollection>, Option<u32>, Option<u32>, bool);

impl Snapshot {
    pub(crate) fn new(stamp: u64, head: Vec<Arc<str>>, tail: Vec<Bytes>, count: usize) -> Snapshot {
        let bytes = tail.iter().map(Bytes::len).sum::<usize>() + head.iter().map(|json| json.len()).sum::<usize>();
        Snapshot { stamp, head, tail: Arc::new(tail), count, bytes, head_packed: std::sync::Mutex::new(None) }
    }

    /// Its first frame packed, if it was packed last saying `said`.
    pub(crate) fn head_packed(&self, said: &HeadSaid) -> Option<Bytes> {
        let kept = self.head_packed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        kept.as_ref().filter(|(was, _)| was == said).map(|(_, bytes)| bytes.clone())
    }

    /// Keeps its first frame as packed saying `said`.
    pub(crate) fn keep_head(&self, said: HeadSaid, bytes: Bytes) {
        *self.head_packed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((said, bytes));
    }
}

/// The snapshots kept, at most so many bytes of them; the least lately
/// used goes first, and one of a state the copy has moved on from is let
/// go when it is next looked for.
pub(crate) struct Snapshots {
    /// Each with when it was last used.
    kept: HashMap<SnapKey, (Arc<Snapshot>, u64)>,
    bytes: usize,
    most: usize,
    clock: u64,
}

impl Snapshots {
    pub(crate) fn new(most: usize) -> Snapshots {
        Snapshots { kept: HashMap::new(), bytes: 0, most, clock: 0 }
    }

    /// The snapshot of `key` made of the copy as it is now (`stamp`).
    pub(crate) fn get(&mut self, key: &SnapKey, stamp: u64) -> Option<Arc<Snapshot>> {
        self.clock += 1;
        let clock = self.clock;
        match self.kept.get_mut(key) {
            Some((snapshot, used)) if snapshot.stamp == stamp => {
                *used = clock;
                Some(snapshot.clone())
            }
            Some(_) => {
                self.remove(key);
                None
            }
            None => None,
        }
    }

    /// Keeps a snapshot, unless one of the same state or a later one is
    /// kept already (a slow client that made it late never replaces what a
    /// quicker one made since). Returns it as kept, to send.
    pub(crate) fn put(&mut self, key: SnapKey, snapshot: Snapshot) -> Arc<Snapshot> {
        if let Some((kept, _)) = self.kept.get(&key) {
            if kept.stamp >= snapshot.stamp {
                return Arc::new(snapshot);
            }
        }
        self.remove(&key);
        let snapshot = Arc::new(snapshot);
        if snapshot.bytes > self.most {
            return snapshot;
        }
        self.clock += 1;
        self.bytes += snapshot.bytes;
        self.kept.insert(key, (snapshot.clone(), self.clock));
        while self.bytes > self.most {
            let Some(oldest) = self.kept.iter().min_by_key(|(_, (_, used))| *used).map(|(key, _)| key.clone()) else {
                break;
            };
            self.remove(&oldest);
        }
        snapshot
    }

    fn remove(&mut self, key: &SnapKey) {
        if let Some((gone, _)) = self.kept.remove(key) {
            self.bytes -= gone.bytes;
        }
    }

    /// Lets every one go, and the map's room with them.
    pub(crate) fn clear(&mut self) {
        self.kept = HashMap::new();
        self.bytes = 0;
    }

    /// How many snapshots are kept, and their bytes.
    pub(crate) fn size(&self) -> (usize, usize) {
        (self.kept.len(), self.bytes)
    }
}

/// The changes between two revisions, for every connected client.
pub(crate) struct Batch {
    pub from: Revision,
    pub to: Revision,
    /// What every member's screens are given.
    common: Vec<Arc<str>>,
    /// The row each of `common` is of, in the same order.
    keys: Vec<RowRef>,
    /// What one member's alone are besides ([`kept_for`]), by member.
    own: HashMap<String, Own>,
    /// The projects whose count of open items in no outcome it changed, and
    /// what each is now ([`pill_proto::client::Rows::other_items`]): none in
    /// most batches.
    other_items: Option<BTreeMap<ProjectId, u32>>,
    packing: Packing,
    /// The message, made once for every client whose member has none of
    /// `own`: in most batches, all of them.
    shared: OnceLock<Bytes>,
    /// The same with `other_items`, for the clients that take them.
    shared_counts: OnceLock<Bytes>,
}

/// One member's own changes in a batch, and the message with them, made
/// once for each of their screens.
#[derive(Default)]
struct Own {
    changes: Vec<Arc<str>>,
    /// The row each of `changes` is of, in the same order.
    keys: Vec<RowRef>,
    packed: OnceLock<Bytes>,
    /// The same with [`Batch::other_items`].
    packed_counts: OnceLock<Bytes>,
}

impl Batch {
    /// A batch with no changes from `from` to `to`: for tests.
    #[cfg(test)]
    pub(crate) fn empty(from: Revision, to: Revision) -> Batch {
        Batch { from, to, common: Vec::new(), keys: Vec::new(), own: HashMap::new(), other_items: None, packing: Packing::default(), shared: OnceLock::new(), shared_counts: OnceLock::new() }
    }

    /// [`Batch::empty`], with the counts of items in no outcome it changed.
    #[cfg(test)]
    pub(crate) fn counting(from: Revision, to: Revision, counts: impl IntoIterator<Item = (ProjectId, u32)>) -> Batch {
        Batch { other_items: Some(counts.into_iter().collect()), ..Batch::empty(from, to) }
    }

    /// [`Batch::empty`], but that `row` went.
    #[cfg(test)]
    pub(crate) fn gone(from: Revision, to: Revision, row: RowRef) -> Batch {
        Batch { common: vec![gone_json(&row, to)], keys: vec![row], ..Batch::empty(from, to) }
    }

    /// The batch as one message for `member`'s screens: the same bytes for
    /// every client, but for a member with changes of their own in it. One
    /// with none is told only that the revision moved. `with_counts`: the
    /// client takes the counts of items in no outcome
    /// ([`pill_proto::client::OTHER_ITEM_COUNTS_FEATURE`]); one that does not
    /// is sent the bytes it always was, as is one that does when the batch
    /// changed none.
    pub(crate) fn frame(&self, member: &MemberId, with_counts: bool) -> Bytes {
        let counts = self.other_items.as_ref().filter(|_| with_counts);
        let packed = |parts: &[&[Arc<str>]]| {
            let mut json = rows_json(Some(self.from), Some(self.to), &[], parts, false);
            if let Some(counts) = counts {
                add_other_items(&mut json, counts);
            }
            pack(&json, self.packing)
        };
        match self.own.get(member.as_str()).filter(|own| !own.changes.is_empty()) {
            Some(own) => {
                let made = if counts.is_some() { &own.packed_counts } else { &own.packed };
                made.get_or_init(|| packed(&[&self.common, &own.changes])).clone()
            }
            None => {
                let made = if counts.is_some() { &self.shared_counts } else { &self.shared };
                made.get_or_init(|| packed(&[&self.common])).clone()
            }
        }
    }

    /// The changes for `member`'s screens, each with the row it is of.
    fn changes_for<'a>(&'a self, member: &MemberId) -> impl DoubleEndedIterator<Item = (&'a RowRef, &'a Arc<str>)> {
        let own = self.own.get(member.as_str()).map(|own| own.keys.iter().zip(&own.changes));
        self.keys.iter().zip(&self.common).chain(own.into_iter().flatten())
    }

    /// The bytes of the changes for `member`'s screens, in JSON.
    pub(crate) fn size_for(&self, member: &MemberId) -> usize {
        self.changes_for(member).map(|(_, json)| json.len() + 1).sum()
    }

    /// Batches that follow on from one another, as one message for
    /// `member`'s screens, from where the first starts to where the last
    /// ends: each row that changed once, as the last of them left it (a
    /// thread at work changes its row in most batches). Packed as `packing`
    /// says; with none, or past `hard_most` bytes of JSON, as the batches
    /// are; and past `deflate_most`, plain. None of no batch.
    /// `with_counts`, as [`Batch::frame`]: each project's count that any of
    /// them changed, as the last of those left it.
    pub(crate) fn merged(batches: &[Arc<Batch>], member: &MemberId, with_counts: bool, packing: Option<Packing>, hard_most: usize, deflate_most: usize) -> Option<Bytes> {
        let (first, last) = (batches.first()?, batches.last()?);
        let mut seen: HashSet<&RowRef> = HashSet::new();
        let mut changes: Vec<Arc<str>> = Vec::new();
        for batch in batches.iter().rev() {
            changes.extend(batch.changes_for(member).rev().filter(|(key, _)| seen.insert(*key)).map(|(_, json)| json.clone()));
        }
        changes.reverse();
        let mut json = rows_json(Some(first.from), Some(last.to), &[], &[&changes[..]], false);
        if with_counts {
            let counts: BTreeMap<&ProjectId, u32> = batches.iter().filter_map(|batch| batch.other_items.as_ref()).flatten().map(|(project, count)| (project, *count)).collect();
            if !counts.is_empty() {
                add_other_items(&mut json, &counts);
            }
        }
        let packing = match json.len() {
            size if size > deflate_most => Packing { deflate_over: usize::MAX, ..last.packing },
            size => packing.filter(|_| size <= hard_most).unwrap_or(last.packing),
        };
        Some(pack(&json, packing))
    }
}

/// Adds the counts of items in no outcome to a `rows` frame in JSON, as its
/// last field: before its closing brace.
fn add_other_items(json: &mut Vec<u8>, counts: &impl serde::Serialize) {
    json.pop();
    json.extend_from_slice(br#","other_items":"#);
    json.extend_from_slice(&serde_json::to_vec(counts).unwrap_or_else(|_| b"{}".to_vec()));
    json.push(b'}');
}

/// A `rows` frame in JSON, from changes already in JSON.
pub(crate) fn rows_json(
    from: Option<Revision>,
    to: Option<Revision>,
    reset: &[SyncCollection],
    parts: &[&[Arc<str>]],
    slim: bool,
) -> Vec<u8> {
    rows_json_counted(from, to, reset, parts, slim, None, None)
}

/// [`rows_json`], with how many rows the catch-up and its part send, for
/// their first frames (`catch_up_total`, `part_total`).
pub(crate) fn rows_json_counted(
    from: Option<Revision>,
    to: Option<Revision>,
    reset: &[SyncCollection],
    parts: &[&[Arc<str>]],
    slim: bool,
    catch_up_total: Option<u32>,
    part_total: Option<u32>,
) -> Vec<u8> {
    let size: usize = parts.iter().map(|part| part.iter().map(|json| json.len() + 1).sum::<usize>()).sum();
    let mut out = Vec::with_capacity(size + 96);
    out.extend_from_slice(br#"{"t":"rows""#);
    if let Some(from) = from {
        out.extend_from_slice(format!(r#","from":{}"#, from.0).as_bytes());
    }
    if let Some(to) = to {
        out.extend_from_slice(format!(r#","to":{}"#, to.0).as_bytes());
    }
    if !reset.is_empty() {
        out.extend_from_slice(br#","reset":"#);
        out.extend_from_slice(&serde_json::to_vec(reset).unwrap_or_else(|_| b"[]".to_vec()));
    }
    out.extend_from_slice(br#","changes":["#);
    let mut first = true;
    for part in parts {
        for json in part.iter() {
            if !first {
                out.push(b',');
            }
            first = false;
            out.extend_from_slice(json.as_bytes());
        }
    }
    out.extend_from_slice(b"]");
    if slim {
        out.extend_from_slice(br#","slim":true"#);
    }
    if let Some(total) = catch_up_total {
        out.extend_from_slice(format!(r#","catch_up_total":{total}"#).as_bytes());
    }
    if let Some(total) = part_total {
        out.extend_from_slice(format!(r#","part_total":{total}"#).as_bytes());
    }
    out.extend_from_slice(b"}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{decode, pack};
    use pill_proto::client::{FeedFrame, Rows};
    use pill_proto::{RoutineId, Seen, TypedId};

    fn member(n: u64) -> MemberId {
        MemberId::from_ulid(ulid_of(n))
    }

    fn thread(n: u64) -> ThreadId {
        ThreadId::from_ulid(ulid_of(n))
    }

    /// A member with nothing of their own in the copy.
    fn anyone() -> MemberId {
        member(9_999)
    }

    /// What wakes one thread from many others is bounded: a working set that
    /// holds it holds its own jobs, those under way and the newest of the
    /// rest; its jobs read on demand are the first of the whole order, though
    /// only they are put in it, ties the later id first; and the jobs under
    /// way are known as they come, end, move thread and go.
    #[test]
    fn the_jobs_that_wake_a_thread_are_bounded_and_the_newest_first() {
        let job_id = |n: u64| JobId::from_ulid(ulid_of(n));
        // Four made at each revision, as a batch makes them.
        let made = |n: u64| 100 + n / 4;
        let put = |n: u64, of: u64, state: &str, wakes: Option<u64>, rev: u64| -> Change {
            let row = serde_json::json!({ "id": job_id(n), "thread": thread(of), "command": "true", "state": state, "at": n,
                "notify_on_end": wakes.is_some(), "notify_thread": wakes.map(thread), "rev": rev, "created_rev": made(n) });
            Change::Put { row: AnyRow::from_json(RowKind::Job, &row.to_string()).unwrap() }
        };
        let ids = |ns: &[u64]| ns.iter().map(|n| job_id(*n)).collect::<HashSet<_>>();
        let mut mirror = Mirror::new(Packing::default(), 100);
        // Hidden and at rest: held here because it is asked for, never by itself.
        let row = serde_json::json!({ "id": thread(1), "title": "Coordinator", "state": "asleep", "origin": { "kind": "hub", "why": "Hive check-in", "hidden": true }, "rev": 1, "created_rev": 1 });
        mirror.apply(vec![Change::Put { row: AnyRow::from_json(RowKind::Thread, &row.to_string()).unwrap() }], Revision(1));
        // Its own, the oldest of all; 1,000 of other threads that wake it, two of them under way.
        let mut changes: Vec<Change> = (0..5).map(|n| put(n, 1, "done", Some(1), made(n))).collect();
        changes.extend((5..1_005).map(|n| put(n, 10 + n % 300, if n == 6 || n == 7 { "running" } else { "done" }, Some(1), made(n))));
        mirror.apply(changes, Revision(1_000));

        let held = HashSet::from([thread(1)]);
        let newest: Vec<u64> = (1_005 - WORKING_SET_WAKING_JOBS_MOST as u64..1_005).collect();
        let expected = ids(&[&[0, 1, 2, 3, 4, 6, 7], newest.as_slice()].concat());
        assert_eq!(mirror.working_set_jobs(&held), expected);
        assert_eq!(mirror.working_set_jobs(&HashSet::new()), ids(&[6, 7]), "those under way, whatever is held");

        let read = |mirror: &Mirror, most: usize| -> Vec<JobId> {
            let rows = mirror.thread_job_rows(&thread(1), most);
            rows.iter().map(|row| serde_json::from_value(serde_json::from_str::<serde_json::Value>(row).unwrap()["row"]["id"].clone()).unwrap()).collect()
        };
        let every: Vec<JobId> = (0..5).rev().chain((5..1_005).rev()).map(job_id).collect();
        for most in [0, 1, 3, 5, 6, 200, 1_004, 1_005, 5_000] {
            assert_eq!(read(&mirror, most), every[..most.min(every.len())], "the first {most}");
        }

        // One ends, one moves to wake another thread, one comes, one goes.
        mirror.apply(vec![put(6, 16, "done", Some(1), 1_001), put(2_000, 40, "queued", None, 1_001), put(7, 17, "running", Some(2), 1_001)], Revision(1_001));
        assert_eq!(mirror.live_jobs, ids(&[7, 2_000]));
        assert!(!mirror.working_set_jobs(&held).contains(&job_id(6)), "ended, and far from the newest");
        assert_eq!(mirror.working_set_threads(None, &HashSet::new()), HashSet::from([thread(17), thread(2), thread(40)]));
        mirror.apply(vec![Change::Gone { row: RowRef::new(RowKind::Job, job_id(7).to_string()), rev: Revision(1_002) }], Revision(1_002));
        assert_eq!(mirror.live_jobs, ids(&[2_000]));
    }

    /// A member's draft is told to their screens alone, put or gone, live,
    /// whole and as changes; every other member's are sent the same bytes,
    /// and a batch with no draft in it is one message for all.
    #[test]
    fn a_draft_is_given_to_its_members_screens_alone() {
        let (ann, ben, open) = (member(1), member(2), index(SyncCollection::Open));
        let draft = |who: &MemberId, words: &str, rev: u64| -> Change {
            let row = serde_json::json!({ "id": format!("{who}:new:home"), "member": who, "target": "new:home", "words": words, "updated_at": 1, "client_updated_at": 1, "rev": rev, "created_rev": rev });
            Change::Put { row: AnyRow::from_json(RowKind::ComposerDraft, &row.to_string()).unwrap() }
        };
        let gone = |who: &MemberId, rev: u64| Change::Gone { row: RowRef::new(RowKind::ComposerDraft, format!("{who}:new:home")), rev: Revision(rev) };
        let said = |rows: Vec<Arc<str>>| rows.iter().map(|json| json.to_string()).collect::<Vec<_>>().join("\n");
        let mut mirror = Mirror::new(Packing::default(), 100);
        let batch = mirror.apply(vec![Change::Put { row: seen(&ann, &thread(1), 1) }, draft(&ann, "ann-words", 2), draft(&ben, "ben-words", 3)], Revision(3));
        for (who, own, others) in [(&ann, "ann-words", "ben-words"), (&ben, "ben-words", "ann-words")] {
            assert!(mirror.keeps_for(who));
            for told in [
                serde_json::to_string(&rows_of(&batch.frame(who, false)).changes).unwrap(),
                said(mirror.whole(open, who)),
                said(mirror.delta(open, who, Revision(1), false)),
                said(mirror.whole_split(open, who, true, &|_, _| false).concat()),
                said(mirror.whole_pick(open, who, true, 2, &|_, _| Some(1)).concat()),
                crate::feed::as_json_for_tests(vec![draft(&ann, "ann-words", 2), draft(&ben, "ben-words", 3)], who).join("\n"),
            ] {
                assert!(told.contains(own) && !told.contains(others), "{told}");
            }
            assert_eq!(batch.frame(who, false).as_ptr(), batch.frame(who, false).as_ptr(), "made once for each member");
        }
        assert!(!mirror.keeps_for(&anyone()) && mirror.whole(open, &anyone()).is_empty());
        let none = rows_of(&batch.frame(&anyone(), false));
        assert_eq!((none.changes.len(), none.to), (1, Some(Revision(3))), "what every member's are given, and that the revision moved");

        let batch = mirror.apply(vec![gone(&ann, 4)], Revision(4));
        assert_eq!(rows_of(&batch.frame(&ann, false)).changes, vec![gone(&ann, 4)]);
        assert!(rows_of(&batch.frame(&ben, false)).changes.is_empty());
        assert!(said(mirror.delta(open, &ann, Revision(3), false)).contains("gone") && mirror.delta(open, &ben, Revision(3), false).is_empty());
        assert_eq!(crate::feed::as_json_for_tests(vec![gone(&ann, 4)], &ben), Vec::<String>::new());
        assert!(!mirror.keeps_for(&ann) && mirror.keeps_for(&ben));

        let batch = mirror.apply(vec![Change::Put { row: seen(&ann, &thread(1), 5) }], Revision(5));
        assert_eq!(batch.frame(&ann, false).as_ptr(), batch.frame(&ben, false).as_ptr(), "no draft in it: one message for all");

        // A draft beside a task in no outcome: the member's own message, with the counts and without.
        let project = ProjectId::from_ulid(ulid_of(1));
        let task = serde_json::json!({
            "id": ItemId::from_ulid(ulid_of(100)), "project": project, "outcome": null, "title": "An item", "state": "open",
            "holder": { "kind": "none" }, "closes_on": { "kind": "manual" }, "rank": "000001", "rev": 6, "created_rev": 6,
        });
        let task = Change::Put { row: AnyRow::from_json(RowKind::Item, &task.to_string()).unwrap() };
        let batch = mirror.apply(vec![task.clone(), draft(&ann, "ann-again", 7)], Revision(7));
        let counts = Some(BTreeMap::from([(project, 1)]));
        for (who, changes) in [(&ann, vec![task.clone(), draft(&ann, "ann-again", 7)]), (&ben, vec![task])] {
            let (with, without) = (rows_of(&batch.frame(who, true)), rows_of(&batch.frame(who, false)));
            assert_eq!((&with.changes, &with.other_items), (&changes, &counts), "its own changes, and every project's count that moved");
            assert_eq!((&without.changes, &without.other_items), (&changes, &None));
            assert_eq!(batch.frame(who, true).as_ptr(), batch.frame(who, true).as_ptr(), "made once for each member");
        }
    }

    /// The count of open items each project has in no outcome is what a count
    /// of the copy's items gives, whatever came and went, and a batch says
    /// the projects it changed alone: folded into what was said before, it
    /// gives the same. A client that takes no counts is sent the same bytes
    /// whether a batch changed any or not. Batches sent as one frame, as a
    /// slow line's are, say the same counts.
    #[test]
    fn the_counts_of_items_in_no_outcome_follow_the_items() {
        let project = |n: u64| ProjectId::from_ulid(ulid_of(n));
        let outcome = OutcomeId::from_ulid(ulid_of(9));
        let id = |n: u64| ItemId::from_ulid(ulid_of(100 + n));
        let row = |n: u64, place: Option<u64>, held: bool, rev: u64| {
            let row = serde_json::json!({
                "id": id(n), "project": place.map(project), "outcome": held.then_some(&outcome), "title": "An item", "state": if n.is_multiple_of(3) { "later" } else { "open" },
                "holder": { "kind": "none" }, "closes_on": { "kind": "manual" }, "rank": "000001", "rev": rev, "created_rev": 1,
            });
            AnyRow::from_json(RowKind::Item, &row.to_string()).unwrap_or_else(|e| panic!("{row}: {e}"))
        };
        let counted = |mirror: &Mirror| {
            let mut counts: BTreeMap<ProjectId, u32> = BTreeMap::new();
            for facts in mirror.items.values().filter(|facts| facts.outcome.is_none()) {
                if let Some(project) = &facts.project {
                    *counts.entry(project.clone()).or_default() += 1;
                }
            }
            counts
        };
        let mut mirror = Mirror::new(Packing::default(), 1_000);
        mirror.load(vec![row(1, Some(1), false, 1), row(2, Some(1), true, 1), row(3, None, false, 1), row(4, Some(2), false, 1)], Revision(1));
        assert_eq!(mirror.other_item_counts(), BTreeMap::from([(project(1), 1), (project(2), 1)]), "never Home's");
        let mut told = mirror.other_item_counts();
        let (mut told_merged, mut gathered) = (told.clone(), Vec::new());

        // A run of changes from a fixed seed: put in some project or none, in an outcome or not, or gone.
        let mut seed = 7u64;
        let mut next = |most: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % most
        };
        let (mut said, mut quiet) = (0, 0);
        for rev in 2..600u64 {
            let changes: Vec<Change> = (0..=next(3))
                .map(|_| {
                    let n = next(12);
                    match next(4) {
                        0 => Change::Gone { row: RowRef::new(RowKind::Item, id(n).to_string()), rev: Revision(rev) },
                        _ => Change::Put { row: row(n, [None, Some(1), Some(2), Some(3)][next(4) as usize], next(2) == 0, rev) },
                    }
                })
                .collect();
            let before = mirror.other_item_counts();
            let batch = mirror.apply(changes, Revision(rev));
            let now = mirror.other_item_counts();
            assert_eq!(now, counted(&mirror), "at {rev}");
            assert!(now.values().all(|count| *count > 0), "none kept at zero");
            let (with, without) = (batch.frame(&anyone(), true), batch.frame(&anyone(), false));
            assert_eq!(rows_of(&without).other_items, None);
            match rows_of(&with).other_items {
                Some(counts) => {
                    said += 1;
                    assert!(!counts.is_empty());
                    for (project, count) in &counts {
                        assert_eq!(now.get(project).copied().unwrap_or(0), *count);
                        assert_ne!(before.get(project).copied().unwrap_or(0), *count, "a count it did not change");
                    }
                    told.extend(counts);
                    told.retain(|_, count| *count > 0);
                    assert_eq!(rows_of(&with), Rows { other_items: rows_of(&with).other_items, ..rows_of(&without) }, "nothing else differs");
                    assert_eq!(with.as_ptr(), batch.frame(&anyone(), true).as_ptr(), "made once");
                }
                None => {
                    quiet += 1;
                    assert_eq!(with.as_ptr(), without.as_ptr(), "one message for all");
                }
            }
            assert_eq!(told, now, "at {rev}");

            // Up to seven at a time, as one frame.
            gathered.push(Arc::new(batch));
            if gathered.len() as u64 > next(7) {
                let merged = |with_counts| rows_of(&Batch::merged(&gathered, &anyone(), with_counts, None, usize::MAX, usize::MAX).unwrap());
                let (with, without) = (merged(true), merged(false));
                assert_eq!(without.other_items, None);
                assert_eq!(with.other_items.is_some(), gathered.iter().any(|batch| batch.other_items.is_some()), "said only when one of them did");
                assert_eq!(with, Rows { other_items: with.other_items.clone(), ..without }, "nothing else differs");
                told_merged.extend(with.other_items.unwrap_or_default());
                told_merged.retain(|_, count| *count > 0);
                assert_eq!(told_merged, now, "merged, at {rev}");
                gathered.clear();
            }
        }
        assert!(said > 50 && quiet > 50, "{said} {quiet}");
        mirror.load(vec![row(1, Some(3), false, 700)], Revision(700));
        assert_eq!(mirror.other_item_counts(), BTreeMap::from([(project(3), 1)]), "made afresh");
    }

    fn ulid_of(n: u64) -> ulid::Ulid {
        ulid::Ulid::from_parts(n, n as u128)
    }

    fn seen(who: &MemberId, thread: &ThreadId, rev: u64) -> AnyRow {
        AnyRow::Seen(Seen {
            list: None,
            member: who.clone(),
            row: RowRef::new(RowKind::Thread, thread.to_string()),
            seen_rev: Revision(rev),
            at: 0,
            rev: Revision(rev),
            created_rev: Revision(rev),
        })
    }

    fn rows_of(message: &Bytes) -> Rows {
        match decode::<FeedFrame>(message, 1 << 20).unwrap() {
            FeedFrame::Rows(rows) => rows,
            other => panic!("not rows: {other:?}"),
        }
    }

    /// A project's setup discussion is one of its Discussions from the
    /// start, whoever made the project: a thread's (an agent's) as much as
    /// the member's own, its origin kept as it is.
    #[test]
    fn a_project_setup_discussion_is_a_discussion_whoever_made_it() {
        let made_by = |origin: serde_json::Value, setup: bool| -> Thread {
            serde_json::from_value(serde_json::json!({
                "id": thread(1), "project": "prj_01HZZZZZZZZZZZZZZZZZZZZZZZ", "title": "Project setup",
                "state": "asleep", "origin": origin, "project_setup": setup, "rev": 1, "created_rev": 1
            }))
            .unwrap()
        };
        let agent = serde_json::json!({ "kind": "thread", "thread": thread(2) });
        let facts = thread_facts(&made_by(agent.clone(), true));
        assert!(facts.discussion && facts.members_discussion && !facts.member_origin);
        assert_eq!(facts.origin_thread, Some(thread(2)), "its origin stays the agent's");
        let roles = HashMap::new();
        assert!(is_search_discussion(&facts, &roles));
        // Any other thread an agent started is not, until the member joins.
        let facts = thread_facts(&made_by(agent, false));
        assert!(!facts.discussion && !facts.members_discussion && !is_search_discussion(&facts, &roles));
        let facts = thread_facts(&made_by(serde_json::json!({ "kind": "member", "member": member(3) }), true));
        assert!(facts.discussion && facts.members_discussion && facts.member_origin);
    }

    #[test]
    fn a_held_files_link_and_an_audits_command_never_go_to_a_device() {
        let request = AnyRow::from_json(
            RowKind::AssistantRequest,
            &serde_json::json!({
                "id": "arq_01HZZZZZZZZZZZZZZZZZZZZZZZ", "line": "Sendblue", "conversation": { "kind": "direct" },
                "from": { "kind": "phone", "address": "+15550009999" }, "state": "waiting",
                "held": [{ "id": "m-1", "at": 1, "from": { "kind": "phone", "address": "+15550009999" }, "text": "hi",
                    "parts": [{ "kind": "image", "media_ref": "https://cdn.example/signed?token=SECRET-LINK", "mime": "image/png" }] }],
                "first_seen": 1, "last_seen": 1, "rev": 7, "created_rev": 7
            })
            .to_string(),
        )
        .unwrap();
        let audit = AnyRow::from_json(
            RowKind::AuditEntry,
            &serde_json::json!({
                "id": "aud_01HZZZZZZZZZZZZZZZZZZZZZZZ", "at": 1, "by": { "kind": "hub" }, "summary": "Blocked +1 555 000 9999",
                "subject": { "kind": "request", "id": "arq_01HZZZZZZZZZZZZZZZZZZZZZZZ", "name": "+1 555 000 9999" },
                "command": "assistant.contact.block",
                "undo": { "rows": [{ "row": { "kind": "assistant_request", "id": "arq_01HZZZZZZZZZZZZZZZZZZZZZZZ" }, "before": { "held": [{ "text": "CLEARED-TEXT", "media_ref": "SECRET-LINK" }] }, "after_rev": 8 }] },
                "rev": 8, "created_rev": 8
            })
            .to_string(),
        )
        .unwrap();
        let leaks = |json: &str| ["SECRET-LINK", "CLEARED-TEXT", "assistant.contact.block"].into_iter().filter(|secret| json.contains(secret)).collect::<Vec<_>>();
        // Taken in with the rest, then changed: neither the copy nor a batch
        // nor a catch-up from the record holds what is the hub's alone.
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(vec![request.clone(), audit.clone()], Revision(8));
        let n = index(SyncCollection::Core);
        let whole = String::from_utf8(rows_json(None, None, &[SyncCollection::Core], &[&mirror.whole(n, &anyone())], false)).unwrap();
        assert!(whole.contains("Blocked +1 555 000 9999") && whole.contains("image/png"), "{whole}");
        assert_eq!(leaks(&whole), Vec::<&str>::new(), "{whole}");
        let batch = mirror.apply(vec![Change::Put { row: request.clone() }, Change::Put { row: audit.clone() }], Revision(9));
        let rows = rows_of(&batch.frame(&anyone(), false));
        let sent = serde_json::to_string(&rows.changes).unwrap();
        assert_eq!(leaks(&sent), Vec::<&str>::new(), "{sent}");
        let caught_up: Vec<String> = crate::feed::as_json_for_tests(vec![Change::Put { row: request }, Change::Put { row: audit }], &anyone());
        assert_eq!(leaks(&caught_up.join(",")), Vec::<&str>::new(), "{caught_up:?}");
    }

    /// Wave B: an integration's connection, profiles, places' access and
    /// Allow once grants are core, threads' requests for one open; each
    /// goes to a member's screen whole, on a first sync and as it changes,
    /// and none holds a secret's value (those stay on the machine that
    /// keeps them).
    #[test]
    fn an_integrations_rows_reach_a_screen_and_carry_no_secret() {
        let thread = thread(3);
        let rows = [
            (RowKind::IntegrationConnection, serde_json::json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "github", "default_node_id": "nod_01ARZ3NDEKTSV4RRFFQ69G5F01", "proxy_allowed": false, "created_at": 1, "updated_at": 1, "rev": 2, "created_rev": 2 })),
            (RowKind::IntegrationProfile, serde_json::json!({ "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "wp-cli", "name": "Blog", "slug": "blog", "account_label": "octo", "provider": "site", "fields": { "site": "https://blog.example.com", "username": "octo" }, "created_at": 1, "updated_at": 1, "rev": 3, "created_rev": 3 })),
            (RowKind::IntegrationAccess, serde_json::json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard", "updated_at": 1, "rev": 4, "created_rev": 4 })),
            (RowKind::IntegrationThreadGrant, serde_json::json!({ "id": "igr_01ARZ3NDEKTSV4RRFFQ69G5F01", "thread": thread.to_string(), "place": { "kind": "home" }, "integration_id": "github", "max_capability_tier": "read_only", "expires_at": 9, "created_at": 1, "rev": 5, "created_rev": 5 })),
            (RowKind::IntegrationAccessRequest, serde_json::json!({ "id": "irq_01ARZ3NDEKTSV4RRFFQ69G5F01", "thread": thread.to_string(), "place": { "kind": "home" }, "integration_id": "github", "requested_tier": "standard", "asked_tier": "standard", "reason": "to list pull requests", "created_at": 1, "rev": 6, "created_rev": 6 })),
        ];
        let rows: Vec<AnyRow> = rows.into_iter().map(|(kind, json)| AnyRow::from_json(kind, &json.to_string()).unwrap()).collect();
        let core = index(SyncCollection::Core);
        let open = index(SyncCollection::Open);
        for row in &rows {
            let want = if row.kind() == RowKind::IntegrationAccessRequest { open } else { core };
            assert_eq!(collection_of(row.kind()), Some(want), "{:?}", row.kind());
        }
        assert_eq!(rows[2].row_ref().id, "home/github", "a place's access is kept under its place and integration");
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(rows.clone(), Revision(6));
        let whole = String::from_utf8(rows_json(None, None, &[SyncCollection::Core, SyncCollection::Open], &[&mirror.whole(core, &anyone()), &mirror.whole(open, &anyone())], false)).unwrap();
        for said in ["icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "https://blog.example.com", "\"integration_access\"", "igr_01ARZ3NDEKTSV4RRFFQ69G5F01", "irq_01ARZ3NDEKTSV4RRFFQ69G5F01"] {
            assert!(whole.contains(said), "{said}: {whole}");
        }
        for secret in ["\"secrets\"", "\"secret\"", "password", "token\":"] {
            assert!(!whole.contains(secret), "{secret}: {whole}");
        }
        // As it changes: a profile's new value, then its removal.
        let mut changed = rows[1].clone();
        if let AnyRow::IntegrationProfile(profile) = &mut changed {
            profile.fields.insert("username".into(), "hubot".into());
            profile.rev = Revision(7);
        }
        let batch = mirror.apply(vec![Change::Put { row: changed.clone() }], Revision(7));
        let sent = serde_json::to_string(&rows_of(&batch.frame(&anyone(), false)).changes).unwrap();
        assert!(sent.contains("hubot"), "{sent}");
        let batch = mirror.apply(vec![Change::Gone { row: changed.row_ref(), rev: Revision(8) }], Revision(8));
        let sent = serde_json::to_string(&rows_of(&batch.frame(&anyone(), false)).changes).unwrap();
        assert!(sent.contains("ipf_01ARZ3NDEKTSV4RRFFQ69G5F01") && sent.contains("gone"), "{sent}");
        assert!(mirror.delta(core, &anyone(), Revision(6), false).iter().any(|change| change.contains("ipf_01ARZ3NDEKTSV4RRFFQ69G5F01")), "a screen behind catches up from the copy");
    }

    /// The skills and MCP servers the hub keeps are core: each goes to a
    /// member's screen whole (Settings, Skills and MCP servers), on a first
    /// sync and as it changes, keyed by its id. An MCP server's secrets go
    /// by name alone, never by value.
    #[test]
    fn skills_and_mcp_servers_reach_a_screen_and_carry_no_secret_value() {
        let rows = [
            (RowKind::Skill, serde_json::json!({ "id": "skl_01ARZ3NDEKTSV4RRFFQ69G5F01", "slug": "clean-copy", "name": "clean-copy", "description": "Cut copy that shouldn't exist", "on": true, "bundle_hash": "sha256:00", "files": [{ "path": "SKILL.md", "sha256": "00", "size": 12 }], "total_bytes": 12, "version": 1, "updated_at": 1, "rev": 2, "created_rev": 2 })),
            (RowKind::McpServer, serde_json::json!({ "id": "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01", "name": "github", "host_node": "nod_01ARZ3NDEKTSV4RRFFQ69G5F01", "transport": { "kind": "stdio", "command": "gh-mcp" }, "secrets": [{ "name": "GITHUB_TOKEN", "secret_ref": "mcp/mcp_01ARZ3NDEKTSV4RRFFQ69G5F01/GITHUB_TOKEN", "value": "ghp_not_for_a_screen" }], "on": true, "status": "ok", "tool_count": 3, "updated_at": 1, "rev": 3, "created_rev": 3 })),
        ];
        let rows: Vec<AnyRow> = rows.into_iter().map(|(kind, json)| AnyRow::from_json(kind, &json.to_string()).unwrap()).collect();
        let core = index(SyncCollection::Core);
        for row in &rows {
            assert_eq!(collection_of(row.kind()), Some(core), "{:?}", row.kind());
        }
        assert_eq!(rows[0].row_ref().id, "skl_01ARZ3NDEKTSV4RRFFQ69G5F01", "a skill is kept under its id");
        assert_eq!(rows[1].row_ref().id, "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01", "an MCP server is kept under its id");
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(rows.clone(), Revision(3));
        let whole = String::from_utf8(rows_json(None, None, &[SyncCollection::Core], &[&mirror.whole(core, &anyone())], false)).unwrap();
        for said in ["\"skill\"", "skl_01ARZ3NDEKTSV4RRFFQ69G5F01", "SKILL.md", "\"mcp_server\"", "mcp_01ARZ3NDEKTSV4RRFFQ69G5F01", "GITHUB_TOKEN"] {
            assert!(whole.contains(said), "{said}: {whole}");
        }
        assert!(!whole.contains("ghp_not_for_a_screen"), "a secret's value never reaches a screen: {whole}");
        // As it changes: a skill turned off, then an MCP server removed.
        let mut changed = rows[0].clone();
        if let AnyRow::Skill(skill) = &mut changed {
            skill.on = false;
            skill.version = 2;
            skill.rev = Revision(4);
        }
        let batch = mirror.apply(vec![Change::Put { row: changed }], Revision(4));
        let sent = serde_json::to_string(&rows_of(&batch.frame(&anyone(), false)).changes).unwrap();
        assert!(sent.contains("skl_01ARZ3NDEKTSV4RRFFQ69G5F01") && sent.contains("\"version\":2"), "{sent}");
        let batch = mirror.apply(vec![Change::Gone { row: rows[1].row_ref(), rev: Revision(5) }], Revision(5));
        let sent = serde_json::to_string(&rows_of(&batch.frame(&anyone(), false)).changes).unwrap();
        assert!(sent.contains("mcp_01ARZ3NDEKTSV4RRFFQ69G5F01") && sent.contains("gone"), "{sent}");
        assert!(mirror.delta(core, &anyone(), Revision(3), false).iter().any(|change| change.contains("skl_01ARZ3NDEKTSV4RRFFQ69G5F01")), "a screen behind catches up from the copy");
    }

    #[test]
    fn a_frame_put_together_from_json_reads_as_rows() {
        let a = member(1);
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(Vec::new(), Revision(4));
        let batch = mirror.apply(
            vec![
                Change::Put { row: seen(&a, &thread(1), 5) },
                Change::Put { row: ask(2, Some(&a), 6) },
                Change::Gone { row: RowRef::new(RowKind::Thread, thread(9).to_string()), rev: Revision(6) },
            ],
            Revision(6),
        );
        assert_eq!((batch.from, batch.to), (Revision(4), Revision(6)));
        // Every row goes to every client, whoever it names. That a row the
        // copy never held is gone is told to no one connected: none of
        // them can have it. It is kept for a client that catches up.
        let rows = rows_of(&batch.frame(&anyone(), false));
        assert_eq!((rows.from, rows.to), (Some(Revision(4)), Some(Revision(6))));
        assert_eq!(
            rows.changes,
            vec![Change::Put { row: seen(&a, &thread(1), 5) }, Change::Put { row: ask(2, Some(&a), 6) }]
        );
        // The message is made once, however many clients it goes to.
        assert_eq!(batch.frame(&anyone(), false).as_ptr(), batch.frame(&anyone(), false).as_ptr());
        assert_eq!(mirror.delta(2, &anyone(), Revision(4), false).len(), 2);

        let whole = rows_json(None, None, &[SyncCollection::Threads], &[&mirror.whole(2, &anyone())], false);
        let rows: Rows = match serde_json::from_slice::<FeedFrame>(&whole).unwrap() {
            FeedFrame::Rows(rows) => rows,
            other => panic!("not rows: {other:?}"),
        };
        assert_eq!(rows.reset, vec![SyncCollection::Threads]);
        assert_eq!(rows.changes, vec![Change::Put { row: seen(&a, &thread(1), 5) }]);
        assert!(rows.to.is_none());
    }

    /// A closed ask is out of the copy, and may be open on a screen of its
    /// own all the same: that it moved on is told each time, as gone, and to
    /// a screen that catches up. No other kind's is (above).
    #[test]
    fn a_closed_ask_that_moves_on_is_told_as_gone_each_time() {
        let a = member(1);
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(vec![ask(2, Some(&a), 3)], Revision(4));
        let row = ask(2, Some(&a), 3).row_ref();
        for rev in [5, 6] {
            let gone = Change::Gone { row: row.clone(), rev: Revision(rev) };
            let batch = mirror.apply(vec![gone.clone()], Revision(rev));
            assert_eq!(rows_of(&batch.frame(&anyone(), false)).changes, vec![gone], "at {rev}");
        }
        let behind = mirror.delta(collection_of(RowKind::Ask).unwrap(), &anyone(), Revision(5), false);
        assert_eq!(behind.len(), 1, "{behind:?}");
    }

    #[test]
    fn a_row_that_left_and_came_back_is_there_at_the_end() {
        let a = member(1);
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(vec![seen(&a, &thread(1), 2)], Revision(2));
        let key = seen(&a, &thread(1), 2).row_ref();
        mirror.apply(vec![Change::Gone { row: key.clone(), rev: Revision(3) }], Revision(3));
        assert!(mirror.seen[&a].is_empty());
        assert_eq!(mirror.tombs(2).0, 1);
        mirror.apply(vec![Change::Put { row: seen(&a, &thread(1), 5) }], Revision(5));
        // Back after it left: the row as it is now says all, and its
        // marker is let go.
        let delta = mirror.delta(2, &anyone(), Revision(2), false);
        let last: Change = serde_json::from_str(delta.last().unwrap()).unwrap();
        assert_eq!(last, Change::Put { row: seen(&a, &thread(1), 5) });
        assert_eq!(delta.len(), 1);
        assert_eq!(mirror.tombs(2).0, 0);
        // From after it left, only the row as it is now.
        assert_eq!(mirror.delta(2, &anyone(), Revision(3), false).len(), 1);
        assert!(mirror.delta(2, &anyone(), Revision(5), false).is_empty());
    }

    fn ask(n: u64, to: Option<&MemberId>, rev: u64) -> AnyRow {
        let by = pill_proto::Actor::Thread { thread: thread(n) };
        AnyRow::Ask(pill_proto::Ask {
            retention_sources: Default::default(),
            merged: Vec::new(),
            combined: None,
            on_channel: None,
            channel_prompt: None,
            from: pill_proto::AskFrom::Pill,
            id: AskId::from_ulid(ulid_of(n)),
            item: None,
            thread: Some(thread(n)),
            to: to.cloned(),
            title: "Which one?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            for_hive: None,
            for_hive_sandbox: None,
            via: None,
            state: pill_proto::AskState::Open,
            parts: Vec::new(),
            together: false,
            raised: pill_proto::Stamp { by, at: 0 },
            withdrawn: None,
            held: None,
            surfaced_at: None,
            surfaced_rev: None,
            proved: Vec::new(),
            turn: None,
            project: None,
            behind: 0,
            own_rev: None,
            pinned_deliverables_count: 0,
            pins_rev: Revision::ZERO,
            rev: Revision(rev),
            created_rev: Revision(1),
            brief: Default::default(),
            blocks: Vec::new(),
            updates: Vec::new(),
            retired_parts: Vec::new(),
            record_raised: false,
            always_scope: None,
            from_routine: None,
        })
    }

    #[test]
    fn a_first_screen_takes_what_the_list_shows_first_never_threads_it_does_not_list() {
        let project = "prj_01HZZZZZZZZZZZZZZZZZZZZZZZ";
        let member = serde_json::json!({ "kind": "member", "member": member(1).to_string() });
        let row = |n: u64, project: Option<&str>, state: &str, origin: &serde_json::Value, extra: serde_json::Value| {
            let mut json = serde_json::json!({ "id": thread(n).to_string(), "project": project, "state": state, "origin": origin, "rev": n, "created_rev": n });
            for (k, v) in extra.as_object().unwrap() {
                json[k] = v.clone();
            }
            AnyRow::from_json(RowKind::Thread, &json.to_string()).unwrap()
        };
        let none = serde_json::json!({});
        let mut rows = Vec::new();
        // Home: 300 of the member's threads at rest, made 1..=300 (the newest made last).
        for n in 1..=300 {
            rows.push(row(n, None, "asleep", &member, none.clone()));
        }
        // An old one pinned: first in the list. An old one the member put in
        // order: after every one never put in order (a list puts an empty
        // `rank` first), so past the first screen here.
        rows.push(row(1_001, None, "asleep", &member, serde_json::json!({ "pinned": true })));
        rows.push(row(1_002, None, "asleep", &member, serde_json::json!({ "rank": "a00000" })));
        // Never listed, however new: a routine's runs, a helper, a hidden check-in; warm or at rest.
        let routine = serde_json::json!({ "kind": "routine", "routine": "rtn_01HZZZZZZZZZZZZZZZZZZZZZZZ" });
        for n in 0..50 {
            rows.push(row(2_000 + n, None, if n % 2 == 0 { "warm" } else { "asleep" }, &routine, none.clone()));
        }
        let helper = serde_json::json!({ "kind": "thread", "thread": thread(1).to_string() });
        rows.push(row(3_000, None, "warm", &helper, serde_json::json!({ "parent": { "thread": thread(1).to_string(), "as": "helper" } })));
        rows.push(row(3_001, None, "asleep", &serde_json::json!({ "kind": "hub", "why": "Hive check-in", "hidden": true }), none.clone()));
        // Archived, though pinned; and one that runs, though no list shows it.
        rows.push(row(3_002, None, "archived", &member, serde_json::json!({ "pinned": true })));
        rows.push(row(3_003, None, "running", &routine, none.clone()));
        // A project's: its discussions, a worker dispatched on an item at rest, a warm discussion.
        rows.push(row(4_000, Some(project), "asleep", &member, none.clone()));
        rows.push(row(4_001, Some(project), "warm", &member, none.clone()));
        let dispatched = serde_json::json!({ "kind": "hub", "why": "work", "scope": { "kind": "item", "item": "itm_01HZZZZZZZZZZZZZZZZZZZZZZZ" } });
        rows.push(row(4_002, Some(project), "asleep", &dispatched, none.clone()));
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(rows, Revision(5_000));

        let home = mirror.first_threads(None);
        for n in [1_001, 3_003] {
            assert!(home.contains(&thread(n)), "thread {n} is not on the first screen");
        }
        for n in (2_000..2_050).chain([3_000, 3_001, 3_002]) {
            assert!(!home.contains(&thread(n)), "thread {n} is no listed thread at rest, or is archived");
        }
        // The 200 newest made of those never put in order, beside the pinned one and the one running.
        assert_eq!(home.len(), 200 + 2);
        for n in 101..=300 {
            assert!(home.contains(&thread(n)), "thread {n} is among the newest made");
        }
        assert!(!home.contains(&thread(100)) && !home.contains(&thread(1_002)));
        assert!(home.iter().all(|t| mirror.threads[t].project.is_none()));

        let here = mirror.first_threads(Some(&ProjectId::parse(project).unwrap()));
        assert_eq!(here, [thread(4_000), thread(4_001)].into_iter().collect::<HashSet<_>>());
    }

    /// A member's thread at rest on Home, made at `n`, with `extra` fields.
    fn home_thread(n: u64, extra: serde_json::Value) -> AnyRow {
        let mut row = serde_json::json!({ "id": thread(n).to_string(), "project": null, "state": "asleep", "origin": { "kind": "member", "member": member(1).to_string() }, "rev": n, "created_rev": n });
        for (k, v) in extra.as_object().unwrap() {
            row[k] = v.clone();
        }
        AnyRow::from_json(RowKind::Thread, &row.to_string()).unwrap()
    }

    /// Listed as the client's `THREAD_ORDER` has it (`client/sync/test/lists.test.ts`
    /// holds the same rows to the same order), whole or a page at a time.
    #[test]
    fn a_page_lists_pinned_then_last_bumped_then_newest_then_placed() {
        let rows = vec![
            home_thread(1, serde_json::json!({ "bumped_rev": 90 })),
            home_thread(2, serde_json::json!({})),
            home_thread(3, serde_json::json!({})),
            home_thread(4, serde_json::json!({ "rank": "b00000", "bumped_rev": 99 })),
            home_thread(5, serde_json::json!({ "rank": "a00000" })),
            home_thread(6, serde_json::json!({ "bumped_rev": 80 })),
            home_thread(7, serde_json::json!({ "pinned": true, "rank": "a00000" })),
            home_thread(8, serde_json::json!({ "pinned": true })),
            home_thread(70, serde_json::json!({ "bumped_rev": 70 })),
        ];
        let expected: Vec<String> = [8, 7, 1, 6, 70, 3, 2, 5, 4].into_iter().map(|n| thread(n).to_string()).collect();
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(rows, Revision(100));
        let filters = ThreadsPageFilters::read(None, None, None, None, None, None).unwrap();
        for limit in 1..=9 {
            let mut got = Vec::new();
            let mut after: Option<PageKey> = None;
            loop {
                let page = mirror.threads_page(&member(1), None, true, ThreadPageBucket::Listed, after.as_ref(), Some(limit), &filters).unwrap();
                got.extend(page_threads(&page));
                assert!(got.len() <= expected.len(), "a page came twice: {got:?}");
                let Some(cursor) = page.next_cursor else { break };
                assert_eq!(serde_json::from_str::<serde_json::Value>(&cursor).unwrap().as_array().unwrap().len(), 5, "{cursor}");
                after = Some(PageKey::read(&cursor, PageOrder::Listed).unwrap());
            }
            assert_eq!(got, expected, "{limit} at a time");
        }

        // A cursor from before threads were bumped goes on past the ones
        // never bumped, as it did.
        let old = PageKey::read(&serde_json::json!([false, null, 3, thread(3).to_string()]).to_string(), PageOrder::Listed).unwrap();
        let page = mirror.threads_page(&member(1), None, true, ThreadPageBucket::Listed, Some(&old), Some(50), &filters).unwrap();
        assert_eq!(page_threads(&page), expected[6..]);
    }

    #[test]
    fn a_listed_cursor_reads_back_with_or_without_a_bump_and_nothing_else_does() {
        let id = thread(1).to_string();
        let rank = Some(Rank::first());
        for (rank, bumped) in [(None, None), (None, Some(Revision(9))), (rank.clone(), None), (rank.clone(), Some(Revision(9)))] {
            let key = PageKey::Listed(Reverse(true), rank, Reverse(bumped), Reverse(Revision(4)), id.clone());
            assert_eq!(PageKey::read(&key.cursor(), PageOrder::Listed), Ok(key));
        }
        let old = PageKey::read(&serde_json::json!([false, Rank::first(), 4, id]).to_string(), PageOrder::Listed);
        assert_eq!(old, Ok(PageKey::Listed(Reverse(false), rank, Reverse(None), Reverse(Revision(4)), id.clone())));
        for bad in [
            serde_json::json!([false, null, id]),
            serde_json::json!([false, null, "9", 4, id]),
            serde_json::json!([false, null, -1, 4, id]),
            serde_json::json!([false, null, 9, null, id]),
            serde_json::json!([false, null, 9, 4, 4, id]),
        ] {
            assert!(PageKey::read(&bad.to_string(), PageOrder::Listed).is_err(), "{bad}");
        }
    }

    /// Past a list's limit, a first screen and a working set keep an old
    /// thread the member just wrote in, and drop the last of the list.
    #[test]
    fn a_bumped_thread_is_on_the_first_screen_and_in_the_working_set() {
        let most = (FIRST_HOME_MOST + 10) as u64;
        let load = |extra: serde_json::Value| {
            let mut rows = vec![home_thread(1, extra)];
            rows.extend((2..=most).map(|n| home_thread(n, serde_json::json!({}))));
            let mut mirror = Mirror::new(Packing::default(), 100);
            mirror.load(rows, Revision(5_000));
            mirror
        };
        let elsewhere = ProjectId::parse("prj_01HZZZZZZZZZZZZZZZZZZZZZZZ").unwrap();
        for (extra, held) in [(serde_json::json!({}), false), (serde_json::json!({ "bumped_rev": 4_000 }), true)] {
            let mirror = load(extra);
            let first = mirror.first_threads(None);
            assert_eq!((first.len(), first.contains(&thread(1))), (FIRST_HOME_MOST, held));
            for (on_screen, size) in [(None, WORKING_SET_ACTIVE_PLACE_MOST), (Some(&elsewhere), WORKING_SET_HOME_MOST)] {
                let set = mirror.working_set_threads(on_screen, &HashSet::new());
                assert_eq!((set.len(), set.contains(&thread(1))), (size, held));
            }
        }
    }

    /// The ids of the threads a page holds, in its order.
    fn page_threads(page: &PageOut) -> Vec<String> {
        page.rows
            .iter()
            .filter_map(|row| {
                let v: serde_json::Value = serde_json::from_str(row).unwrap();
                (v["kind"] == "thread").then(|| v["row"]["id"].as_str().unwrap().to_owned())
            })
            .collect()
    }

    fn outcome_row(id: &OutcomeId, parent: Option<&OutcomeId>, project: &str) -> AnyRow {
        AnyRow::from_json(
            RowKind::Outcome,
            &serde_json::json!({ "id": id, "project": project, "parent": parent, "title": "An outcome", "rank": "000001", "state": "open", "rev": 1, "created_rev": 1 })
                .to_string(),
        )
        .unwrap()
    }

    /// A page asked for one outcome's check-ins (`threads_page_scopes`)
    /// holds the hub's workers that bear on it, its parts at any depth or
    /// their tasks, however many newer ones of other outcomes there are;
    /// never the project's own nor one from before scopes.
    #[test]
    fn a_page_scoped_to_an_outcome_holds_its_parts_and_tasks_workers_alone() {
        let project = "prj_01HZZZZZZZZZZZZZZZZZZZZZZZ";
        let out = |n: u64| OutcomeId::from_ulid(ulid_of(1_000 + n));
        let item = |n: u64| ItemId::from_ulid(ulid_of(2_000 + n));
        let (root, part, deep, other, loop_a, loop_b) = (out(1), out(2), out(3), out(4), out(5), out(6));
        let worker = |n: u64, scope: serde_json::Value, outcomes: serde_json::Value| {
            AnyRow::from_json(
                RowKind::Thread,
                &serde_json::json!({ "id": thread(n).to_string(), "project": project, "state": "asleep", "outcomes": outcomes, "last_at": n,
                    "origin": { "kind": "hub", "why": "Hive check-in", "hidden": true, "scope": scope }, "rev": n, "created_rev": n })
                .to_string(),
            )
            .unwrap()
        };
        let on_outcome = |o: &OutcomeId| serde_json::json!({ "kind": "outcome", "outcome": o });
        let on_item = |i: &ItemId| serde_json::json!({ "kind": "item", "item": i });
        let none = serde_json::json!([]);
        let mut rows = vec![
            outcome_row(&root, None, project),
            outcome_row(&part, Some(&root), project),
            outcome_row(&deep, Some(&part), project),
            outcome_row(&other, None, project),
            // A loop of parents (never written, but read once round if it were).
            outcome_row(&loop_a, Some(&loop_b), project),
            outcome_row(&loop_b, Some(&loop_a), project),
            // Ours, the oldest of all: on the outcome, on a part two deep, on
            // an open task of a part, and on a task linked to the outcome.
            worker(1, on_outcome(&root), none.clone()),
            worker(2, on_outcome(&deep), none.clone()),
            worker(3, on_item(&item(1)), none.clone()),
            worker(4, on_item(&item(9)), serde_json::json!([part])),
            // Not ours: another outcome's, its task's, the project's, and one from before scopes.
            worker(5, on_outcome(&other), none.clone()),
            worker(6, on_item(&item(2)), none.clone()),
            worker(7, serde_json::json!({ "kind": "project", "project": project }), none.clone()),
        ];
        rows.push(
            AnyRow::from_json(
                RowKind::Thread,
                &serde_json::json!({ "id": thread(8).to_string(), "project": project, "state": "asleep", "origin": { "kind": "hub", "why": "Hive check-in", "hidden": true }, "rev": 8, "created_rev": 8 })
                    .to_string(),
            )
            .unwrap(),
        );
        // 100 newer check-ins of another outcome: they never crowd ours out.
        rows.extend((100..200).map(|n| worker(n, on_outcome(&other), none.clone())));
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(rows, Revision(300));
        mirror.items.insert(item(1), ItemFacts { project: None, outcome: Some(deep.clone()), rank: Rank::first(), created: Revision(1), claim: None, stuck: false, held_by_member: false });
        mirror.items.insert(item(2), ItemFacts { project: None, outcome: Some(other.clone()), rank: Rank::first(), created: Revision(1), claim: None, stuck: false, held_by_member: false });

        assert_eq!(mirror.outcome_subtree(&root), HashSet::from([root.clone(), part.clone(), deep.clone()]));
        assert_eq!(mirror.outcome_subtree(&deep), HashSet::from([deep.clone()]));
        assert_eq!(mirror.outcome_subtree(&loop_a), HashSet::from([loop_a.clone(), loop_b.clone()]), "a loop is read once round");
        let unknown = out(77);
        assert_eq!(mirror.outcome_subtree(&unknown), HashSet::from([unknown.clone()]), "an outcome the copy does not hold is itself");

        let who = member(1);
        let page = |m: &Mirror, o: &OutcomeId, after: Option<&PageKey>, limit: u32| {
            let filters = ThreadsPageFilters::read(None, Some(true), None, None, None, None).unwrap().scoped(Some(o), None);
            m.threads_page(&who, Some(&ProjectId::parse(project).unwrap()), false, ThreadPageBucket::Agent, after, Some(limit), &filters).unwrap()
        };
        let got = page(&mirror, &root, None, 50);
        assert_eq!((got.total, got.has_more), (4, false));
        assert_eq!(page_threads(&got), [4, 3, 2, 1].map(|n| thread(n).to_string()), "newest first, ours alone");
        // Over two pages, the cursor and total of the narrowed list.
        let first = page(&mirror, &root, None, 3);
        assert_eq!((first.total, first.has_more, page_threads(&first).len()), (4, true, 3));
        let after = PageKey::read(first.next_cursor.as_deref().unwrap(), PageOrder::Recent).unwrap();
        let second = page(&mirror, &root, Some(&after), 3);
        assert_eq!((second.total, second.has_more), (4, false));
        assert_eq!(page_threads(&second), [thread(1).to_string()]);
        // A part's page holds its own and its task's, not its parent's.
        assert_eq!(page_threads(&page(&mirror, &deep, None, 50)), [3, 2].map(|n| thread(n).to_string()));
        // Another outcome's holds its 101, and an outcome with none is empty.
        assert_eq!(page(&mirror, &other, None, 50).total, 102);
        let empty = page(&mirror, &unknown, None, 50);
        assert_eq!((empty.total, empty.has_more, empty.rows.len()), (0, false, 0));

        // A part that goes takes its workers with it.
        mirror.apply(vec![Change::Gone { row: RowRef::new(RowKind::Outcome, deep.to_string()), rev: Revision(301) }], Revision(301));
        assert!(!mirror.outcomes.contains_key(&deep));
        assert_eq!(page_threads(&page(&mirror, &root, None, 50)), [4, 1].map(|n| thread(n).to_string()), "the deep part's workers are no longer read as ours");
    }

    /// A page narrowed by `search_kind` is the Discussions, or every other
    /// thread, as search tells them apart; a hidden check-in is neither.
    #[test]
    fn a_page_scoped_by_search_kind_splits_discussions_from_threads() {
        let project = "prj_01HZZZZZZZZZZZZZZZZZZZZZZZ";
        let role = |n: u64, scope: serde_json::Value, project_role: serde_json::Value| {
            AnyRow::from_json(
                RowKind::Role,
                &serde_json::json!({ "id": RoleId::from_ulid(ulid_of(3_000 + n)), "scope": scope, "name": "A role", "project_role": project_role, "rev": 1, "created_rev": 1 })
                    .to_string(),
            )
            .unwrap()
        };
        let hive = RoleId::from_ulid(ulid_of(3_001));
        let workhorse = RoleId::from_ulid(ulid_of(3_002));
        let workspace = RoleId::from_ulid(ulid_of(3_003));
        let t = |n: u64, origin: serde_json::Value, role: Option<&RoleId>, extra: serde_json::Value| {
            let mut row = serde_json::json!({ "id": thread(n).to_string(), "project": project, "state": "archived", "origin": origin, "role": role, "title": format!("Plan {n}"), "last_at": n, "rev": n, "created_rev": n });
            for (k, v) in extra.as_object().unwrap() {
                row[k] = v.clone();
            }
            AnyRow::from_json(RowKind::Thread, &row.to_string()).unwrap()
        };
        let by_member = serde_json::json!({ "kind": "member", "member": member(1) });
        let by_thread = serde_json::json!({ "kind": "thread", "thread": thread(999) });
        let rows = vec![
            role(1, serde_json::json!({ "kind": "project", "project": project }), serde_json::json!("hive")),
            role(2, serde_json::json!({ "kind": "project", "project": project }), serde_json::json!("workhorse")),
            role(3, serde_json::json!({ "kind": "workspace" }), serde_json::Value::Null),
            // Discussions: the member's with Hive, with no role, one an agent opened the member wrote in, a member's under a workspace role.
            t(1, by_member.clone(), Some(&hive), serde_json::json!({})),
            t(2, by_member.clone(), None, serde_json::json!({})),
            t(3, by_thread.clone(), Some(&hive), serde_json::json!({ "joined_at": 5 })),
            t(4, by_member.clone(), Some(&workspace), serde_json::json!({})),
            // Threads: a workhorse's, an agent's Hive thread no member touched, a workspace role's with outcomes, a helper, a routine's run.
            t(5, by_member.clone(), Some(&workhorse), serde_json::json!({})),
            t(6, by_thread.clone(), Some(&hive), serde_json::json!({})),
            t(7, by_member.clone(), Some(&workspace), serde_json::json!({ "outcomes": [OutcomeId::from_ulid(ulid_of(1_001))] })),
            t(8, by_member.clone(), Some(&hive), serde_json::json!({ "parent": { "thread": thread(999), "as": "helper" } })),
            t(9, serde_json::json!({ "kind": "routine", "routine": RoutineId::from_ulid(ulid_of(4_001)), "listed": true }), None, serde_json::json!({})),
            // Neither: a hidden check-in.
            t(10, serde_json::json!({ "kind": "hub", "why": "Hive check-in", "hidden": true }), None, serde_json::json!({})),
        ];
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(rows, Revision(20));
        let who = member(1);
        let ids = |kind: Option<ThreadSearchKind>| {
            let filters = ThreadsPageFilters::read(Some("plan"), None, None, None, None, None).unwrap().scoped(None, kind);
            let got = mirror.threads_page(&who, Some(&ProjectId::parse(project).unwrap()), false, ThreadPageBucket::All, None, Some(50), &filters).unwrap();
            let mut ids = page_threads(&got);
            assert_eq!(got.total as usize, ids.len());
            ids.sort();
            ids
        };
        let of = |ns: &[u64]| {
            let mut ids: Vec<String> = ns.iter().map(|n| thread(*n).to_string()).collect();
            ids.sort();
            ids
        };
        assert_eq!(ids(Some(ThreadSearchKind::Discussions)), of(&[1, 2, 3, 4]));
        assert_eq!(ids(Some(ThreadSearchKind::Threads)), of(&[5, 6, 7, 8, 9]));
        assert_eq!(ids(None), of(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]), "unscoped, as before");
    }

    #[test]
    fn a_scoped_hidden_worker_is_never_a_discussion_and_keeps_its_scope() {
        let project = "prj_01HZZZZZZZZZZZZZZZZZZZZZZZ";
        let hub_thread = |n: u64, origin: serde_json::Value| {
            AnyRow::from_json(
                RowKind::Thread,
                &serde_json::json!({ "id": thread(n).to_string(), "project": project, "state": "warm", "origin": origin, "rev": n, "created_rev": n }).to_string(),
            )
            .unwrap()
        };
        let scopes = [
            serde_json::json!({ "kind": "item", "item": "itm_01HZZZZZZZZZZZZZZZZZZZZZZZ" }),
            serde_json::json!({ "kind": "outcome", "outcome": "out_01HZZZZZZZZZZZZZZZZZZZZZZZ" }),
            serde_json::json!({ "kind": "project", "project": project }),
        ];
        let mut rows: Vec<AnyRow> = scopes
            .iter()
            .enumerate()
            .map(|(n, scope)| hub_thread(n as u64 + 1, serde_json::json!({ "kind": "hub", "why": "Hive check-in", "hidden": true, "scope": scope })))
            .collect();
        // One from before scopes, and a discussion the hub opened.
        rows.push(hub_thread(4, serde_json::json!({ "kind": "hub", "why": "Hive check-in", "hidden": true })));
        rows.push(hub_thread(5, serde_json::json!({ "kind": "hub", "why": "A wake" })));
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(rows.clone(), Revision(5));
        for n in 1..=4 {
            assert!(!mirror.threads[&thread(n)].discussion, "hidden worker {n} is no discussion");
        }
        assert!(mirror.threads[&thread(5)].discussion, "a hub discussion is listed");
        // What goes to a device keeps the scope as the hub wrote it.
        let sent = String::from_utf8(rows_json(None, None, &[SyncCollection::Threads], &[&mirror.whole(index(SyncCollection::Threads), &anyone())], false)).unwrap();
        for scope in [
            r#""scope":{"kind":"item","item":"itm_01HZZZZZZZZZZZZZZZZZZZZZZZ"}"#,
            r#""scope":{"kind":"outcome","outcome":"out_01HZZZZZZZZZZZZZZZZZZZZZZZ"}"#,
            r#""scope":{"kind":"project","project":"prj_01HZZZZZZZZZZZZZZZZZZZZZZZ"}"#,
        ] {
            assert!(sent.contains(scope), "{scope} in {sent}");
        }
        let AnyRow::Thread(first) = &rows[0] else { unreachable!() };
        assert!(matches!(first.origin.hub_scope(), Some(pill_proto::ReactionScope::Item { .. })));
        let AnyRow::Thread(legacy) = &rows[3] else { unreachable!() };
        assert_eq!(legacy.origin.hub_scope(), None);
    }

    /// A thread row as a busy workspace has them: fields a list never
    /// draws beside those it does.
    fn busy_thread(n: u64, rev: u64, line: &str) -> AnyRow {
        AnyRow::from_json(
            RowKind::Thread,
            &serde_json::json!({
                "id": thread(n).to_string(), "title": format!("Thread {n}: the sync engine's catch-up"), "state": "asleep",
                "origin": { "kind": "member", "member": member(1).to_string() },
                "paths": ["/Volumes/External/pill/crates/sync/src/mirror.rs", "/Volumes/External/pill/crates/sync/src/feed.rs"],
                "effort": "high", "last_line": line, "last_seq": rev, "last_at": rev, "rev": rev, "created_rev": n
            })
            .to_string(),
        )
        .unwrap()
    }

    /// A change in JSON as a client keys it: `(kind, id)`, and the row put
    /// (none when it left).
    fn keyed(json: &str) -> ((String, String), Option<serde_json::Value>) {
        let change: serde_json::Value = serde_json::from_str(json).unwrap();
        let row = &change["row"];
        if change["change"] == "gone" {
            return ((row["kind"].as_str().unwrap().into(), row["id"].as_str().unwrap().into()), None);
        }
        let kind = row["kind"].as_str().unwrap().to_string();
        let held = &row["row"];
        let id = match kind.as_str() {
            "seen" => AnyRow::from_json(RowKind::Seen, &held.to_string()).unwrap().row_ref().id,
            _ => held["id"].as_str().unwrap().to_string(),
        };
        ((kind, id), Some(held.clone()))
    }

    /// The scale the spec names: 16,710 threads, a phone asleep behind
    /// 200,000 revisions that touched 150 of them (and whose seen rows went
    /// and came back 50,000 times). It is sent those 150 rows, cut to what
    /// a list draws, as changes from the copy: never the thread index
    /// whole. What it holds after is what the copy holds.
    #[test]
    fn a_phone_asleep_behind_two_hundred_thousand_revisions_gets_only_the_rows_that_changed() {
        const THREADS: u64 = 16_710;
        const GAP: u64 = 200_000;
        const TOUCHED: u64 = 150;
        let a = member(1);
        let base = THREADS + 10;
        let n = index(SyncCollection::Threads);
        let mut mirror = Mirror::new(Packing::default(), crate::Config::default().markers_kept);
        mirror.load((1..=THREADS).map(|t| busy_thread(t, t, "Loaded.")).collect(), Revision(base));
        let before: HashMap<(String, String), serde_json::Value> = mirror.whole(n, &anyone()).iter().map(|json| keyed(json)).map(|(key, row)| (key, row.unwrap())).collect();
        let have = Have::all(Revision(base));

        // Batches as the pump takes them: 20 revisions each.
        let mut raw_gone = 0u64;
        let mut changes = Vec::new();
        for rev in base + 1..=base + GAP {
            let t = rev % TOUCHED + 1;
            changes.push(match rev % 4 {
                0 => {
                    raw_gone += 1;
                    Change::Gone { row: seen(&a, &thread(t), rev).row_ref(), rev: Revision(rev) }
                }
                1 => Change::Put { row: seen(&a, &thread(t), rev) },
                _ => Change::Put { row: busy_thread(t, rev, &format!("Said at {rev}.")) },
            });
            if changes.len() == 20 {
                mirror.apply(std::mem::take(&mut changes), Revision(rev));
            }
        }
        mirror.apply(changes, Revision(base + GAP));

        // One marker for each row at most, so the floor never moved: the
        // copy answers, as changes.
        assert_eq!(raw_gone, GAP / 4, "the old copy kept a marker for each of these");
        let (tombs, floor) = mirror.tombs(n);
        assert!(tombs <= TOUCHED as usize, "{tombs} markers");
        assert_eq!(floor, Revision(base), "the floor moved");
        assert_eq!(mirror.plan(&have), [Tier::Memory; 3]);
        let unique = mirror.changed_since(n, have.threads, usize::MAX - 1);
        assert!(unique <= 2 * TOUCHED as usize, "{unique} rows changed");
        assert!(!mirror.too_changed(n, have.threads, crate::Config::default().whole_over));

        // Encoded and deflated as a catch-up's frame.
        let packing = Packing::default();
        let made = std::time::Instant::now();
        let delta = mirror.delta(n, &anyone(), have.threads, true);
        let json = rows_json(None, None, &[], &[&delta], true);
        let wire = pack(&json, packing);
        let took = made.elapsed();
        let whole_made = std::time::Instant::now();
        let whole_json = rows_json(None, None, &[SyncCollection::Threads], &[&mirror.whole(n, &anyone())], false);
        let whole_wire = pack(&whole_json, packing);
        let whole_took = whole_made.elapsed();
        println!(
            "scale: {THREADS} threads, {GAP} revisions, {TOUCHED} touched -> {} changes, {} B json, {} B wire, {:?} (whole: {} B json, {} B wire, {:?}); {tombs} markers for {raw_gone} leavings",
            delta.len(), json.len(), wire.len(), took, whole_json.len(), whole_wire.len(), whole_took
        );
        assert_eq!(delta.len(), unique);
        assert!(json.len() <= crate::Config::default().parts_chunk_bytes, "one frame");
        assert!(wire.len() < 32 * 1024, "{} bytes on the wire", wire.len());
        assert!(wire.len() * 50 < whole_wire.len(), "{} against {} whole", wire.len(), whole_wire.len());

        // Every thread put is cut; applied to what the phone had, it holds
        // what the copy holds (a cut row as the cut of the copy's).
        let rows = rows_of(&wire);
        assert!(rows.slim && rows.reset.is_empty());
        let cut: HashMap<(String, String), serde_json::Value> =
            mirror.whole_split(n, &anyone(), true, &|_, _| true)[0].iter().map(|json| keyed(json)).map(|(key, row)| (key, row.unwrap())).collect();
        let full: HashMap<(String, String), serde_json::Value> = mirror.whole(n, &anyone()).iter().map(|json| keyed(json)).map(|(key, row)| (key, row.unwrap())).collect();
        let mut phone = before;
        let mut slim: HashSet<(String, String)> = HashSet::new();
        let mut threads_put = HashSet::new();
        for json in &delta {
            let (key, row) = keyed(json);
            match row {
                Some(row) => {
                    if key.0 == "thread" {
                        assert!(row.get("paths").is_none(), "a thread put is cut: {json}");
                        threads_put.insert(key.1.clone());
                        slim.insert(key.clone());
                    }
                    phone.insert(key, row);
                }
                None => {
                    phone.remove(&key);
                }
            }
        }
        assert_eq!(threads_put.len(), TOUCHED as usize);
        assert_eq!(phone.len(), full.len());
        for (key, row) in &full {
            let want = if slim.contains(key) { &cut[key] } else { row };
            assert_eq!(phone.get(key), Some(want), "{key:?}");
        }
        // To a client that takes whole rows, the same changes whole.
        assert!(mirror.delta(n, &anyone(), have.threads, false).iter().filter(|json| json.starts_with(r#"{"change":"put","row":{"kind":"thread""#)).all(|json| json.contains("\"paths\"")));
    }

    /// A row that leaves again and again keeps one marker, at the last
    /// time. Past the bound the oldest marker goes and the floor moves to
    /// it, exactly: a client at the floor is answered from the copy, one
    /// behind it from the record.
    #[test]
    fn markers_are_one_for_each_row_and_the_floor_moves_only_past_one_let_go() {
        let gone = |t: u64, rev: u64| Change::Gone { row: RowRef::new(RowKind::Thread, thread(t).to_string()), rev: Revision(rev) };
        let mut mirror = Mirror::new(Packing::default(), 3);
        mirror.load(Vec::new(), Revision(10));
        for rev in 11..=1_010 {
            mirror.apply(vec![gone(1, rev)], Revision(rev));
        }
        assert_eq!(mirror.tombs(2), (1, Revision(10)), "one marker, the floor where it was");
        assert_eq!(mirror.plan(&Have::all(Revision(10)))[2], Tier::Memory);
        let delta = mirror.delta(2, &anyone(), Revision(10), false);
        assert_eq!(delta.len(), 1);
        assert!(delta[0].contains(r#""rev":1010"#), "{}", delta[0]);
        // Told late of an earlier leaving: the later one stands.
        mirror.apply(vec![gone(1, 500)], Revision(1_010));
        assert!(mirror.delta(2, &anyone(), Revision(10), false)[0].contains(r#""rev":1010"#));

        // Three more rows leave: four markers, past the bound of three. The
        // oldest (row 1, at 1010) goes, and the floor with it.
        for (t, rev) in [(2, 1_011), (3, 1_012), (4, 1_013)] {
            mirror.apply(vec![gone(t, rev)], Revision(rev));
        }
        assert_eq!(mirror.tombs(2), (3, Revision(1_010)));
        assert_eq!(mirror.plan(&Have::all(Revision(1_009)))[2], Tier::Store, "row 1's leaving is no longer known here");
        assert_eq!(mirror.plan(&Have::all(Revision(1_010)))[2], Tier::Memory);
        assert_eq!(mirror.delta(2, &anyone(), Revision(1_010), false).len(), 3);
        assert!(!mirror.knows_since(2, Revision(1_009)));
        // The other collections never moved.
        assert_eq!(mirror.plan(&Have::all(Revision(11)))[0], Tier::Memory);
    }

    /// Unique rows are what is counted against `whole_over`, never the
    /// revisions between.
    #[test]
    fn whole_over_counts_rows_that_changed_never_revisions() {
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load((1..=50).map(|t| busy_thread(t, t, "Loaded.")).collect(), Revision(50));
        for rev in 51..=10_050 {
            mirror.apply(vec![Change::Put { row: busy_thread(rev % 3 + 1, rev, "Again.") }], Revision(rev));
        }
        assert_eq!(mirror.changed_since(2, Revision(50), 100), 3);
        assert!(!mirror.too_changed(2, Revision(50), 10), "10,000 revisions, 3 rows");
        assert!(mirror.too_changed(2, Revision(0), 10), "every row is new to a client with nothing");
        assert_eq!(mirror.changed_since(2, Revision(0), 10), 11, "counting stops past the bound");
    }

    /// A snapshot is good while its collection has not moved: a change to
    /// a thread lets go of the thread index's (whole, or cut by what a first
    /// screen draws), and of nothing else; open's cuts depend on its asks
    /// alone.
    #[test]
    fn a_snapshot_is_good_until_its_own_collection_moves() {
        let connection = |rev: u64| {
            AnyRow::from_json(
                RowKind::IntegrationConnection,
                &serde_json::json!({ "id": "icn_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": "github", "default_node_id": "nod_01ARZ3NDEKTSV4RRFFQ69G5F01", "proxy_allowed": false, "created_at": 1, "updated_at": rev, "rev": rev, "created_rev": 2 }).to_string(),
            )
            .unwrap()
        };
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(vec![connection(2), busy_thread(1, 3, "Loaded."), ask(4, None, 4)], Revision(4));
        let key = |n: usize, cut: Cut| SnapKey { n, slim: n != 0, chunk: 1 << 10, level: 1, cut, member: None };
        let keys = [key(0, Cut::All), key(1, Cut::First(None)), key(1, Cut::Rest(None)), key(2, Cut::All), key(2, Cut::Rest(None))];
        let mut snapshots = Snapshots::new(1 << 20);
        let made = |mirror: &Mirror, key: &SnapKey| Snapshot::new(mirror.stamp_of(key), mirror.whole(key.n, &anyone()), vec![Bytes::from_static(b"frame")], mirror.whole(key.n, &anyone()).len());
        for key in &keys {
            snapshots.put(key.clone(), made(&mirror, key));
        }
        let good = |snapshots: &mut Snapshots, mirror: &Mirror| keys.iter().map(|key| snapshots.get(key, mirror.stamp_of(key)).is_some()).collect::<Vec<_>>();
        assert_eq!(good(&mut snapshots, &mirror), [true; 5]);
        // A thread changes: the thread index's go; core's and open's stay.
        mirror.apply(vec![Change::Put { row: busy_thread(1, 5, "Changed.") }], Revision(5));
        assert_eq!(good(&mut snapshots, &mirror), [true, true, true, false, false]);
        assert_eq!(snapshots.size().0, 3, "those of a state gone by are let go");
        // An ask changes: open's cuts go.
        mirror.apply(vec![Change::Put { row: ask(4, None, 6) }], Revision(6));
        assert_eq!(good(&mut snapshots, &mirror), [true, false, false, false, false]);
        // Made again; then core changes: only core's goes.
        for key in &keys[1..] {
            snapshots.put(key.clone(), made(&mirror, key));
        }
        mirror.apply(vec![Change::Put { row: connection(7) }], Revision(7));
        assert_eq!(good(&mut snapshots, &mirror), [false, true, true, true, true]);
        // A batch that moves nothing leaves every snapshot good.
        mirror.apply(Vec::new(), Revision(8));
        assert_eq!(good(&mut snapshots, &mirror)[1..], [true; 4]);
        // The copy made afresh: none is good.
        mirror.load(vec![connection(2)], Revision(9));
        assert_eq!(good(&mut snapshots, &mirror), [false; 5]);
    }

    #[test]
    fn snapshots_are_kept_within_their_bytes_the_least_lately_used_first() {
        let key = |n: usize| SnapKey { n, slim: false, chunk: 1, level: 1, cut: Cut::All, member: None };
        let sized = |bytes: usize| Snapshot::new(1, Vec::new(), vec![Bytes::from(vec![0u8; bytes])], 1);
        let mut snapshots = Snapshots::new(1_000);
        snapshots.put(key(0), sized(400));
        snapshots.put(key(1), sized(400));
        assert!(snapshots.get(&key(0), 1).is_some());
        snapshots.put(key(2), sized(400));
        assert!(snapshots.get(&key(1), 1).is_none(), "the least lately used went");
        assert!(snapshots.get(&key(0), 1).is_some() && snapshots.get(&key(2), 1).is_some());
        assert_eq!(snapshots.size(), (2, 800));
        snapshots.put(key(3), sized(2_000));
        assert!(snapshots.get(&key(3), 1).is_none(), "larger than the bound: never kept");
        assert_eq!(snapshots.size(), (2, 800));
        // Cleared: nothing, no room for any either, and it keeps again.
        snapshots.clear();
        assert_eq!((snapshots.size(), snapshots.kept.capacity()), ((0, 0), 0));
        assert!(snapshots.get(&key(0), 1).is_none());
        snapshots.put(key(0), sized(400));
        assert_eq!(snapshots.size(), (1, 400));
    }

    /// A client that made its snapshot late, of a state since gone by, never
    /// replaces one a quicker client made of a later state.
    #[test]
    fn a_snapshot_made_late_never_replaces_a_later_one() {
        let key = SnapKey { n: 2, slim: true, chunk: 1, level: 1, cut: Cut::Rest(None), member: None };
        let of = |stamp: u64, count: usize| Snapshot::new(stamp, Vec::new(), vec![Bytes::from_static(b"frame")], count);
        let mut snapshots = Snapshots::new(1 << 20);
        let kept = snapshots.put(key.clone(), of(9, 1));
        assert_eq!(kept.stamp, 9);
        // Made of stamp 7 by a slow client: sent to it, never kept.
        let late = snapshots.put(key.clone(), of(7, 2));
        assert_eq!((late.stamp, late.count), (7, 2));
        assert_eq!(snapshots.get(&key, 9).map(|made| made.count), Some(1));
        // The same state again: the first stays.
        snapshots.put(key.clone(), of(9, 3));
        assert_eq!(snapshots.get(&key, 9).map(|made| made.count), Some(1));
        // A later state replaces it.
        snapshots.put(key.clone(), of(11, 4));
        assert_eq!(snapshots.get(&key, 11).map(|made| made.count), Some(4));
        assert_eq!(snapshots.size().0, 1);
    }

    #[test]
    fn a_client_behind_what_the_copy_knows_is_answered_from_the_record() {
        let a = member(1);
        let mut mirror = Mirror::new(Packing::default(), 2);
        mirror.load(vec![seen(&a, &thread(1), 7)], Revision(10));
        let have = |rev: u64| Have::all(Revision(rev));
        assert_eq!(mirror.plan(&have(0)), [Tier::Whole; 3]);
        assert_eq!(mirror.plan(&have(9)), [Tier::Store; 3]);
        assert_eq!(mirror.plan(&have(10)), [Tier::Memory; 3]);
        assert_eq!(mirror.plan(&have(11)), [Tier::Ahead; 3]);
        // Only so many markers are kept: older than that, the record is asked.
        for rev in 11..=14 {
            let gone = RowRef::new(RowKind::Thread, thread(rev).to_string());
            mirror.apply(vec![Change::Gone { row: gone, rev: Revision(rev) }], Revision(rev));
        }
        assert_eq!(mirror.plan(&have(11))[2], Tier::Store);
        assert_eq!(mirror.plan(&have(12))[2], Tier::Memory);
        assert_eq!(mirror.plan(&have(11))[0], Tier::Memory);
        assert_eq!(mirror.delta(2, &anyone(), Revision(12), false).len(), 2);
    }

    /// A client at a revision a rollback left dead holds rows of a record
    /// that is gone, however far the record has gone on since; one at either
    /// end of the gap does not.
    #[test]
    fn a_client_at_a_revision_a_rollback_left_dead_is_never_sent_changes() {
        let have = |rev: u64| Have::all(Revision(rev));
        // Started before anything was written past the floor, and since.
        for at in [151, 400] {
            let mut mirror = Mirror::new(Packing::default(), 100);
            mirror.set_rev_gaps(vec![RevGap { restored: Revision(100), floor: Revision(151) }, RevGap { restored: Revision(20), floor: Revision(31) }]);
            mirror.load(Vec::new(), Revision(at));
            for dead in [21, 30, 101, 130, 150] {
                assert_eq!(mirror.plan(&have(dead)), [Tier::Ahead; 3], "{dead} at {at}");
                assert!(mirror.rev_invalid(Revision(dead)));
            }
            for good in [1, 20, 31, 100] {
                assert_eq!(mirror.plan(&have(good)), [Tier::Store; 3], "{good} at {at}");
            }
            assert_eq!(mirror.plan(&have(151)), [if at == 151 { Tier::Memory } else { Tier::Store }; 3]);
            assert_eq!(mirror.plan(&have(0)), [Tier::Whole; 3]);
            assert_eq!(mirror.plan(&have(at + 1)), [Tier::Ahead; 3]);
        }

        // What left is remembered from before the gap: still not from in it.
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(Vec::new(), Revision(100));
        mirror.set_rev_gaps(vec![RevGap { restored: Revision(100), floor: Revision(151) }]);
        mirror.apply(Vec::new(), Revision(200));
        assert_eq!([100, 101, 150, 151, 200, 201].map(|rev| mirror.knows_since(0, Revision(rev))), [true, false, false, true, true, false]);
        assert_eq!([100, 101, 150, 151].map(|rev| mirror.plan(&have(rev))[0]), [Tier::Memory, Tier::Ahead, Tier::Ahead, Tier::Memory]);
        // One collection alone at a dead revision: that one.
        assert_eq!(mirror.plan(&Have { core: Revision(160), open: Revision(120), threads: Revision(90) }), [Tier::Memory, Tier::Ahead, Tier::Store]);
    }

    /// Notices are read by the member's `needs_you` mark alone: a stale
    /// `what_changed` mark (no screen writes it any more) adds none past the
    /// newest 100, so the working set is no member's own and every client
    /// shares one snapshot of it. A `needs_you` mark behind adds those past it.
    #[test]
    fn a_stale_what_changed_mark_adds_no_notice_and_keeps_the_set_shared() {
        let who = member(1);
        let notice = |n: u64| {
            AnyRow::from_json(
                RowKind::Notice,
                &serde_json::json!({"id": NoticeId::from_ulid(ulid_of(100 + n)), "from": {"kind": "thread", "thread": thread(1)}, "text": "a notice", "at": 1_000 + n as i64,
                    "past": false, "rev": 10 + n, "created_rev": 10 + n})
                .to_string(),
            )
            .unwrap()
        };
        let mark = |list: &str, seen_rev: u64, rev: u64| {
            AnyRow::from_json(
                RowKind::Seen,
                &serde_json::json!({"member": who, "row": {"kind": "workspace", "id": format!("list:{list}")}, "seen_rev": seen_rev, "at": 0, "list": list,
                    "rev": rev, "created_rev": rev})
                .to_string(),
            )
            .unwrap()
        };
        let mut rows: Vec<AnyRow> = (0..150).map(notice).collect();
        rows.push(mark("what_changed", 1, 200));
        rows.push(mark("needs_you", 500, 201));
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(rows, Revision(201));
        let (notices, extra) = mirror.working_set_notices(&who);
        assert_eq!((notices.len(), extra), (100, false));
        let (key, _) = mirror.working_set_key(None, &who);
        assert_eq!(key.member, None, "shared by every client");
        // Behind on what needs them: the 20 past their mark too.
        mirror.apply(vec![Change::Put { row: mark("needs_you", 139, 202) }], Revision(202));
        let (notices, extra) = mirror.working_set_notices(&who);
        assert_eq!((notices.len(), extra), (100, false), "the 20 past the mark are among the newest 100");
        mirror.apply(vec![Change::Put { row: mark("needs_you", 9, 203) }], Revision(203));
        let (notices, extra) = mirror.working_set_notices(&who);
        assert_eq!((notices.len(), extra), (150, true));
        assert_eq!(mirror.working_set_key(None, &who).0.member, Some(who.clone()));
    }

    /// A notice of `from`, made at revision `rev`, dated `at`.
    fn notice_of(n: u64, from: serde_json::Value, past: bool, at: i64, rev: u64) -> AnyRow {
        let for_member = from.get("for_member").is_some();
        let from = if for_member { serde_json::json!({"kind": "hub"}) } else { from };
        AnyRow::from_json(
            RowKind::Notice,
            &serde_json::json!({"id": NoticeId::from_ulid(ulid_of(10_000 + n)), "from": from, "text": "a notice", "at": at,
                "past": past, "for_member": for_member, "rev": rev, "created_rev": rev})
            .to_string(),
        )
        .unwrap()
    }

    /// Only the notices the Inbox lists (`listedNotice`: not past, and anyone's
    /// but the hub's, or the hub's for the member) are held, paged, counted or
    /// made after: more than 100 of the hub's own alerts, newer than most listed ones,
    /// never take a listed notice's place, never count in a page's total
    /// and never make an empty page the Inbox would show as `Load more`.
    #[test]
    fn only_listed_notices_are_held_paged_and_counted() {
        let who = member(1);
        let by_thread = || serde_json::json!({"kind": "thread", "thread": thread(1)});
        let by_routine = || serde_json::json!({"kind": "routine", "routine": RoutineId::from_ulid(ulid_of(2))});
        let by_hub = || serde_json::json!({"kind": "hub"});
        let by_member = || serde_json::json!({"kind": "member", "member": member(3)});
        // The hub's notice for the member (`for_member`), as `notice_of` writes it.
        let for_member = || serde_json::json!({"for_member": true});
        let mut rows = Vec::new();
        let mut listed = HashSet::new();
        // 30 by a thread and 20 by a routine's run, the oldest; 10 by a thread, past.
        for n in 0..30 {
            rows.push(notice_of(n, by_thread(), false, 1_000 + n as i64, 10 + n));
            listed.insert(NoticeId::from_ulid(ulid_of(10_000 + n)));
        }
        for n in 30..50 {
            rows.push(notice_of(n, by_routine(), false, 1_000 + n as i64, 10 + n));
            listed.insert(NoticeId::from_ulid(ulid_of(10_000 + n)));
        }
        for n in 50..60 {
            rows.push(notice_of(n, by_thread(), true, 1_000 + n as i64, 10 + n));
        }
        // 10 by a member (listed), 120 of the hub's own alerts, and 5 of the
        // hub's for the member (listed), every one newer.
        for n in 60..70 {
            rows.push(notice_of(n, by_member(), false, 5_000 + n as i64, 10 + n));
            listed.insert(NoticeId::from_ulid(ulid_of(10_000 + n)));
        }
        for n in 70..190 {
            rows.push(notice_of(n, by_hub(), false, 5_000 + n as i64, 10 + n));
        }
        for n in 190..195 {
            rows.push(notice_of(n, for_member(), false, 5_000 + n as i64, 10 + n));
            listed.insert(NoticeId::from_ulid(ulid_of(10_000 + n)));
        }
        let mut mirror = Mirror::new(Packing::default(), 100);
        mirror.load(rows, Revision(205));

        let (held, extra) = mirror.working_set_notices(&who);
        assert_eq!(held, listed, "every listed notice, none of the hub's evicting them");
        assert!(!extra);
        for (id, facts) in &mirror.notices {
            assert_eq!(mirror.notice_listed(id), listed.contains(id));
            assert_eq!(facts.listed, listed.contains(id));
        }
        // A member behind on what needs them: the unread are listed ones alone.
        let mark = AnyRow::from_json(
            RowKind::Seen,
            &serde_json::json!({"member": who, "row": {"kind": "workspace", "id": "list:needs_you"}, "seen_rev": 1, "at": 0, "list": "needs_you",
                "rev": 206, "created_rev": 206})
            .to_string(),
        )
        .unwrap();
        mirror.apply(vec![Change::Put { row: mark }], Revision(206));
        assert_eq!(mirror.working_set_notices(&who).0, listed);

        // A page counts and holds listed notices alone.
        let page = mirror.notices_page(None, false, None, Some(200)).unwrap();
        assert_eq!(page.total, 65);
        assert!(!page.has_more);
        let paged: HashSet<NoticeId> = page
            .rows
            .iter()
            // Each row as the page frame carries it: with its kind (`{"kind": "notice", "row": …}`).
            .filter_map(|json| match serde_json::from_str::<AnyRow>(json) {
                Ok(AnyRow::Notice(notice)) => Some(notice.id),
                _ => None,
            })
            .collect();
        assert_eq!(paged, listed);
        let first = mirror.notices_page(None, false, None, Some(40)).unwrap();
        assert_eq!((first.total, first.rows.len(), first.has_more), (65, 40, true));
        assert_eq!(mirror.notices_page(None, true, None, None).unwrap().total, 65, "of no project: Home's");

        // Made after a revision: listed ones alone.
        assert_eq!(mirror.notices_made_after(Revision(0)), 65);
        assert_eq!(mirror.notices_made_after(Revision(39)), 35);
        assert_eq!(mirror.notices_made_after(Revision(79)), 5, "the hub's alerts and the past are never counted");
        assert_eq!(mirror.notices_made_after(Revision(204)), 0);

        // Dismissed: it leaves what is held, paged and counted.
        let gone = NoticeId::from_ulid(ulid_of(10_000));
        mirror.apply(vec![Change::Put { row: notice_of(0, by_thread(), true, 1_000, 207) }], Revision(207));
        assert!(!mirror.notice_listed(&gone));
        assert!(!mirror.working_set_notices(&who).0.contains(&gone));
        assert_eq!(mirror.notices_page(None, false, None, None).unwrap().total, 64);
    }
}
