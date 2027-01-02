//! What a reducer works with: the open transaction, the revision the change
//! will get, the time, who is acting, and the events appended so far.

use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::{params_from_iter, Connection, OptionalExtension};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::file::FileDecider;
use crate::pass::Pass;
use crate::said::Transcripts;
use crate::schema;

/// Why a reducer stopped.
#[derive(Debug)]
pub(crate) enum Stop {
    No(Rejected),
    Sql(rusqlite::Error),
    Json(serde_json::Error),
}

impl From<Rejected> for Stop {
    fn from(rejected: Rejected) -> Stop {
        Stop::No(rejected)
    }
}
impl From<rusqlite::Error> for Stop {
    fn from(error: rusqlite::Error) -> Stop {
        Stop::Sql(error)
    }
}
impl From<serde_json::Error> for Stop {
    fn from(error: serde_json::Error) -> Stop {
        Stop::Json(error)
    }
}

impl Stop {
    pub(crate) fn into_rejected(self) -> Rejected {
        match self {
            Stop::No(rejected) => rejected,
            Stop::Sql(error) => Rejected::Failed {
                error: error.to_string(),
            },
            Stop::Json(error) => Rejected::Failed {
                error: error.to_string(),
            },
        }
    }
}

pub(crate) type R<T> = Result<T, Stop>;

pub(crate) fn no<T>(rejected: Rejected) -> R<T> {
    Err(Stop::No(rejected))
}
pub(crate) fn invalid<T>(reason: impl Into<String>) -> R<T> {
    no(Rejected::invalid(reason))
}
pub(crate) fn conflict<T>(reason: impl Into<String>) -> R<T> {
    no(Rejected::conflict(reason))
}
pub(crate) fn not_allowed<T>(reason: impl Into<String>) -> R<T> {
    no(Rejected::not_allowed(reason))
}

/// A row type and how it is stored.
pub trait Stored: Serialize + DeserializeOwned + Clone + 'static {
    const KIND: RowKind;
    fn key(&self) -> String;
    fn revs(&mut self) -> (&mut Revision, &mut Revision);
    /// Values for the columns of `schema::extra_cols`, in order.
    fn cols(&self) -> Vec<Sql> {
        Vec::new()
    }
    /// What the record keeps on the row itself as it is written, at `now`.
    fn stamp(&mut self, _now: Millis) {}
    /// The revision of the row's own last write, kept while the record has
    /// only recounted what waits behind it since ([`Ctx::put_behind`]):
    /// none for a row that keeps no such count.
    fn own_rev(&mut self) -> Option<&mut Option<Revision>> {
        None
    }
}

pub(crate) fn text<T: ToString>(value: Option<T>) -> Sql {
    match value {
        Some(v) => Sql::Text(v.to_string()),
        None => Sql::Null,
    }
}
pub(crate) fn int(value: Option<i64>) -> Sql {
    match value {
        Some(v) => Sql::Integer(v),
        None => Sql::Null,
    }
}

macro_rules! stored {
    ($ty:ty, $kind:ident, |$r:ident| $key:expr) => {
        stored!($ty, $kind, |$r| $key, Vec::new());
    };
    ($ty:ty, $kind:ident, |$r:ident| $key:expr, $cols:expr) => {
        stored!($ty, $kind, |$r| $key, $cols, |_row, _now| {});
    };
    ($ty:ty, $kind:ident, |$r:ident| $key:expr, $cols:expr, |$s:ident, $n:ident| $stamp:block) => {
        stored!($ty, $kind, |$r| $key, $cols, |$s, $n| $stamp, {});
    };
    // A row that counts what waits behind it keeps its own revision apart
    // (`own_rev`), so a recount alone never moves what a thread is told.
    ($ty:ty, $kind:ident, |$r:ident| $key:expr, $cols:expr, own_rev) => {
        stored!($ty, $kind, |$r| $key, $cols, |_row, _now| {}, {
            fn own_rev(&mut self) -> Option<&mut Option<Revision>> {
                Some(&mut self.own_rev)
            }
        });
    };
    ($ty:ty, $kind:ident, |$r:ident| $key:expr, $cols:expr, |$s:ident, $n:ident| $stamp:block, { $($extra:tt)* }) => {
        impl Stored for $ty {
            $($extra)*
            fn stamp(&mut self, $n: Millis) {
                let $s = self;
                $stamp
            }
            const KIND: RowKind = RowKind::$kind;
            fn key(&self) -> String {
                let $r = self;
                $key
            }
            fn revs(&mut self) -> (&mut Revision, &mut Revision) {
                (&mut self.rev, &mut self.created_rev)
            }
            fn cols(&self) -> Vec<Sql> {
                let $r = self;
                let _ = $r;
                $cols
            }
        }
    };
}

stored!(Workspace, Workspace, |_r| WORKSPACE_KEY.to_owned());
stored!(
    Member,
    Member,
    |r| r.id.to_string(),
    vec![Sql::Integer(r.revoked as i64)]
);
stored!(Device, Device, |r| r.id.to_string());
stored!(Node, Node, |r| r.id.to_string());
stored!(Contact, Contact, |r| r.id.to_string());
stored!(
    Project,
    Project,
    |r| r.id.to_string(),
    vec![text(Some(project_state(r.state))), text(Some(&r.rank))]
);
stored!(
    Outcome,
    Outcome,
    |r| r.id.to_string(),
    vec![
        text(Some(&r.project)),
        text(r.parent.as_ref()),
        text(Some(outcome_state(r.state))),
        text(Some(&r.rank)),
    ]
);
stored!(
    Item,
    Item,
    |r| r.id.to_string(),
    vec![
        text(r.project.as_ref()),
        text(r.outcome.as_ref()),
        text(r.thread.as_ref()),
        text(Some(r.state.as_str())),
        text(Some(r.holder.kind())),
        text(holder_ref(&r.holder)),
        text(r.claim.as_ref().map(|c| &c.thread)),
        int(r.claim.as_ref().map(|c| c.lease_until)),
        Sql::Integer(r.round as i64),
        Sql::Integer(r.open_waits().count() as i64),
        int(r.open_waits().filter_map(|w| w.stuck_after).min()),
        int(r.wake_due),
        Sql::Integer(r.open_waits().map(|w| w.failed_looks).max().unwrap_or(0) as i64),
        text(match &r.closes_on {
            ClosesOn::Answer { ask: Some(ask) } => Some(ask),
            _ => None,
        }),
        text(Some(&r.rank)),
        Sql::Integer(match &r.stuck {
            None => 0,
            Some(said) if said.by == Actor::Hub => 2,
            Some(_) => 1,
        }),
    ],
    own_rev
);
stored!(Playbook, Playbook, |r| r.id.to_string());
stored!(GitAccount, GitAccount, |r| r.id.to_string());
stored!(PrLink, PrLink, |r| r.id.to_string());
stored!(Health, Health, |r| r.of.key());
stored!(
    Hold,
    Hold,
    |r| r.id.to_string(),
    vec![
        text(Some(match r.state {
            HoldState::Active => "active",
            HoldState::Released => "released",
        })),
        text(match &r.releases {
            Releases::Item { item } => Some(item),
            _ => None,
        }),
        int(match &r.releases {
            Releases::Time { at } => Some(*at),
            _ => None,
        }),
    ]
);
stored!(Thing, Thing, |r| r.id.to_string(), vec![text(Some(&r.key))]);
stored!(
    ItemThing,
    ItemThing,
    |r| item_thing_key(&r.item, &r.thing),
    vec![text(Some(&r.item)), text(Some(&r.thing))]
);
stored!(
    Ask,
    Ask,
    |r| r.id.to_string(),
    vec![
        text(Some(r.state.as_str())),
        text(r.item.as_ref()),
        text(r.thread.as_ref()),
        text(r.to.as_ref()),
        text(r.gate.as_ref()),
    ],
    own_rev
);
stored!(
    Notice,
    Notice,
    |r| r.id.to_string(),
    vec![
        text(r.key.as_ref()),
        Sql::Integer(r.at),
        Sql::Integer(r.past as i64),
    ]
);
stored!(
    Rule,
    Rule,
    |r| r.id.to_string(),
    vec![text(Some(match r.state {
        RuleState::Active => "active",
        RuleState::Removed => "removed",
    }))]
);
stored!(
    RuleUse,
    RuleUse,
    |r| rule_use_key(&r.rule, r.seq),
    vec![
        text(Some(&r.rule)),
        text(r.thing.as_ref()),
        Sql::Integer(r.at)
    ]
);
stored!(Role, Role, |r| r.id.to_string());
stored!(Model, Model, |r| r.name.clone());
stored!(Account, Account, |r| r.name.clone());
stored!(SignIn, SignIn, |r| r.account.clone());
stored!(Harness, Harness, |r| r.name.clone());
stored!(
    Thread,
    Thread,
    |r| r.id.to_string(),
    vec![
        text(r.project.as_ref()),
        text(Some(r.state.as_str())),
        text(r.place.as_ref()),
        text(r.role.as_ref()),
        int(r.waiting_on.as_ref().map(|w| w.until)),
        text(Some(&r.handle).filter(|h| !h.is_empty())),
    ],
    // How long the turn running now has run: from when it was first
    // written running, until it is written in another state. And the
    // message that turn took: none known as it begins running, until the
    // hub says which it handed (`hub.turn_started`), never guessed from the
    // queue's head, which a cut turn's carry-on never takes; meanwhile the
    // turn is unsaid (`Thread::turn_unsaid`). And the channel conversation
    // that turn answers (`Thread::turn_binding`), from the message it took:
    // kept after the turn, so between turns the thread is still bound where
    // it last answered, until a turn starts anew. A turn its node began by
    // itself (`hub.turn_begun`) is never guessed here: its node took no
    // message of the queue and no `hub.turn_started` follows a local or
    // node-begun one, so `run::run_begun` writes it already stamped
    // (running from then, said to take none, bound as a turn taking none).
    // And the commands members' messages came with, for those still waiting
    // only: however a message leaves the queue, its command goes with it.
    //
    // And the cloud sandbox a turn was placed in: gone with the turn, so an
    // idle thread runs nowhere, unless its harness still works there in the
    // background (`Thread::holds_work`: a subagent of its own). Then the
    // sandbox is awake and what works in it calls the hub: kept until that
    // work ends or the thread sleeps or is archived, and through the wait of
    // the next turn to be placed, which then says where it is itself.
    //
    // A turn in an Isolated VM goes, but which one it was is kept
    // (`Thread::turn_placed_in_vm`), said with `turn_in_vm` by whatever
    // writes that. Only a turn placed by a hub from before it was kept says
    // the one without the other: named here as it goes, so that one is held
    // too until the next is placed (`containment::left_in_vm`). By the turn
    // just over, else one named still, else one that never was: that there
    // was one is all that is read of it.
    |row, now| {
        let works_on = row.holds_work && !matches!(row.state, ThreadState::Archived | ThreadState::Asleep);
        if !works_on && (row.state != ThreadState::Running || row.running_since.is_none()) {
            if row.turn_in_vm && row.turn_placed_in_vm.is_none() {
                let over = row.last_turn.as_ref().map(|last| last.turn.clone()).or_else(|| row.turn.clone());
                row.turn_placed_in_vm = Some(over.unwrap_or_else(|| TurnId::from_ulid(Default::default())));
            }
            row.turn_in_sandbox = false;
            row.turn_in_vm = false;
            row.turn_sandbox_provider = None;
            row.turn_sandbox_workspace = None;
        }
        if !row.sent_with.is_empty() {
            row.sent_with.retain(|id, _| row.queued.iter().any(|m| &m.id == id));
        }
        // And the routine runs of messages still waiting only, as with
        // their commands (`Thread::routine_runs`).
        if !row.routine_runs.is_empty() {
            row.routine_runs.retain(|id, _| row.queued.iter().any(|m| &m.id == id));
        }
        // And when its wait was cancelled, while a message from before that
        // still waits and until a turn runs (`Thread::wait_cancelled_at`).
        if let Some(at) = row.wait_cancelled_at {
            if row.state == ThreadState::Running || !row.queued.iter().any(|m| m.at <= at) {
                row.wait_cancelled_at = None;
            }
        }
        if row.state != ThreadState::Running {
            row.running_since = None;
            row.turn_tried.clear();
            row.turn_message = None;
            row.turn_unsaid = false;
            row.sandbox_status = None;
            row.lease_wait = None;
            row.turn_isolated = false;
        } else if row.running_since.is_none() {
            row.running_since = Some(now);
            row.sandbox_status = None;
            row.lease_wait = None;
            row.turn_isolated = false;
            row.turn_message = None;
            row.turn_unsaid = true;
            row.turn_node = None;
            row.turn_reply_on = row.turn_binding(row.queued.first());
        }
    }
);
stored!(
    Seen,
    Seen,
    |r| seen_key(&r.member, &r.row),
    vec![text(Some(&r.member))]
);
stored!(
    Wake,
    Wake,
    |r| r.id.to_string(),
    vec![
        text(Some(match r.state {
            WakeState::Pending => "pending",
            WakeState::Fired => "fired",
            WakeState::Cancelled => "cancelled",
        })),
        text(Some(match &r.target {
            WakeTarget::Item { .. } => "item",
            WakeTarget::Thread { .. } => "thread",
        })),
        text(Some(match &r.target {
            WakeTarget::Item { item } => item.to_string(),
            WakeTarget::Thread { thread } => thread.to_string(),
        })),
        int(r.due_at),
        text(r.event.as_ref()),
    ]
);
stored!(Routine, Routine, |r| r.id.to_string());
stored!(Run, Run, |r| r.id.to_string());
stored!(Connection_, Connection, |r| r.id.to_string());
stored!(SessionSource, SessionSource, |r| format!(
    "{}:{}",
    r.node, r.path
));
stored!(
    Resource,
    Resource,
    |r| r.id.to_string(),
    vec![int(r.holders.iter().filter_map(|h| h.lease_until).min())]
);
stored!(Place, Place, |r| r.id.to_string());
stored!(Provider, Provider, |r| r.name.clone());
stored!(QueueEntry, QueueEntry, |r| r.who.key());
stored!(
    Job,
    Job,
    |r| r.id.to_string(),
    vec![text(Some(&r.thread)), text(Some(job_state(r.state)))]
);
stored!(Page, Page, |r| r.id.to_string());
stored!(Note, Note, |r| r.id.to_string());
stored!(Channel, Channel, |r| r.name.clone());
stored!(Plugin, Plugin, |r| r.id.clone());
stored!(
    BoardChannel,
    BoardChannel,
    |r| r.id.to_string(),
    vec![text(Some(&r.project)), text(Some(&r.path))]
);
stored!(
    BoardPost,
    BoardPost,
    |r| r.id.to_string(),
    vec![
        text(Some(&r.project)),
        text(Some(&r.channel)),
        text(r.parent.as_ref()),
        Sql::Integer(r.seq as i64),
        text(Some(actor_key(&r.by))),
        text(r.task.as_ref().map(|t| t.state.as_str()))
    ]
);
stored!(
    BoardLabel,
    BoardLabel,
    |r| board_label_key(&r.post, &r.key),
    vec![
        text(Some(&r.project)),
        text(Some(&r.post)),
        text(Some(&r.root)),
        text(Some(&r.key)),
        text(Some(&r.value)),
        Sql::Integer(r.seq as i64)
    ]
);
stored!(
    BoardClaim,
    BoardClaim,
    |r| r.id.to_string(),
    vec![
        text(Some(&r.project)),
        text(Some(&r.task)),
        text(Some(&r.holder)),
        text(Some(r.state.as_str())),
        Sql::Integer(r.until)
    ]
);
stored!(
    BoardSchedule,
    BoardSchedule,
    |r| r.id.to_string(),
    vec![
        text(Some(&r.project)),
        text(Some(&r.by)),
        text(Some(r.state.as_str())),
        Sql::Integer(r.next_at)
    ]
);
stored!(
    BoardWatch,
    BoardWatch,
    |r| r.id.to_string(),
    vec![text(Some(&r.project)), text(Some(&r.thread))]
);
stored!(
    BoardRead,
    BoardRead,
    |r| board_read_key(&r.reader, &r.project),
    vec![text(Some(actor_key(&r.reader))), text(Some(&r.project))]
);
stored!(
    BoardGrant,
    BoardGrant,
    |r| r.id.to_string(),
    vec![text(Some(&r.project))]
);
stored!(BoardSchema, BoardSchema, |r| r.name.clone());
stored!(Dictation, Dictation, |_r| DICTATION_KEY.to_owned());
stored!(Tts, Tts, |_r| TTS_KEY.to_owned());
stored!(
    WikiPage,
    WikiPage,
    |r| r.id.to_string(),
    vec![
        text(r.project.as_ref()),
        text(Some(&r.slug)),
        Sql::Integer(r.archived as i64),
        text(r.contact.as_ref())
    ]
);
stored!(
    WikiRevision,
    WikiRevision,
    |r| wiki_revision_key(&r.page, r.version),
    vec![text(Some(&r.page)), Sql::Integer(r.version as i64)]
);
stored!(
    WikiReviewSchedule,
    WikiReviewSchedule,
    |r| r.project.to_string(),
    vec![int(r.next_run_at)]
);
stored!(
    pill_proto::SkillRow,
    Skill,
    |r| r.id.to_string(),
    vec![text(Some(&r.slug)), Sql::Integer(r.on as i64)],
    |row, now| { row.updated_at = now; }
);
stored!(
    pill_proto::McpServerRow,
    McpServer,
    |r| r.id.to_string(),
    vec![text(Some(&r.name)), text(Some(&r.host_node)), Sql::Integer(r.on as i64)],
    |row, now| { row.updated_at = now; }
);
stored!(
    pill_proto::IntegrationConnectionRow,
    IntegrationConnection,
    |r| r.id.to_string(),
    vec![text(Some(&r.integration_id))],
    |row, now| { row.updated_at = now; }
);
stored!(
    pill_proto::IntegrationProfileRow,
    IntegrationProfile,
    |r| r.id.to_string(),
    vec![text(Some(&r.integration_id)), text(Some(&r.slug))],
    |row, now| { row.updated_at = now; }
);
stored!(
    pill_proto::IntegrationAccessPolicy,
    IntegrationAccess,
    |r| r.key(),
    vec![text(Some(r.place.key())), text(Some(&r.integration_id))],
    |row, now| { row.updated_at = now; }
);
stored!(
    pill_proto::IntegrationThreadGrant,
    IntegrationThreadGrant,
    |r| r.id.to_string(),
    vec![text(Some(&r.thread)), text(Some(&r.integration_id)), Sql::Integer(r.expires_at)]
);
stored!(
    pill_proto::IntegrationAccessRequestRow,
    IntegrationAccessRequest,
    |r| r.id.to_string(),
    vec![
        text(Some(&r.thread)),
        text(Some(&r.integration_id)),
        text(Some(match r.state {
            pill_proto::IntegrationRequestState::Open => "open",
            pill_proto::IntegrationRequestState::Answered => "answered",
        }))
    ]
);
stored!(
    pill_proto::IntegrationSessionRow,
    IntegrationSession,
    |r| r.id.to_string(),
    vec![text(r.thread_id.as_ref()), text(Some(&r.integration_id)), text(Some(r.state.as_str()))]
);
stored!(
    WikiAsset,
    WikiAsset,
    |r| r.id.to_string(),
    vec![text(r.project.as_ref()), text(Some(&r.at)), text(r.contact.as_ref())]
);
stored!(
    OutwardAction,
    OutwardAction,
    |r| r.id.to_string(),
    vec![text(r.project.as_ref()), text(Some(r.status.as_str())), Sql::Integer(r.updated_at)]
);
stored!(
    SidebarPage,
    SidebarPage,
    |r| r.id.to_string(),
    vec![text(r.project.as_ref()), Sql::Text(r.scope()), text(Some(&r.slug)), text(Some(r.status.as_str())), text(Some(r.rank.as_str()))]
);
stored!(
    SidebarPageEntry,
    SidebarPageEntry,
    |r| r.id.to_string(),
    // A member's own key is indexed as `{member}:{key}`: unique per page,
    // kind and member under the one `(page, kind, key)` index.
    vec![text(Some(&r.page)), text(Some(r.kind.as_str())), Sql::Text(r.storage_key())]
);
stored!(
    pill_proto::DecisionRow,
    Decision,
    |r| r.id.to_string(),
    vec![text(Some(&r.project)), text(Some(r.status.as_str())), Sql::Integer(r.at)]
);
stored!(
    pill_proto::AssistantNoteRow,
    AssistantNote,
    |r| r.id.to_string(),
    vec![text(Some(r.scope.as_str())), text(Some(r.status.as_str())), text(r.contact_id.as_ref()), Sql::Integer(r.at)]
);
stored!(
    pill_proto::SnippetRow,
    Snippet,
    |r| r.id.to_string(),
    vec![text(r.project.as_ref()), text(Some(&r.slug))]
);
stored!(
    pill_proto::ComposerDraftRow,
    ComposerDraft,
    |r| r.id.clone(),
    {
        // Its thread or its project, read from its target.
        let target = pill_proto::DraftTarget::parse(&r.target).ok();
        vec![
            text(Some(&r.member)),
            text(Some(&r.target)),
            text(target.as_ref().and_then(|t| t.thread())),
            text(target.as_ref().and_then(|t| t.project())),
            Sql::Integer(r.updated_at),
            Sql::Integer(r.client_updated_at),
        ]
    }
);
stored!(
    Recall,
    Recall,
    |r| r.id.to_string(),
    vec![Sql::Integer(r.at)]
);
stored!(Compartment, Compartment, |r| r.id.to_string());
stored!(
    AssistantRequest,
    AssistantRequest,
    |r| r.id.to_string(),
    vec![
        text(Some(&r.line)),
        text(Some(match r.state {
            RequestState::Waiting => "waiting",
            RequestState::Approved => "approved",
            RequestState::Blocked => "blocked",
            RequestState::Ignored => "ignored",
        })),
        Sql::Integer(r.last_seen)
    ]
);
stored!(
    Preapproval,
    Preapproval,
    |r| r.id.to_string(),
    vec![
        text(Some(&r.line)),
        text(Some(match r.state {
            PreapprovalState::Waiting => "waiting",
            PreapprovalState::Used => "used",
            PreapprovalState::Revoked => "revoked",
        }))
    ]
);
stored!(
    AuditEntry,
    AuditEntry,
    |r| r.id.to_string(),
    vec![Sql::Integer(r.at), text(Some(&r.subject.id))]
);
stored!(
    A2aMessage,
    A2aMessage,
    |r| r.id.to_string(),
    vec![
        text(Some(match r.state {
            A2aState::New => "new",
            A2aState::Handled => "handled",
            A2aState::Replied => "replied",
            A2aState::Escalated => "escalated",
        })),
        Sql::Integer(r.at)
    ]
);
stored!(Subscription, Subscription, |r| r.id.to_string());
stored!(ChannelRule, ChannelRule, |r| format!(
    "{}:{}",
    r.channel, r.matches
));

/// The record's `connection` row. Named apart from the SQLite connection.
pub(crate) type Connection_ = pill_proto::Connection;

pub(crate) fn project_state(state: ProjectState) -> &'static str {
    match state {
        ProjectState::Active => "active",
        ProjectState::Paused => "paused",
        ProjectState::Stopped => "stopped",
        ProjectState::Archived => "archived",
    }
}

/// As its JSON says it: `r_job`'s `state` is what `$.state` is.
pub(crate) fn job_state(state: JobState) -> &'static str {
    match state {
        JobState::Queued => "queued",
        JobState::Running => "running",
        JobState::Done => "done",
        JobState::Failed => "failed",
        JobState::Stopped => "stopped",
    }
}

pub(crate) fn outcome_state(state: OutcomeState) -> &'static str {
    match state {
        OutcomeState::Open => "open",
        OutcomeState::Later => "later",
        OutcomeState::Done => "done",
    }
}

fn holder_ref(holder: &Holder) -> Option<String> {
    match holder {
        Holder::Member { member } => Some(member.to_string()),
        Holder::Outside { who } => Some(who.clone()),
        Holder::Agent { role } => role.as_ref().map(|role| role.to_string()),
        Holder::System { name } => Some(name.clone()),
        Holder::Time { until } => Some(until.to_string()),
        Holder::None => None,
    }
}

pub(crate) fn row_ref<T: Stored>(row: &T) -> RowRef {
    RowRef::new(T::KIND, row.key())
}

// ----------------------------------------------------------- reading rows

pub(crate) fn get<T: Stored>(conn: &Connection, key: &str) -> R<Option<T>> {
    let mut stmt = conn.prepare_cached(&schema::sql(T::KIND).get)?;
    let body: Option<String> = stmt.query_row([key], |row| row.get(0)).optional()?;
    match body {
        Some(body) => Ok(Some(serde_json::from_str(&body)?)),
        None => Ok(None),
    }
}

pub(crate) fn need<T: Stored>(conn: &Connection, key: &str) -> R<T> {
    match get::<T>(conn, key)? {
        Some(row) => Ok(row),
        None => no(Rejected::not_found(RowRef::new(T::KIND, key))),
    }
}

pub(crate) fn exists(conn: &Connection, kind: RowKind, key: &str) -> R<bool> {
    Ok(rev_of(conn, kind, key)?.0 > 0)
}

/// The revision of a row; zero when it does not exist.
pub(crate) fn rev_of(conn: &Connection, kind: RowKind, key: &str) -> R<Revision> {
    let mut stmt = conn.prepare_cached(&schema::sql(kind).rev)?;
    let rev: Option<i64> = stmt.query_row([key], |row| row.get(0)).optional()?;
    Ok(Revision(rev.unwrap_or(0) as u64))
}

/// Rows of one kind that match a condition. `cond` is SQL after `WHERE`.
pub(crate) fn list<T: Stored>(conn: &Connection, cond: &str, params: &[Sql]) -> R<Vec<T>> {
    let sql = format!(
        "SELECT body FROM {} WHERE gone = 0 AND ({cond})",
        schema::table(T::KIND)
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(params_from_iter(params.iter()))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let body: String = row.get(0)?;
        out.push(serde_json::from_str(&body)?);
    }
    Ok(out)
}

/// [`list`], each row read by itself, for the hub's own upkeep: one that cannot
/// be read is said in the log and left out, in the way of no other.
pub(crate) fn list_readable<T: Stored>(conn: &Connection, cond: &str, params: &[Sql]) -> R<Vec<T>> {
    let sql = format!("SELECT id, body FROM {} WHERE gone = 0 AND ({cond})", schema::table(T::KIND));
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(params_from_iter(params.iter()))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        match serde_json::from_slice(row.get_ref(1)?.as_bytes().map_err(rusqlite::Error::from)?) {
            Ok(read) => out.push(read),
            Err(err) => eprintln!("pill-record: {} {} could not be read, and is left out: {err}", T::KIND.as_str(), row.get::<_, String>(0)?),
        }
    }
    Ok(out)
}

/// Keys of rows of one kind that match a condition.
pub(crate) fn keys(conn: &Connection, kind: RowKind, cond: &str, params: &[Sql]) -> R<Vec<String>> {
    let sql = format!(
        "SELECT id FROM {} WHERE gone = 0 AND ({cond})",
        schema::table(kind)
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(params_from_iter(params.iter()))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(row.get(0)?);
    }
    Ok(out)
}

pub(crate) fn count(conn: &Connection, kind: RowKind, cond: &str, params: &[Sql]) -> R<i64> {
    let sql = format!(
        "SELECT COUNT(*) FROM {} WHERE gone = 0 AND ({cond})",
        schema::table(kind)
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    Ok(stmt.query_row(params_from_iter(params.iter()), |row| row.get(0))?)
}

pub(crate) fn any_row(conn: &Connection, row: &RowRef) -> R<Option<AnyRow>> {
    let mut stmt = conn.prepare_cached(&schema::sql(row.kind).get)?;
    let body: Option<String> = stmt.query_row([row.id.as_str()], |r| r.get(0)).optional()?;
    match body {
        Some(body) => Ok(Some(AnyRow::from_json(row.kind, &body)?)),
        None => Ok(None),
    }
}

// --------------------------------------------------------------- the context

/// An item written in a change, for keeping `behind`: what it waited on
/// when the change began and what it waits on now, and whether it was owed
/// then (a task that stops being owed counts nothing behind it; one that is
/// owed again is counted afresh).
#[derive(Debug, Default)]
pub(crate) struct Moved {
    pub before: std::collections::BTreeSet<String>,
    pub after: std::collections::BTreeSet<String>,
    pub was_owed: bool,
}

/// An item a settle readied for Hive to place (its last wait resolved, a
/// check-in hold ended, a wake fired for it, or an overlap that held it
/// settled: `hub::overlap_settled`), buffered until the settle's events rest so every
/// item one change readied in a project wakes its Hive once
/// (`hub::flush_unblock_wakes`), never once per item side by side.
#[derive(Clone, Debug)]
pub(crate) struct PendingUnblockWake {
    pub project: ProjectId,
    pub item: ItemId,
    pub line: String,
    /// Said as Hive is told of an item (`hub::tell_hive`, a wake fired for
    /// it) rather than as a dispatch: alone, it is told so still.
    pub tell: bool,
}

/// Who alone a change may let in from the queue, or have wait for something
/// else ([`Ctx::room_in`]): all a change names are weighed in one pass, in
/// the queue's order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum RoomIn {
    /// A project's own waiting threads: it was paused or resumed.
    Project(ProjectId),
    /// One waiting thread: its turn is a member's now, and a member talking
    /// with Hive never waits for Hive's room.
    Thread(ThreadId),
}

pub(crate) struct Ctx<'a> {
    pub conn: &'a Connection,
    /// The revision this change gets, if it changes anything.
    pub rev: Revision,
    pub now: Millis,
    pub actor: Actor,
    pub cause: Cause,
    pub events: Vec<Event>,
    pub ids: &'a mut IdGen,
    pub decider: &'a dyn FileDecider,
    pub transcripts: &'a dyn Transcripts,
    /// How many of `events` the hub has reacted to.
    pub settled: usize,
    /// Room may have appeared somewhere: look at the queue.
    pub room: bool,
    /// Those who alone may be let in, or wait for something else, than when
    /// the queue was last looked at: no room appeared for anyone else.
    /// Nothing more to look at where `room` is set.
    pub room_in: Vec<RoomIn>,
    pub next_seq: u64,
    /// The items written in this change, each with the items it waited on
    /// when the change began and those it waits on now: what the hub needs
    /// to keep `behind` once the reactions rest.
    pub behind_moves: std::collections::BTreeMap<String, Moved>,
    /// The routine whose run what is done now is: set while the tick fires a
    /// wake or a board schedule a routine's run set (invariant 9). Every
    /// message it queues is marked so, and every event it emits says so.
    pub acting_for: Option<RoutineId>,
    /// The thread whose setting is applied now, as the member, on his
    /// direct instruction its turn carries (`setting::by_thread`): a job it
    /// starts wakes that thread with its end, carrying that instruction
    /// back to it alone.
    pub directed: Option<(ThreadId, DirectAuth)>,
    /// What the command's sender showed the hub ([`Envelope::shown`]).
    pub shown: Shown,
    /// The member who sent the command showed the hub's local key alone,
    /// and a paired device stands for them (`pairing::device_holds`): it is
    /// not taken for their own say (`direct::by_local_key`).
    pub local_key: bool,
    /// The thread whose setting is applied now, as the member, on the turn
    /// he started himself (`setting::by_thread`'s `asked_by` path): never
    /// set beside `directed`, which carries his word to what it starts and
    /// holds more to the thread. This says whose eyes a kept sandbox is read
    /// by and whose turn a job was started on (`job::applied_for`), that a
    /// job is the thread's own and not one the member sent (`job::start`,
    /// which then skips `owners_machine`), and which thread the command
    /// answers to (`routine::answered_thread`): by whose sight a refusal is
    /// worded, and whose walls still hold (a routine's scope, a sealed
    /// project, a sandbox provider it is not told of). Every other check
    /// still reads the member.
    pub in_turn: Option<ThreadId>,
    /// The owner's assistant thread whose answer is taken now as the
    /// member's (`ask::acting_as`): it reads what the answer is refused
    /// with, so what stands in the way is said by its sight
    /// (`routine::reading_thread`). It says who reads, never who may: every
    /// check weighs the member, whose authority the answer has.
    pub read_by: Option<ThreadId>,
    /// Items this change readied for Hive to place, each woken for once
    /// the reactions rest (`hub::flush_unblock_wakes`): one wake a project.
    pub pending_unblock_wakes: Vec<PendingUnblockWake>,
    /// Projects whose own check-in (`ReactionScope::Project`) this change
    /// opened or told, not yet taken up: what it readied folds into that
    /// one rather than opening a second Hive thread beside it.
    pub project_check_in_told: Vec<ProjectId>,
    /// Hidden workers archived since they asked, each with the live worker
    /// this change told in its place (`hub::tell_ask_thread`): what the
    /// answer sets off after knows who heard it already.
    pub askers_told: Vec<(ThreadId, ThreadId)>,
    /// The open asks of threads this change removes, raised on one or to
    /// one, each with who saw it before any of them was gone
    /// (`run::note_ask_sight`). Never written nor said on an event.
    pub removed_ask_sight: Vec<RemovedAskSight>,
    /// What one pass over the queue has read and worked out so far
    /// (`hub::admit_in`): empty and unused outside one.
    pub pass: Pass,
}

/// Who saw an open ask about an open item before a thread it was raised on,
/// or to (`for_hive`), was removed. What tells whose an ask was goes with the
/// threads it names, and what its withdrawal sets off is weighed only after:
/// a verdict here stands then, never read again from what is left.
#[derive(Clone, Debug)]
pub(crate) struct RemovedAskSight {
    pub ask: AskId,
    /// The item's.
    pub project: Option<ProjectId>,
    /// Whether the project's digest saw it (`check_in::AskSight`), for
    /// `hub::top_up_held_claim`. Only of an ask that held the item for the
    /// member then (`check_in_ops::holds_for_member`), in a project: one
    /// raised to Hive that becomes the member's in the removal has none.
    pub digest: Option<bool>,
    /// Whether the project's work, or work outside projects, saw it
    /// (`Viewer::sees_ask`), for `hub::declined_or_withdrawn`. Only of a
    /// blocking ask, the member's or Hive's.
    pub work: Option<bool>,
}

impl Ctx<'_> {
    pub fn get<T: Stored>(&self, key: &str) -> R<Option<T>> {
        self.pass.row(key, || get(self.conn, key))
    }

    pub fn need<T: Stored>(&self, key: &str) -> R<T> {
        match self.get::<T>(key)? {
            Some(row) => Ok(row),
            None => no(Rejected::not_found(RowRef::new(T::KIND, key))),
        }
    }

    pub fn exists(&self, kind: RowKind, key: &str) -> R<bool> {
        exists(self.conn, kind, key)
    }

    pub fn list<T: Stored>(&self, cond: &str, params: &[Sql]) -> R<Vec<T>> {
        if cond == "1" && params.is_empty() {
            return self.pass.all(|| list(self.conn, cond, params));
        }
        list(self.conn, cond, params)
    }

    pub fn keys(&self, kind: RowKind, cond: &str, params: &[Sql]) -> R<Vec<String>> {
        keys(self.conn, kind, cond, params)
    }

    pub fn count(&self, kind: RowKind, cond: &str, params: &[Sql]) -> R<i64> {
        count(self.conn, kind, cond, params)
    }

    /// Writes a row at this change's revision.
    pub fn put<T: Stored>(&mut self, row: &mut T) -> R<()> {
        self.put_with_own_rev(row, None)
    }

    /// Writes a row whose only change is what waits behind it (`behind`,
    /// recounted by the hub): the row's revision moves as every write's
    /// does (the record, its feed and its mirrors go by it), and the
    /// revision of its own last write is kept beside it (`own_rev`), so a
    /// thread is told that one and the recount moves nothing it reads. A
    /// row never written before has no own revision apart from this one;
    /// one already written in this change keeps what that write left (none
    /// after a write of its own, its own revision after a recount).
    pub(crate) fn put_behind<T: Stored>(&mut self, row: &mut T) -> R<()> {
        let prev = *row.revs().0;
        let rev = self.rev;
        let keep = row.own_rev().and_then(|own| {
            if prev == Revision::ZERO {
                None
            } else if prev == rev {
                *own
            } else {
                Some(own.unwrap_or(prev))
            }
        });
        self.put_with_own_rev(row, keep)
    }

    fn put_with_own_rev<T: Stored>(&mut self, row: &mut T, own_rev: Option<Revision>) -> R<()> {
        if let Some(own) = row.own_rev() {
            *own = own_rev;
        }
        row.stamp(self.now);
        let rev = self.rev;
        let new = row.revs().1 .0 == 0;
        let created = {
            let (row_rev, created_rev) = row.revs();
            if created_rev.0 == 0 {
                *created_rev = rev;
            }
            *row_rev = rev;
            *created_rev
        };
        let body = serde_json::to_string(&*row)?;
        let key = row.key();
        // Memory's curated tier follows the row in the same transaction.
        let curated = crate::curated::kind_of(T::KIND).is_some().then(|| body.clone());
        // So does where its words came from (`retention_provenance`).
        let tagged = crate::provenance::tagged_kind(T::KIND).then(|| body.clone());
        // And whose a thread's asks and decisions are, where this says it
        // otherwise than the row did: a row never written before tells it
        // of nothing indexed yet.
        let whose = if new { Vec::new() } else { crate::reduce::assistant::told_otherwise(self.conn, T::KIND, &key, &body)? };
        let mut params: Vec<Sql> = vec![
            Sql::Text(key.clone()),
            Sql::Integer(rev.0 as i64),
            Sql::Integer(created.0 as i64),
            Sql::Text(body),
        ];
        params.extend(row.cols());
        debug_assert_eq!(params.len(), 4 + schema::extra_cols(T::KIND).len());
        let mut stmt = self.conn.prepare_cached(&schema::sql(T::KIND).upsert)?;
        stmt.execute(params_from_iter(params.iter()))?;
        self.pass.wrote(T::KIND);
        if let Some(body) = curated {
            crate::curated::on_put(self.conn, T::KIND, &key, &body, self.now)?;
        }
        if !whose.is_empty() {
            crate::curated::follow_owners(self.conn, &whose)?;
        }
        if let Some(body) = tagged {
            crate::provenance::on_put(self.conn, T::KIND, &key, &body)?;
        }
        Ok(())
    }

    /// Writes an item, and keeps the list of what it waits on in step.
    pub fn put_item(&mut self, item: &mut Item) -> R<()> {
        let id = item.id.to_string();
        let was_owed = match self.get::<Item>(&id)? {
            Some(row) => row.state.owed(),
            None => false,
        };
        self.put(item)?;
        let before = self.waited_on(&id)?;
        self.conn
            .prepare_cached("DELETE FROM wait_edge WHERE item = ?")?
            .execute([&id])?;
        if item.state.owed() {
            let mut insert = self.conn.prepare_cached(
                "INSERT OR IGNORE INTO wait_edge (item, on_kind, on_id) VALUES (?, ?, ?)",
            )?;
            for wait in item.open_waits() {
                let (kind, on) = match &wait.on {
                    WaitOn::Item { item } => ("item", item.to_string()),
                    WaitOn::Hold { hold } => ("hold", hold.to_string()),
                    WaitOn::Event { pattern } => ("event", pattern.clone()),
                    WaitOn::Capacity { of } => ("capacity", of.key()),
                    WaitOn::Time { .. } | WaitOn::Needs { .. } => continue,
                };
                insert.execute([id.as_str(), kind, on.as_str()])?;
            }
            // What it needs, open or not: it waits again when that goes
            // down.
            for wait in &item.waits_on {
                if let WaitOn::Needs { of } = &wait.on {
                    insert.execute([id.as_str(), "needs", of.key().as_str()])?;
                }
            }
        }
        let after = self.waited_on(&id)?;
        // What it waited on when this change began, and what it waits on now.
        let moved = self.behind_moves.entry(id).or_insert_with(|| Moved {
            before,
            after: Default::default(),
            was_owed,
        });
        moved.after = after;
        Ok(())
    }

    /// The items an item waits on directly: on one, or on an active hold one releases.
    pub fn waited_on(&self, item: &str) -> R<std::collections::BTreeSet<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT on_id FROM wait_edge WHERE item = ?1 AND on_kind = 'item' \
             UNION SELECT h.release_item FROM wait_edge e JOIN r_hold h ON h.id = e.on_id \
             WHERE e.item = ?1 AND e.on_kind = 'hold' AND h.gone = 0 AND h.state = 'active' \
             AND h.release_item IS NOT NULL",
        )?;
        let rows = stmt.query_map([item], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Removes a row. It stays as a marker so clients can be told. Never a
    /// deliverable: those are archived.
    pub fn remove(&mut self, kind: RowKind, key: &str) -> R<bool> {
        assert_ne!(
            kind,
            RowKind::Deliverable,
            "deliverables are archived, never removed: `active_deliverable_count` counts on `r_deliverable` having no `gone = 1` rows"
        );
        let mut stmt = self.conn.prepare_cached(&schema::sql(kind).gone)?;
        let changed = stmt.execute(rusqlite::params![self.rev.0 as i64, key])?;
        self.pass.wrote(kind);
        if changed > 0 {
            crate::curated::on_remove(self.conn, kind, key)?;
        }
        Ok(changed > 0)
    }

    /// Marks a row as changed at this revision without changing what it says.
    pub fn touch<T: Stored>(&mut self, key: &str) -> R<()> {
        if let Some(mut row) = self.get::<T>(key)? {
            // A row this command has already written is marked already.
            if *row.revs().0 != self.rev {
                self.put(&mut row)?;
            }
        }
        Ok(())
    }

    pub fn emit(&mut self, kind: EventKind, row: RowRef, mut detail: Value) {
        // Done on a routine's run's behalf: every event says whose, so none
        // sets a routine off (invariant 9).
        if let (Some(routine), Some(fields)) = (&self.acting_for, detail.as_object_mut()) {
            fields.entry("routine").or_insert_with(|| serde_json::json!(routine));
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.events.push(Event {
            seq,
            rev: self.rev,
            at: self.now,
            actor: self.actor.clone(),
            cause: self.cause.clone(),
            kind,
            row,
            detail,
        });
    }

    /// [`Ctx::emit`], for a change that lets a screen in or moves how screens
    /// reach the hub: one sent with the hub's local key alone while a device
    /// is paired says so (`local_key`), so the history tells what was done
    /// at the hub's machine from what a signed-in device did.
    pub fn emit_shown(&mut self, kind: EventKind, row: RowRef, mut detail: Value) {
        if self.local_key {
            detail["local_key"] = serde_json::json!(true);
        }
        self.emit(kind, row, detail);
    }

    pub fn id<T: TypedId>(&mut self) -> T {
        self.ids.id(self.now)
    }

    /// The id a new row gets: the caller's, if it is free, or a fresh one.
    /// Only a member or the hub chooses one: any other caller's is refused
    /// before the record is read, alike for every id
    /// (`CHOSEN_ID_REFUSED`), so whether one is taken never tells a row
    /// kept from it (sealed, held, or removed) from one that is not there.
    /// `setting::guard` refuses the same up front, for every caller. This
    /// backstop holds only while `self.actor` is the caller itself: on
    /// `setting::by_thread`'s `asked_by` fast path (a thread on the
    /// member's turn) and when an answered ask is applied, `ctx.actor` is
    /// swapped to `Actor::Member`, and the guard's refusal up front is what
    /// holds there.
    pub fn new_id<T: TypedId + Clone>(&mut self, kind: RowKind, given: &Option<T>) -> R<T> {
        match given {
            Some(id) => {
                if !matches!(self.actor, Actor::Member { .. } | Actor::Hub) {
                    return invalid(crate::reduce::setting::CHOSEN_ID_REFUSED);
                }
                // A marker of a removed row counts as taken, so an id is
                // never used for two rows.
                let sql = format!("SELECT 1 FROM {} WHERE id = ?", schema::table(kind));
                let taken: Option<i64> = self
                    .conn
                    .prepare_cached(&sql)?
                    .query_row([id.as_str()], |row| row.get(0))
                    .optional()?;
                if taken.is_some() {
                    return no(Rejected::Exists {
                        row: RowRef::new(kind, id.as_str()),
                    });
                }
                Ok(id.clone())
            }
            None => Ok(self.id()),
        }
    }

    pub fn stamp(&self) -> Stamp {
        Stamp {
            by: self.actor.clone(),
            at: self.now,
        }
    }

    /// The member who is acting, where they own the workspace, or a refusal
    /// that says what is the owner's (`does`: "pauses a machine"). A
    /// thread on the owner's word acts as the owner (`setting::by_thread`),
    /// so what he asked of it is his; one on another member's is theirs,
    /// and refused as they are.
    pub fn owner(&self, what: &str, does: &str) -> R<MemberId> {
        let member = self.member(what)?;
        match self.get::<Member>(member.as_str())? {
            Some(row) if row.role == MemberRole::Owner && !row.revoked => Ok(member),
            _ => not_allowed(format!("only the workspace's owner {does}")),
        }
    }

    /// The member who is acting, or a refusal.
    pub fn member(&self, what: &str) -> R<MemberId> {
        match &self.actor {
            Actor::Member { member } => Ok(member.clone()),
            _ => no(Rejected::MembersOnly {
                command: what.to_owned(),
            }),
        }
    }
}

#[cfg(test)]
mod remove_tests {
    use pill_proto::*;

    use crate::SqliteStore;

    /// The count of live deliverables reads no `gone`
    /// (`reduce::deliverable::active_deliverable_count`), so none may be
    /// marked so.
    #[test]
    #[should_panic(expected = "deliverables are archived, never removed")]
    fn a_deliverable_is_never_removed() {
        let mut store = SqliteStore::in_memory().unwrap();
        let member = Actor::Member { member: store.init("A workspace", "The owner", 1_000).unwrap() };
        let _ = store.with_ctx(member, 1_000, |ctx| ctx.remove(RowKind::Deliverable, "del_01ARZ3NDEKTSV4RRFFQ69G5FA1"));
    }
}

#[cfg(test)]
mod put_behind_tests {
    //! `Ctx::put_behind`, the write of a row whose only change is what
    //! waits behind it: the row's revision moves as every write's does,
    //! and the revision of its own last write is kept apart (`own_rev`).
    //! A row never written before has none; one already written in this
    //! change keeps what that write left (none after a write of its own,
    //! its own revision after a recount); `Ctx::put` always clears it.

    use pill_proto::*;
    use serde_json::json;

    use crate::{RecordStore, SqliteStore};

    const NOW: Millis = 1_000;

    fn apply(store: &mut SqliteStore, actor: &Actor, n: u32, name: &str, args: serde_json::Value) -> Output {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        store.apply(&Envelope::new(format!("c{n}"), actor.clone(), command), NOW).unwrap_or_else(|why| panic!("{name}: {why:?}")).output
    }

    fn filed(output: Output) -> ItemId {
        match output {
            Output::Filed { item, .. } => item,
            other => panic!("filed nothing: {other:?}"),
        }
    }

    #[test]
    fn a_recount_keeps_the_rows_own_revision_and_a_write_of_its_own_clears_it() {
        let mut store = SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", NOW).unwrap();
        let member = Actor::Member { member: owner };
        let project = match apply(&mut store, &member, 1, "project.create", json!({ "name": "Spring launch" })) {
            Output::Created { row } => row.id,
            other => panic!("{other:?}"),
        };
        let recounted = filed(apply(&mut store, &member, 2, "item.file", json!({ "project": project, "title": "Order the paper stock" })));
        let written = filed(apply(&mut store, &member, 3, "item.file", json!({ "project": project, "title": "Book the printing press" })));

        store
            .with_ctx(member, NOW, |ctx| {
                let rev = ctx.rev;

                // Written before this change: a recount keeps its revision
                // as its own and moves its `rev` to this change's.
                let mut row: Item = ctx.need(recounted.as_str())?;
                let before = row.rev;
                assert!(before < rev && row.own_rev.is_none(), "the premise: {row:?}");
                row.behind = 1;
                ctx.put_behind(&mut row)?;
                let stored: Item = ctx.need(recounted.as_str())?;
                assert_eq!((stored.rev, stored.own_rev, stored.own_revision()), (rev, Some(before), before), "a recount keeps the own revision");

                // A second recount in the same change keeps it still.
                let mut row = stored;
                row.behind = 2;
                ctx.put_behind(&mut row)?;
                let stored: Item = ctx.need(recounted.as_str())?;
                assert_eq!((stored.rev, stored.own_rev), (rev, Some(before)), "a recount after a recount in one change keeps it");

                // A write of its own clears it: the change is the item's.
                let mut row = stored;
                ctx.put(&mut row)?;
                let stored: Item = ctx.need(recounted.as_str())?;
                assert_eq!((stored.rev, stored.own_rev, stored.own_revision()), (rev, None, rev), "a write of its own clears it");

                // Written in this change, then recounted: the change's own.
                let mut row: Item = ctx.need(written.as_str())?;
                ctx.put(&mut row)?;
                row.behind = 1;
                ctx.put_behind(&mut row)?;
                let stored: Item = ctx.need(written.as_str())?;
                assert_eq!((stored.rev, stored.own_rev, stored.own_revision()), (rev, None, rev), "a recount after a write in one change keeps none");

                // Never written before: none apart from this change's.
                let mut fresh = stored.clone();
                fresh.id = ItemId::parse("itm_01JD0000000000000000000099").unwrap();
                fresh.rev = Revision::ZERO;
                fresh.created_rev = Revision::ZERO;
                fresh.own_rev = Some(Revision(1));
                ctx.put_behind(&mut fresh)?;
                let stored: Item = ctx.need(fresh.id.as_str())?;
                assert_eq!((stored.rev, stored.created_rev, stored.own_rev), (rev, rev, None), "a row never written has none");
                Ok(())
            })
            .unwrap();
    }
}
