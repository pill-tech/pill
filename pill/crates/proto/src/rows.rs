//! Every row of the record, as it is stored and as it is sent to clients.
//!
//! Every row carries `rev` (the workspace revision that last changed it) and
//! `created_rev`. Nothing here is specific to one kind of work: a thing has
//! no built-in kinds and an item has no built-in stages.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ask::Ask;
use crate::board::*;
use crate::echo::clipped_echo;
use crate::wiki::*;
use crate::ids::*;
use crate::rank::Rank;

mod account;
mod project;
mod sandbox;
mod thread;
mod workspace;

pub use account::*;
pub use project::*;
pub use sandbox::*;
pub use thread::*;
pub use workspace::*;

fn is_zero_hue(hue: &u8) -> bool {
    *hue == 0
}

/// The workspace revision: one increasing number per workspace.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(transparent)]
pub struct Revision(pub u64);

impl Revision {
    pub const ZERO: Revision = Revision(0);
    pub fn is_zero(&self) -> bool {
        self.0 == 0
    }
    pub fn next(self) -> Revision {
        Revision(self.0 + 1)
    }
}

impl std::fmt::Display for Revision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Who did something.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Actor {
    /// A person who belongs to the workspace.
    Member { member: MemberId },
    /// An agent, known by the thread it runs in.
    Thread { thread: ThreadId },
    /// A routine's run.
    Routine { routine: RoutineId },
    /// A caller from outside with its own grant.
    Outside { name: String },
    /// The hub itself.
    Hub,
    /// A Sidebar Page, sending through its bridge while `member` views it
    /// ("via page"): never the member's own turn, never a thread. It sends
    /// only [`crate::SIDEBAR_PAGE_SENDS`], held to the page's scope.
    Page { page: SidebarPageId, member: MemberId },
}

impl Actor {
    /// A Sidebar Page's, and the member viewing it.
    pub fn page(&self) -> Option<(&SidebarPageId, &MemberId)> {
        match self {
            Actor::Page { page, member } => Some((page, member)),
            _ => None,
        }
    }

    pub fn member(&self) -> Option<&MemberId> {
        match self {
            Actor::Member { member } => Some(member),
            _ => None,
        }
    }
    pub fn thread(&self) -> Option<&ThreadId> {
        match self {
            Actor::Thread { thread } => Some(thread),
            _ => None,
        }
    }
    pub fn is_hub(&self) -> bool {
        matches!(self, Actor::Hub)
    }
}

// ------------------------------------------------------------ rows as data

macro_rules! row_kinds {
    ($( $variant:ident => $name:tt : $ty:ty ),* $(,)?) => {
        /// The kinds of row in the record.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum RowKind {
            $( $variant, )*
        }

        impl RowKind {
            pub const ALL: &'static [RowKind] = &[ $( RowKind::$variant, )* ];

            pub fn as_str(&self) -> &'static str {
                match self { $( RowKind::$variant => $name, )* }
            }

            pub fn parse(name: &str) -> Option<RowKind> {
                match name { $( $name => Some(RowKind::$variant), )* _ => None }
            }
        }

        /// Any row, with its kind.
        #[allow(clippy::large_enum_variant)]
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(tag = "kind", content = "row", rename_all = "snake_case")]
        pub enum AnyRow {
            $( $variant($ty), )*
        }

        impl AnyRow {
            pub fn kind(&self) -> RowKind {
                match self { $( AnyRow::$variant(_) => RowKind::$variant, )* }
            }

            /// Reads a row of a known kind from its stored JSON.
            pub fn from_json(kind: RowKind, json: &str) -> Result<AnyRow, serde_json::Error> {
                Ok(match kind {
                    $( RowKind::$variant => AnyRow::$variant(serde_json::from_str::<$ty>(json)?), )*
                })
            }

            pub fn rev(&self) -> Revision {
                match self { $( AnyRow::$variant(row) => row.rev, )* }
            }
        }

        $(
            impl From<$ty> for AnyRow {
                fn from(row: $ty) -> AnyRow {
                    AnyRow::$variant(row)
                }
            }
        )*
    };
}

// The message board's rows are in `crate::board`.

row_kinds! {
    Workspace => "workspace": Workspace,
    Member => "member": Member,
    Device => "device": Device,
    Node => "node": Node,
    Contact => "contact": Contact,
    Project => "project": Project,
    Outcome => "outcome": Outcome,
    Item => "item": Item,
    Playbook => "playbook": Playbook,
    GitAccount => "git_account": GitAccount,
    PrLink => "pr_link": PrLink,
    Health => "health": Health,
    Hold => "hold": Hold,
    Thing => "thing": Thing,
    ItemThing => "item_thing": ItemThing,
    Ask => "ask": Ask,
    Notice => "notice": Notice,
    Rule => "rule": Rule,
    RuleUse => "rule_use": RuleUse,
    Role => "role": Role,
    Model => "model": Model,
    Account => "account": Account,
    SignIn => "sign_in": SignIn,
    Harness => "harness": Harness,
    Thread => "thread": Thread,
    Seen => "seen": Seen,
    Wake => "wake": Wake,
    Routine => "routine": Routine,
    Run => "run": Run,
    Connection => "connection": Connection,
    SessionSource => "source": SessionSource,
    Resource => "resource": Resource,
    Place => "place": Place,
    Provider => "provider": Provider,
    QueueEntry => "queue_entry": QueueEntry,
    Job => "job": Job,
    Page => "page": Page,
    Note => "note": Note,
    Channel => "channel": Channel,
    Plugin => "plugin": Plugin,
    ChannelRule => "channel_rule": ChannelRule,
    Recall => "recall": Recall,
    BoardChannel => "board_channel": BoardChannel,
    BoardPost => "board_post": BoardPost,
    Compartment => "compartment": Compartment,
    BoardLabel => "board_label": BoardLabel,
    BoardClaim => "board_claim": BoardClaim,
    BoardSchedule => "board_schedule": BoardSchedule,
    BoardWatch => "board_watch": BoardWatch,
    BoardRead => "board_read": BoardRead,
    BoardGrant => "board_grant": BoardGrant,
    BoardSchema => "board_schema": BoardSchema,
    Dictation => "dictation": crate::dictation::Dictation,
    Tts => "tts": crate::tts::Tts,
    WikiPage => "wiki_page": WikiPage,
    WikiRevision => "wiki_revision": WikiRevision,
    WikiReviewSchedule => "wiki_review_schedule": WikiReviewSchedule,
    WikiAsset => "wiki_asset": WikiAsset,
    OutwardAction => "outward_action": crate::outward::OutwardAction,
    SidebarPage => "sidebar_page": crate::sidebar_page::SidebarPage,
    SidebarPageEntry => "sidebar_page_entry": crate::sidebar_page::SidebarPageEntry,
    AssistantRequest => "assistant_request": crate::assistant::AssistantRequest,
    Preapproval => "preapproval": crate::assistant::Preapproval,
    AuditEntry => "audit_entry": crate::assistant::AuditEntry,
    A2aMessage => "a2a_message": crate::assistant::A2aMessage,
    Subscription => "subscription": crate::assistant::Subscription,
    Skill => "skill": crate::skills_mcp::SkillRow,
    McpServer => "mcp_server": crate::skills_mcp::McpServerRow,
    IntegrationConnection => "integration_connection": crate::integrations::IntegrationConnectionRow,
    IntegrationProfile => "integration_profile": crate::integrations::IntegrationProfileRow,
    IntegrationAccess => "integration_access": crate::integrations::IntegrationAccessPolicy,
    IntegrationThreadGrant => "integration_thread_grant": crate::integrations::IntegrationThreadGrant,
    IntegrationAccessRequest => "integration_access_request": crate::integrations::IntegrationAccessRequestRow,
    IntegrationSession => "integration_session": crate::integration_sessions::IntegrationSessionRow,
    Deliverable => "deliverable": crate::deliverable::Deliverable,
    DeliverableRevision => "deliverable_revision": crate::deliverable::DeliverableRevision,
    DeliverableNote => "deliverable_note": crate::deliverable::DeliverableNote,
    DeliverablePin => "deliverable_pin": crate::deliverable::DeliverablePin,
    Decision => "decision": crate::decision::DecisionRow,
    AssistantNote => "assistant_note": crate::assistant::AssistantNoteRow,
    Snippet => "snippet": crate::composer::SnippetRow,
    ComposerDraft => "composer_draft": crate::composer::ComposerDraftRow,
}

/// A row, named by its kind and its key.
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub struct RowRef {
    pub kind: RowKind,
    pub id: String,
}

impl RowRef {
    pub fn new(kind: RowKind, id: impl Into<String>) -> RowRef {
        RowRef {
            kind,
            id: id.into(),
        }
    }
}

impl std::fmt::Display for RowRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.kind.as_str(), self.id)
    }
}

/// The key of the one workspace row.
pub const WORKSPACE_KEY: &str = "workspace";

impl AnyRow {
    /// The row's key within its kind.
    pub fn key(&self) -> String {
        match self {
            AnyRow::Workspace(_) => WORKSPACE_KEY.to_owned(),
            AnyRow::Member(r) => r.id.to_string(),
            AnyRow::Device(r) => r.id.to_string(),
            AnyRow::Node(r) => r.id.to_string(),
            AnyRow::Contact(r) => r.id.to_string(),
            AnyRow::Project(r) => r.id.to_string(),
            AnyRow::Outcome(r) => r.id.to_string(),
            AnyRow::Item(r) => r.id.to_string(),
            AnyRow::Playbook(r) => r.id.to_string(),
            AnyRow::GitAccount(r) => r.id.to_string(),
            AnyRow::PrLink(r) => r.id.to_string(),
            AnyRow::Health(r) => r.of.key(),
            AnyRow::Hold(r) => r.id.to_string(),
            AnyRow::Thing(r) => r.id.to_string(),
            AnyRow::ItemThing(r) => item_thing_key(&r.item, &r.thing),
            AnyRow::Ask(r) => r.id.to_string(),
            AnyRow::Notice(r) => r.id.to_string(),
            AnyRow::Rule(r) => r.id.to_string(),
            AnyRow::RuleUse(r) => rule_use_key(&r.rule, r.seq),
            AnyRow::Role(r) => r.id.to_string(),
            AnyRow::Model(r) => r.name.clone(),
            AnyRow::Account(r) => r.name.clone(),
            AnyRow::SignIn(r) => r.account.clone(),
            AnyRow::Harness(r) => r.name.clone(),
            AnyRow::Thread(r) => r.id.to_string(),
            AnyRow::Seen(r) => seen_key(&r.member, &r.row),
            AnyRow::Wake(r) => r.id.to_string(),
            AnyRow::Routine(r) => r.id.to_string(),
            AnyRow::Run(r) => r.id.to_string(),
            AnyRow::Connection(r) => r.id.to_string(),
            AnyRow::SessionSource(r) => format!("{}:{}", r.node, r.path),
            AnyRow::Resource(r) => r.id.to_string(),
            AnyRow::Place(r) => r.id.to_string(),
            AnyRow::Provider(r) => r.name.clone(),
            AnyRow::QueueEntry(r) => r.who.key(),
            AnyRow::Job(r) => r.id.to_string(),
            AnyRow::Page(r) => r.id.to_string(),
            AnyRow::Note(r) => r.id.to_string(),
            AnyRow::Channel(r) => r.name.clone(),
            AnyRow::Plugin(r) => r.id.clone(),
            AnyRow::ChannelRule(r) => format!("{}:{}", r.channel, r.matches),
            AnyRow::Recall(r) => r.id.to_string(),
            AnyRow::BoardChannel(r) => r.id.to_string(),
            AnyRow::BoardPost(r) => r.id.to_string(),
            AnyRow::Compartment(r) => r.id.to_string(),
            AnyRow::BoardLabel(r) => board_label_key(&r.post, &r.key),
            AnyRow::BoardClaim(r) => r.id.to_string(),
            AnyRow::BoardSchedule(r) => r.id.to_string(),
            AnyRow::BoardWatch(r) => r.id.to_string(),
            AnyRow::BoardRead(r) => board_read_key(&r.reader, &r.project),
            AnyRow::BoardGrant(r) => r.id.to_string(),
            AnyRow::BoardSchema(r) => r.name.clone(),
            AnyRow::Dictation(_) => crate::dictation::DICTATION_KEY.to_owned(),
            AnyRow::Tts(_) => crate::tts::TTS_KEY.to_owned(),
            AnyRow::WikiPage(r) => r.id.to_string(),
            AnyRow::WikiRevision(r) => wiki_revision_key(&r.page, r.version),
            AnyRow::WikiReviewSchedule(r) => r.project.to_string(),
            AnyRow::WikiAsset(r) => r.id.to_string(),
            AnyRow::OutwardAction(r) => r.id.to_string(),
            AnyRow::SidebarPage(r) => r.id.to_string(),
            AnyRow::SidebarPageEntry(r) => r.id.to_string(),
            AnyRow::AssistantRequest(r) => r.id.to_string(),
            AnyRow::Preapproval(r) => r.id.to_string(),
            AnyRow::AuditEntry(r) => r.id.to_string(),
            AnyRow::A2aMessage(r) => r.id.to_string(),
            AnyRow::Subscription(r) => r.id.to_string(),
            AnyRow::Skill(r) => r.id.to_string(),
            AnyRow::McpServer(r) => r.id.to_string(),
            AnyRow::IntegrationConnection(r) => r.id.to_string(),
            AnyRow::IntegrationProfile(r) => r.id.to_string(),
            AnyRow::IntegrationAccess(r) => r.key(),
            AnyRow::IntegrationThreadGrant(r) => r.id.to_string(),
            AnyRow::IntegrationAccessRequest(r) => r.id.to_string(),
            AnyRow::IntegrationSession(r) => r.id.to_string(),
            AnyRow::Deliverable(r) => r.id.to_string(),
            AnyRow::DeliverableRevision(r) => r.id.to_string(),
            AnyRow::DeliverableNote(r) => r.id.to_string(),
            AnyRow::DeliverablePin(r) => r.subject.key(),
            AnyRow::Decision(r) => r.id.to_string(),
            AnyRow::AssistantNote(r) => r.id.to_string(),
            AnyRow::Snippet(r) => r.id.to_string(),
            AnyRow::ComposerDraft(r) => r.id.clone(),
        }
    }

    pub fn row_ref(&self) -> RowRef {
        RowRef::new(self.kind(), self.key())
    }
}

pub fn item_thing_key(item: &ItemId, thing: &ThingId) -> String {
    format!("{item}:{thing}")
}

pub fn rule_use_key(rule: &RuleId, seq: u32) -> String {
    format!("{rule}:{seq:010}")
}

/// A list a member reads on every device, whose seen mark is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SeenList {
    /// `what_changed`: a legacy wire key no screen writes, still accepted
    /// and read; it was the changes made while he was away.
    WhatChanged,
    /// The Inbox (`needs_you` on the wire): what waits on him.
    NeedsYou,
}

impl SeenList {
    pub fn as_str(self) -> &'static str {
        match self {
            SeenList::WhatChanged => "what_changed",
            SeenList::NeedsYou => "needs_you",
        }
    }

    /// The row a list's seen mark names: the workspace's list.
    pub fn row(self) -> RowRef {
        RowRef::new(RowKind::Workspace, format!("list:{}", self.as_str()))
    }
}

pub fn seen_key(member: &MemberId, row: &RowRef) -> String {
    format!("{member}:{}:{}", row.kind.as_str(), row.id)
}

/// The collections a client syncs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SyncCollection {
    /// Projects, outcomes, roles, rules, places, providers, queue, members,
    /// contacts, models, accounts, harnesses, nodes, channels, routines,
    /// connections, resources, playbooks, holds, wiki pages and their
    /// Hive Review schedules, outward actions, sidebar pages (their
    /// manifests: never their store, datasets or diagnostics), integrations'
    /// connections, profiles, places' access and Allow once grants (Wave B:
    /// never a secret, which stays on the machine that keeps it), the
    /// skills and MCP servers the hub keeps (their manifests and named
    /// secrets: never a file's bytes or a secret's value), the composer's
    /// prompt snippets, and the workspace row. Never a wiki's pictures: they are read on demand
    /// (`wiki.asset_list`, `wiki.asset_read`), not synced.
    Core,
    /// Open items, their things, open asks, pending wakes, notices, the
    /// newest 200 recalls, each routine's newest runs, each thread's newest
    /// jobs, threads' requests for an integration, and the metered
    /// integration sessions still running (or owing a stop), and the drafts
    /// members have not sent (whatever thread each is in: a client with a
    /// working set is sent every one, so none is hidden with a thread at
    /// rest).
    Open,
    /// The thread index, and `seen`.
    Threads,
}

impl SyncCollection {
    pub const ALL: [SyncCollection; 3] = [
        SyncCollection::Core,
        SyncCollection::Open,
        SyncCollection::Threads,
    ];

    /// The kinds of row the collection can hold.
    pub fn kinds(&self) -> &'static [RowKind] {
        match self {
            SyncCollection::Core => &[
                RowKind::Workspace,
                RowKind::Project,
                RowKind::Outcome,
                RowKind::Role,
                RowKind::Rule,
                RowKind::Place,
                RowKind::Provider,
                RowKind::QueueEntry,
                RowKind::Member,
                RowKind::Contact,
                RowKind::Model,
                RowKind::Account,
                RowKind::SignIn,
                RowKind::Harness,
                RowKind::Node,
                RowKind::Device,
                RowKind::Channel,
                RowKind::Plugin,
                RowKind::ChannelRule,
                RowKind::Routine,
                RowKind::Connection,
                RowKind::Resource,
                RowKind::Playbook,
                RowKind::Hold,
                RowKind::SessionSource,
                RowKind::GitAccount,
                RowKind::Health,
                RowKind::Compartment,
                RowKind::Dictation,
                RowKind::Tts,
                RowKind::WikiPage,
                RowKind::WikiReviewSchedule,
                RowKind::OutwardAction,
                RowKind::SidebarPage,
                RowKind::Decision,
                RowKind::AssistantRequest,
                RowKind::AssistantNote,
                RowKind::Snippet,
                RowKind::Preapproval,
                RowKind::AuditEntry,
                RowKind::A2aMessage,
                RowKind::Subscription,
                RowKind::IntegrationConnection,
                RowKind::IntegrationProfile,
                RowKind::IntegrationAccess,
                RowKind::IntegrationThreadGrant,
                RowKind::Skill,
                RowKind::McpServer,
            ],
            SyncCollection::Open => &[
                RowKind::Item,
                RowKind::Thing,
                RowKind::ItemThing,
                RowKind::Ask,
                RowKind::Wake,
                RowKind::Notice,
                RowKind::Recall,
                RowKind::Run,
                RowKind::PrLink,
                RowKind::Job,
                RowKind::IntegrationAccessRequest,
                RowKind::IntegrationSession,
                RowKind::ComposerDraft,
            ],
            SyncCollection::Threads => &[RowKind::Thread, RowKind::Seen],
        }
    }
}

/// One change in a collection since a revision.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum Change {
    /// The row as it is now. It carries the revision that last changed it.
    Put { row: AnyRow },
    /// The row is no longer in the collection: removed, or no longer open.
    Gone { row: RowRef, rev: Revision },
}

impl Change {
    pub fn rev(&self) -> Revision {
        match self {
            Change::Put { row } => row.rev(),
            Change::Gone { rev, .. } => *rev,
        }
    }
    pub fn row_ref(&self) -> RowRef {
        match self {
            Change::Put { row } => row.row_ref(),
            Change::Gone { row, .. } => row.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
