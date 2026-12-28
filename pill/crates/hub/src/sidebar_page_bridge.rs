//! The bridge a Sidebar Page calls Pill through (`sidebar_page.call`).
//!
//! A Page is written by an agent and goes live with no person reading it,
//! and runs while the member views it. So it gets no more than the agents
//! that write it: the work of its own scope, under that scope's walls.
//!
//! - **Default-deny.** A Page sends only the commands in [`COMMANDS`] and
//!   makes only the reads in [`READS`]; every other command and read of
//!   Pill is refused ([`BLOCKED_COMMANDS`], [`BLOCKED_READS`]), and a test
//!   holds the two lists to the whole registry, so a command or read added
//!   later is refused until someone classifies it.
//! - **Its scope's walls.** A project's Page sees and touches what a thread
//!   of work of that project would; a Home Page what a thread of work
//!   outside every project would: no sealed compartment it is outside, and
//!   never the assistant's conversations. Each command and read names its
//!   target ([`Scope`]) and the bridge holds it there before anything runs:
//!   a target across the wall is refused exactly as one that is not there.
//!   `record.rows` reads under the scope's own [`Sight`], and only the
//!   collections a View is made for ([`ALLOWED_RECORD_COLLECTIONS`]); every
//!   other one ([`BLOCKED_RECORD_COLLECTIONS`]) is refused before anything
//!   is read, in the same words whether it was named or inferred from an
//!   `id`, so no View learns which rows are kept. Of an allowed collection's
//!   rows, what reaches past the work itself ([`VIEW_UNSAID_FIELDS`]: a
//!   place's node and the tools it gives, a member's own preferences) is
//!   taken off before the View reads them.
//! - **The member's approvals.** With the workspace asking first before
//!   commands (`asks_first`: `commands` or `everything`), a Page sends none.
//! - **Provenance.** Each command goes in under an id that names the Page
//!   and the version that sent it (`spg:<page>:v<n>:<call>`): every event
//!   it causes carries that id as its cause, in the same transaction. The
//!   hub also notes it on the Page (`sidebar_page.called`,
//!   `via page "<Title>" vN`).

use std::collections::HashMap;
use std::sync::OnceLock;

use pill_proto::reads::RowCollection;
use pill_proto::{Actor, AsksFirst, Item, MemberId, Outcome, ProjectId, Rejected, RowKind, RowRef, SidebarPage, SidebarPageCallArgs, SidebarPageCallNoted, Thread, ThreadId, Workspace, WORKSPACE_KEY};
use serde_json::{json, Value};

use crate::reads::{sight_from, Rows, Sight};
use crate::record::Record;
use crate::registry::ReadWith;

/// How a command or read a Page makes is held to the Page's scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Its `project`: the Page's own (filled in when left out), or for a
    /// Home Page one of the projects Home's work sees (named).
    Project,
    /// The `item` it names, by that item's project; an item filed or moved
    /// names its `outcome` and `project` too, each held alike.
    Item,
    /// The `thread` it names: one the scope's work sees.
    Thread,
    /// The `outcome` it names, by that outcome's project.
    Outcome,
    /// The Page itself (`page`): its own store and datasets alone.
    OwnPage,
    /// A sidebar page it names (`page`): one on a sidebar the scope sees.
    Page,
    /// Read under the scope's own sight (`record.rows`).
    Seen,
    /// Files on the member's nodes: no project's, read as the member.
    Nodes,
    /// An ask the Page raises as itself (`ask.raise`): for the member
    /// viewing it alone, naming no thread, about an `item` the scope sees
    /// at most, in the plain parts and inline blocks [`ask_raise_held`]
    /// lets through.
    Ask,
}

/// The commands a Page may send, each with its scope.
///
/// None of them speaks as the member to an agent, or carries an authority a
/// thread would be refused or asked for: a Page's message to a thread, the
/// threads and discussions it starts, its board posts, its outcome verbs
/// and its own badge go as the Page itself (`Actor::Page`, "via page"), never as a
/// member turn; a pinned wiki page, the rules, and an item a thread or
/// another member holds, are refused here ([`hold`]).
pub const COMMANDS: &[(&str, Scope)] = &[
    // Sent as the page itself ("via page", `Actor::Page`), never as the
    // member: [`pill_proto::SIDEBAR_PAGE_SENDS`].
    ("thread.send", Scope::Thread),
    ("thread.create", Scope::Project),
    ("discussion.create", Scope::Project),
    ("board.post", Scope::Project),
    ("board.reply", Scope::Project),
    ("board.react", Scope::Project),
    ("outcome.rename", Scope::Outcome),
    ("outcome.state", Scope::Outcome),
    ("outcome.rank", Scope::Outcome),
    ("outcome.park", Scope::Outcome),
    ("outcome.resume", Scope::Outcome),
    ("ask.raise", Scope::Ask),
    ("sidebar_page.badge_set", Scope::OwnPage),
    // Sent as the member viewing the page.
    ("wiki.write", Scope::Project),
    ("wiki.flag_stale", Scope::Project),
    ("wiki.verify", Scope::Project),
    ("item.file", Scope::Project),
    ("item.close", Scope::Item),
    ("item.reopen", Scope::Item),
    ("item.rank", Scope::Item),
    ("item.move", Scope::Item),
    ("sidebar_page.store_set", Scope::OwnPage),
    ("sidebar_page.dataset_put", Scope::OwnPage),
];

/// The reads a Page may make, each with its scope.
pub const READS: &[(&str, Scope)] = &[
    ("board.list_channels", Scope::Project),
    ("board.read", Scope::Project),
    ("board.search", Scope::Project),
    ("board.tasks", Scope::Project),
    ("wiki.index", Scope::Project),
    ("wiki.read", Scope::Project),
    ("wiki.search", Scope::Project),
    ("wiki.history", Scope::Project),
    ("record.rows", Scope::Seen),
    ("files.list_on_node", Scope::Nodes),
    ("files.read_from_node", Scope::Nodes),
    ("sidebar_page.list", Scope::Project),
    ("sidebar_page.read", Scope::Page),
    ("sidebar_page.diagnostics", Scope::Page),
    ("sidebar_page.store_get", Scope::Page),
    ("sidebar_page.dataset_get", Scope::Page),
    ("sidebar_page.action_run", Scope::OwnPage),
];

/// What a View's bridge carries for the member viewing it and never for a
/// thread, which has a tool of its own for it, held to who may call that
/// tool: an action's run (`sidebar_page_action_run`), walled from a
/// project's Hive (`tools::HIVE_EXCLUDED`).
pub const THREADS_OWN_TOOLS: &[&str] = &["sidebar_page.action_run"];

/// Whether a View's bridge carries a command or a read for a thread at all
/// (`sidebar_page.call`).
pub fn carried_for_a_thread(name: &str) -> bool {
    (command_scope(name).is_some() || read_scope(name).is_some()) && !THREADS_OWN_TOOLS.contains(&name)
}

/// Every other command, refused to a Page, by name. Classify a new command
/// here or in [`COMMANDS`]: a test fails until it is one or the other.
/// Refused above all: what is the member's own say (answers, approvals,
/// sign-offs, settings, rules, roles, models, gates, compartments, reaches,
/// paths, holds, the workspace), what reaches outside (channels, the
/// assistant), what runs or installs code (jobs, routines, MCP servers,
/// skills, connections), what mints or takes credentials, devices and
/// nodes, and the life of Pages themselves.
pub const BLOCKED_COMMANDS: &[&str] = &[
    // A member's own sign-ins for Views let go: never a View's to do.
    "sidebar_page.auth_disconnect",
    // Blanket approval for public pill.link card shares: the member's alone.
    "card.set_public_links",
    "a2a",
    "account",
    "agent_node",
    "api_provider",
    // Every ask command but `ask.raise` (in [`COMMANDS`]): answering,
    // changing or withdrawing an ask is the member's, or an agent's.
    "ask.answer",
    "ask.answer_many",
    "ask.combine",
    "ask.edit",
    "ask.escalate",
    "ask.split",
    "ask.take_back",
    "ask.update",
    "ask.withdraw",
    "assistant",
    "attachment",
    "board.channel_pref",
    "board.channel_update",
    "board.create_channel",
    "board.delete",
    "board.edit",
    "board.grant_set",
    "board.label",
    "board.mark_read",
    "board.post_many",
    "board.schedule",
    "board.schedule_cancel",
    "board.schema_register",
    "board.task_assign",
    "board.task_block",
    "board.task_cancel",
    "board.task_claim",
    "board.task_complete",
    "board.task_create",
    "board.task_done",
    "board.task_fail",
    "board.task_move",
    "board.task_plan",
    "board.task_release",
    "board.task_reopen",
    "board.task_renew",
    "board.task_unblock",
    "board.unwatch",
    "board.watch",
    "channel",
    "compartment",
    // The member's drafts not sent yet (C13): his own screens' alone.
    "composer_draft",
    "connection",
    // A consult running stopped or paused (`consult.cancel`,
    // `consult.pause`): a thread's or the member's, never a page's (the
    // hub refuses `Actor::Page` too).
    "consult",
    "contact",
    "contact_channel",
    // A decision a conversation settled (Wave HM-5): said in a thread, never
    // by a page (the record refuses `Actor::Page` too).
    "decision",
    "deliverable",
    "device",
    "dictation",
    "fleet",
    "git_account",
    "harness",
    "hold",
    "hub",
    // An integration's profiles and who may use them: the member's alone.
    "integration",
    "item.batch",
    "item.claim",
    "item.decide_overlap",
    "item.drop",
    "item.hold",
    "item.park",
    "item.release",
    "item.renew",
    "item.resume",
    "item.set_scope",
    "item.stuck",
    "item.wait",
    "job",
    "mcp_server",
    // A metered render's Approve, Cancel and upsert (NI-W7): the owner's,
    // from a render's card, never a page's.
    "media_render",
    "member",
    "model",
    "node",
    "note",
    "notice",
    "notifications",
    "outcome.close",
    "outcome.create",
    "outcome.hand_over",
    "outcome.move",
    "outcome.propose",
    "outcome.reorder",
    "outward",
    "page",
    "picture",
    "pill_router",
    "place",
    "playbook",
    "plugin",
    "pr",
    "project",
    "provider",
    "queue",
    "reach",
    "resource",
    "role",
    "routine",
    "rule",
    "sandbox",
    "sandbox_provider",
    // The vault (VC-1): kept, granted and used by the owner and his
    // threads, never by a View.
    "secret",
    // Settings proposed to the member as one ask (`settings.propose`): an
    // agent's, never a View's; what it proposes is the member's say.
    "settings",
    "sidebar_page.action_approve",
    "sidebar_page.archive",
    "sidebar_page.delete",
    "sidebar_page.ready_ack",
    "sidebar_page.report_error",
    "sidebar_page.revert",
    "sidebar_page.unarchive",
    "sidebar_page.update_meta",
    "sidebar_page.upsert",
    "skill",
    // The composer's prompt snippets (C12): the member's and his threads',
    // never a View's (the record refuses `Actor::Page` too).
    "snippet",
    "source",
    "thing",
    "thread.allow_paths",
    "thread.answer_peer",
    "thread.archive",
    "thread.ask_peer",
    "thread.compact",
    "thread.cua_stop",
    "thread.edit",
    "thread.fork",
    "thread.handoff",
    "thread.integration_choose",
    "thread.interrupt",
    "thread.link",
    "thread.move",
    "thread.pin",
    "thread.pin_place",
    "thread.queued_cancel",
    "thread.queued_clear",
    "thread.queued_edit",
    "thread.queued_move",
    "thread.register",
    "thread.remove",
    "thread.rename",
    "thread.reorder",
    "thread.respond",
    "thread.restore",
    "thread.rewind",
    // A thread's harness session rotated in place: the member's, the
    // thread's own or its Hive's, never a Page's.
    "thread.rotate",
    "thread.seen",
    "thread.send_attached",
    "thread.set_auto_settle",
    "thread.set_prompt_cache_ttl",
    "thread.set_target",
    "thread.set_vm_network",
    "thread.snooze",
    "thread.steer",
    "thread.unarchive",
    "thread.wait_helpers",
    // Settling a place's idle threads: the member's, never a View's.
    "threads.settle_idle",
    "token",
    "usage",
    // Password-manager sync for the vault (VS-1): its sources, syncs and
    // conflicts are the owner's alone, never a View's.
    "vault",
    "wait",
    "wake",
    "wiki.archive",
    "wiki.asset_upload",
    "wiki.check_watch_paths",
    "wiki.move",
    "wiki.pin",
    "wiki.review_schedule_set",
    "wiki.review_start",
    "wiki.split",
    "wiki.unarchive",
    "workspace",
    // A mounted View's typed data and a project's Kept-in-Pill rows
    // (Foundations F2): the host's and the agents' alone, never through a
    // View's generic bridge, whatever a later registry names under them.
    "view_contract",
    "sidebar_page.contract_store_list",
    "sidebar_page.contract_store_upsert",
];

/// Every other read, refused to a Page, by name or by group (as
/// [`BLOCKED_COMMANDS`]): the member's and the app's own, a sandbox's, the
/// assistant's, Memory (its reach is a thread's to hold), files kept on the
/// hub, and the bridge itself.
pub const BLOCKED_READS: &[&str] = &[
    // The integrations catalog as Settings reads it and a profile's kept
    // secrets: an integration's setup is the owner's, never a page's.
    "integration",
    "accounts",
    "agent_node",
    // The screens waiting to pair: the owner's and his assistant's alone.
    "device.pairing_requests",
    "assistant",
    "attachment",
    "board.grants_explain",
    "board.leases",
    "board.schedules",
    "board.stats",
    "board.watches",
    // pill.link cards in the In-app chat and the shared links ledger: the
    // member's app's alone (`APP_ONLY_READS`), never a View's.
    "cards",
    "channel",
    "channels",
    "deliverables",
    "dictation",
    "entities",
    // A live public link to a file (pill.link `/d/…`): a capability a Page
    // must never mint, whatever its own scope reads.
    "files.download_link",
    "files.find",
    "files.grep",
    "files.recent",
    "files.reveal",
    "files.stream_ticket",
    "files.upload_ticket",
    "files.volumes",
    "fleet",
    "git",
    "harness",
    "hub",
    // The Inbox's past carries integration access requests, a collection
    // refused to Views ([`BLOCKED_RECORD_COLLECTIONS`]): a View reads its
    // scope's asks and notices with `record.rows`.
    "inbox.history",
    "items",
    "job",
    "lifecycle",
    // Metered media renders (NI-W7): the app's own reads.
    "media_renders",
    "memory",
    // models.dev searched for the Add models sheet: the app's and an agent's.
    "models",
    "node",
    "outward",
    "page",
    "pill_router",
    "places",
    "plugin",
    "plugins",
    "project",
    "providers",
    "recall",
    "release",
    "render",
    "reply",
    "sandbox",
    "sandboxes",
    // A secret's earlier versions (AVW-1): the owner's Vault screen's alone.
    "secret",
    "secrets",
    "skill",
    "settings",
    "sidebar_page.action_preflight",
    "sidebar_page.call",
    // A project's Kept-in-Pill rows are its agents' (and its Views' only
    // through their host's typed port, `view_contract`), never a View's
    // generic bridge's.
    "sidebar_page.contract_store_list",
    "sidebar_page.contract_store_upsert",
    "sidebar_page.guide",
    "thread",
    "threads",
    "usage",
    // A mounted View's typed data: the host's alone (`APP_ONLY_READS`).
    "view_contract",
    // A View offer (Foundations F4-A): the host's alone (`APP_ONLY_READS`).
    "view_offer",
    "wiki.asset_list",
    "wiki.asset_read",
];

/// The collections a View reads with `record.rows`: its scope's own work,
/// as `pill.data` names them (`client/app/src/views/viewHost.ts`,
/// `COLLECTIONS`, in the same order; a test holds the two together).
pub const ALLOWED_RECORD_COLLECTIONS: &[RowCollection] = &[
    RowCollection::Projects,
    RowCollection::Outcomes,
    RowCollection::Items,
    RowCollection::Asks,
    RowCollection::Roles,
    RowCollection::Playbooks,
    RowCollection::Rules,
    RowCollection::Routines,
    RowCollection::Places,
    RowCollection::Pages,
    RowCollection::Notices,
    RowCollection::Threads,
    RowCollection::Decisions,
    RowCollection::Members,
];

/// Every other collection, refused to a View's `record.rows` (default-deny:
/// one added later is refused until a test classifies it here or in
/// [`ALLOWED_RECORD_COLLECTIONS`]). The member's and the hub's own: what
/// reaches outside (channels, contacts), devices and nodes, what runs or
/// installs code (connections, MCP servers, skills, plugins, jobs, runs),
/// integrations and the sign-ins and access kept for them, the workspace,
/// compartments and holds, and the record's own bookkeeping.
pub const BLOCKED_RECORD_COLLECTIONS: &[RowCollection] = &[
    RowCollection::Channels,
    RowCollection::Contacts,
    RowCollection::Devices,
    RowCollection::Nodes,
    RowCollection::Models,
    RowCollection::Harnesses,
    RowCollection::Connections,
    RowCollection::Resources,
    RowCollection::Holds,
    RowCollection::Compartments,
    RowCollection::GitAccounts,
    RowCollection::Wakes,
    RowCollection::Skills,
    RowCollection::McpServers,
    RowCollection::IntegrationConnections,
    RowCollection::IntegrationProfiles,
    RowCollection::IntegrationAccess,
    RowCollection::IntegrationThreadGrants,
    RowCollection::IntegrationAccessRequests,
    RowCollection::Workspace,
    RowCollection::Health,
    RowCollection::Sources,
    RowCollection::Plugins,
    RowCollection::ChannelRules,
    RowCollection::PrLinks,
    RowCollection::Jobs,
    RowCollection::Runs,
    RowCollection::QueueEntries,
    RowCollection::SignIns,
    RowCollection::Things,
    RowCollection::ItemThings,
    RowCollection::RuleUses,
    RowCollection::Snippets,
];

/// The fields a View's `record.rows` never carries of an allowed
/// collection's rows, though its sight reads them: what a place gives the
/// harnesses it runs (its paired node, its MCP servers and skills), a
/// member's own preferences (notifications, UI, What's New) and In-app read mark, and of a
/// thread the machine it runs on, the folders it was let read there, and
/// where it is pinned to run (`target`, and a contact's `runs_at`: written
/// `node:<nod_…>` or `vm:<nod_…>` for a machine). Beside a thread's
/// `place`, any of these would give back each place's node.
/// Taken off every row after the read ([`without_unsaid_fields`]), with
/// any `<field>_truncated` a brief row says of them, `fields` named or
/// not; the member's own reads keep them whole, and a thread's own reads
/// and its call through a View keep them as `Seer::see` tells a thread (a
/// member's `notification_prefs` with only the overrides of projects it
/// sees and none of his per-device choices, and no `in_app_read_at`,
/// #27952). Every other key of these rows is shown, and a test holds each
/// key of them to one or the other
/// (`every_key_of_a_scrubbed_collections_rows_is_classified_for_views`).
pub const VIEW_UNSAID_FIELDS: &[(RowCollection, &[&str])] = &[
    (RowCollection::Places, &["node", "mcp_servers", "skills"]),
    (RowCollection::Members, &["notification_prefs", "ui_prefs", "whats_new_seen", "in_app_read_at"]),
    (RowCollection::Threads, &["node", "node_paths", "granted_paths", "target", "runs_at"]),
];

/// A collection's name, as `record.rows` takes it (`integration_connections`).
fn row_collection_name(collection: &RowCollection) -> String {
    serde_json::to_value(collection).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// [`ALLOWED_RECORD_COLLECTIONS`] as the guide and a refusal say them:
/// each name in backticks, in order, comma-separated.
pub(crate) fn allowed_record_collections_said() -> String {
    ALLOWED_RECORD_COLLECTIONS.iter().map(|c| format!("`{}`", row_collection_name(c))).collect::<Vec<_>>().join(", ")
}

/// [`VIEW_UNSAID_FIELDS`] as the guide says them, one clause a collection,
/// joined by `; `: a ``places`` row comes without ``node``, ``mcp_servers``
/// or ``skills``.
pub(crate) fn view_unsaid_fields_said() -> String {
    let each: Vec<String> = VIEW_UNSAID_FIELDS
        .iter()
        .map(|(collection, fields)| {
            let named: Vec<String> = fields.iter().map(|field| format!("`{field}`")).collect();
            let (last, rest) = named.split_last().map(|(last, rest)| (last.clone(), rest.join(", "))).unwrap_or_default();
            let fields = if rest.is_empty() { last } else { format!("{rest} or {last}") };
            format!("a `{}` row comes without {fields}", row_collection_name(collection))
        })
        .collect();
    each.join("; ")
}

/// The words every `record.rows` a View may not make is refused in: the
/// same for a collection named, one inferred from an `id`, one of no such
/// name, and none at all. They name no id, row, count, field or cursor.
fn record_rows_refused() -> String {
    format!("a view reads `record_rows` of its own work alone: name its `collection`, one of {}", allowed_record_collections_said())
}

/// `record.rows` from a View, held before anything is read: the collection
/// it reads, worked out as the read will (a `collection` named, else one
/// inferred from the `id`'s prefix, `tool_aliases::record_rows_collection`),
/// is one of [`ALLOWED_RECORD_COLLECTIONS`]. Anything else, a malformed or
/// unknown `collection` or `id` and none at all included, is refused in
/// [`record_rows_refused`]'s words alone. The arguments go on as sent, so
/// an allowed read answers exactly as it did (`collection_from` too).
fn record_rows_held(args: &Value) -> Result<RowCollection, String> {
    let mut read = args.clone();
    let collection = match crate::tool_aliases::record_rows_collection(&mut read) {
        Ok(Some(inferred)) => Some(inferred),
        Ok(None) => read.get("collection").filter(|named| !named.is_null()).and_then(|named| serde_json::from_value::<RowCollection>(named.clone()).ok()),
        Err(_) => None,
    };
    collection.filter(|collection| ALLOWED_RECORD_COLLECTIONS.contains(collection)).ok_or_else(record_rows_refused)
}

/// Whether a name is listed in a classification: by itself, or by its
/// group (the part before its first dot).
#[cfg(test)]
fn listed(list: &[&str], name: &str) -> bool {
    let group = name.split('.').next().unwrap_or(name);
    list.iter().any(|entry| *entry == name || (!entry.contains('.') && *entry == group))
}

/// A command's scope, when a Page may send it.
pub fn command_scope(name: &str) -> Option<Scope> {
    COMMANDS.iter().find(|(command, _)| *command == name).map(|(_, scope)| *scope)
}

/// A read's scope, when a Page may make it.
pub fn read_scope(name: &str) -> Option<Scope> {
    READS.iter().find(|(read, _)| *read == name).map(|(_, scope)| *scope)
}

/// Every command's and read's name by the name a tool gives it
/// (`item_claim`) and its own (`item.claim`), read once.
fn names() -> &'static HashMap<String, (&'static str, bool)> {
    static NAMES: OnceLock<HashMap<String, (&'static str, bool)>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = HashMap::new();
        for name in pill_proto::COMMAND_NAMES {
            names.insert((*name).to_owned(), (*name, false));
            names.insert(crate::tools::tool_name(name), (*name, false));
        }
        for name in pill_proto::read_names().into_iter().chain(pill_proto::reads::PARITY_READS.iter().copied()) {
            names.insert(name.to_owned(), (name, true));
            names.insert(crate::tools::tool_name(name), (name, true));
        }
        names
    })
}

/// A tool's name as a Page may write it, as the read or command it is.
pub fn resolve(tool: &str) -> Option<(&'static str, bool)> {
    names().get(tool.trim()).copied()
}

/// The words a target across the wall is refused in: the same as for one
/// that is not there.
fn not_there(kind: RowKind, id: &str) -> String {
    Rejected::not_found(RowRef::new(kind, id.to_owned())).to_string()
}

/// What a Page's scope sees: the sight of a thread of work in its project
/// (or outside every project, for a Home Page), worked out with no row of
/// its own, never the assistant's.
pub(crate) async fn page_sight(record: &Record, page: &SidebarPage, member: MemberId) -> Result<Sight, String> {
    // Worked out once per page, member and revision of the record: any
    // change to the record (a project sealed, a thread moved) works it out
    // again before the next call.
    let rev = record.revision();
    let key = (page.id.clone(), page.project.clone(), member.clone());
    if let Some(sight) = sights().get(&key, rev) {
        return Ok(sight);
    }
    let sight = page_sight_now(record, page, member).await?;
    // Kept under the revision read before it was worked out: a change
    // landing meanwhile leaves it older than the record, so never served.
    sights().put(key, rev, sight.clone());
    Ok(sight)
}

/// Pages' sights, by page, its sidebar and the member, each with the
/// record's revision it was worked out at.
struct Sights {
    held: std::sync::Mutex<HashMap<SightKey, (pill_proto::Revision, Sight)>>,
}

/// A page, the sidebar it sits on, and the member viewing it.
type SightKey = (pill_proto::SidebarPageId, Option<ProjectId>, MemberId);

/// The most sights kept: past it, all are let go.
const SIGHTS_MOST: usize = 256;

impl Sights {
    fn get(&self, key: &SightKey, rev: pill_proto::Revision) -> Option<Sight> {
        let held = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        held.get(key).filter(|(at, _)| *at == rev).map(|(_, sight)| sight.clone())
    }

    fn put(&self, key: SightKey, rev: pill_proto::Revision, sight: Sight) {
        let mut held = self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        held.retain(|_, (at, _)| *at == rev);
        if held.len() >= SIGHTS_MOST {
            held.clear();
        }
        held.insert(key, (rev, sight));
    }
}

fn sights() -> &'static Sights {
    static SIGHTS: OnceLock<Sights> = OnceLock::new();
    SIGHTS.get_or_init(|| Sights { held: std::sync::Mutex::default() })
}

/// [`page_sight`], worked out now.
async fn page_sight_now(record: &Record, page: &SidebarPage, member: MemberId) -> Result<Sight, String> {
    let scope: ThreadId = format!("thr_{}", &page.id.as_str()["spg_".len()..]).parse().map_err(|err| format!("{err:?}"))?;
    let row: Thread = serde_json::from_value(json!({
        "id": scope,
        "project": page.project,
        "state": "asleep",
        "origin": { "kind": "hub", "why": "a sidebar page's bridge" },
        "rev": 0,
        "created_rev": 0,
    }))
    .map_err(|err| err.to_string())?;
    record
        .read(move |store| {
            let rows = Rows::read(store)?;
            let machines = crate::targets::machines_covered(store, &row)?;
            let mut sight = sight_from(&rows, row, Some(member));
            sight.machines = machines;
            let held = store.assistant_held_from_work()?;
            sight.threads.retain(|thread| !held.contains(thread));
            sight.held = held;
            sight.reads_assistant = false;
            Ok(sight)
        })
        .await
        .map_err(|err| err.to_string())
}

/// Whether the scope sees a project: a project Page its own alone, a Home
/// Page each one Home's work sees.
fn sees_project(page: &SidebarPage, sight: &Sight, project: &ProjectId) -> bool {
    match &page.project {
        Some(own) => own == project && sight.projects.contains(project),
        None => sight.projects.contains(project),
    }
}

/// Whether the scope sees a sidebar: a project's, or Home's (`None`).
fn sees_sidebar(page: &SidebarPage, sight: &Sight, project: Option<&ProjectId>) -> bool {
    match project {
        Some(project) => sees_project(page, sight, project),
        None => page.project.is_none(),
    }
}

/// `args[key]` as an id, if it names one.
fn id_of<T: std::str::FromStr>(args: &Value, key: &str) -> Option<T> {
    args.get(key).and_then(Value::as_str).and_then(|text| text.parse().ok())
}

/// Holds a command's or a read's arguments to the Page's scope, filling a
/// project Page's own project where it names none.
async fn hold(record: &Record, page: &SidebarPage, sight: &Sight, member: &MemberId, scope: Scope, name: &str, args: &mut Value) -> Result<(), String> {
    match scope {
        Scope::Project => {
            if name == "sidebar_page.list" {
                if let Some(map) = args.as_object_mut() {
                    map.remove("all");
                }
            }
            let named: Option<ProjectId> = id_of(args, "project");
            if args.get("project").is_some_and(|p| !p.is_null()) && named.is_none() {
                return Err("`project` is no project's id".into());
            }
            match (named, &page.project) {
                (Some(project), _) => {
                    if !sees_project(page, sight, &project) {
                        return Err(not_there(RowKind::Project, project.as_str()));
                    }
                }
                (None, Some(own)) => args["project"] = json!(own),
                (None, None) if name == "sidebar_page.list" => args["home"] = json!(true),
                (None, None) => return Err("a Home page names the `project` it reads or writes".into()),
            }
            if name == "sidebar_page.list" && args.get("project").is_some_and(|p| !p.is_null()) {
                args["home"] = json!(false);
            }
            // An item filed under an outcome, or for a thread: each is held too.
            if let Some(outcome) = id_of::<pill_proto::OutcomeId>(args, "outcome") {
                outcome_seen(record, page, sight, &outcome).await?;
            }
            if let Some(thread) = id_of::<ThreadId>(args, "thread") {
                thread_seen(record, page, sight, &thread).await?;
            }
            match name {
                "wiki.write" => pinned_refused(record, args).await?,
                "item.file" => item_file_held(args)?,
                "thread.create" => {
                    thread_create_held(args)?;
                    // What it is about says where it came from.
                    let about = args.get("short_desc").and_then(Value::as_str).map(str::trim).filter(|d| !d.is_empty()).map(str::to_owned);
                    args["short_desc"] = json!(match about {
                        Some(about) => pill_proto::sidebar_page_cut(&format!("Started via view \"{}\": {about}", page.title), 180),
                        None => format!("Started via view \"{}\"", page.title),
                    });
                    for outcome in args.get("outcomes").and_then(Value::as_array).into_iter().flatten() {
                        let Some(outcome) = outcome.as_str().and_then(|o| o.parse::<pill_proto::OutcomeId>().ok()) else {
                            return Err("`outcomes` are outcomes' ids".into());
                        };
                        outcome_seen(record, page, sight, &outcome).await?;
                    }
                }
                "discussion.create" => {
                    if given(args, "from_thread") || given(args, "mentions") {
                        return Err("a page starts a discussion from itself, tagging no role or model: leave out `from_thread` and `mentions`".into());
                    }
                    page_says(page, args, "first_message")?;
                }
                _ => {}
            }
            Ok(())
        }
        Scope::Item => {
            let Some(item) = id_of::<pill_proto::ItemId>(args, "item") else {
                return Err("name the `item`".into());
            };
            let id = item.clone();
            let found = record.read(move |store| store.find::<Item>(id.as_str())).await.map_err(|err| err.to_string())?;
            let Some(row) = found.filter(|row| row.project.as_ref().is_some_and(|project| sees_project(page, sight, project))) else {
                return Err(not_there(RowKind::Item, item.as_str()));
            };
            // Closing or reopening an item another's run holds is that
            // run's (or its Hive's) to do, never a Page's by the member's
            // hand: only an item no thread claims and no agent holds.
            if matches!(name, "item.close" | "item.reopen") && (row.claim.is_some() || matches!(row.holder, pill_proto::Holder::Agent { .. })) {
                return Err(format!("a page does not {} an item an agent holds or a thread claims: `{item}` is theirs to {}", if name == "item.close" { "close" } else { "reopen" }, if name == "item.close" { "close" } else { "reopen" }));
            }
            // Nor one anyone else holds: the member viewing the page
            // closes or reopens their own, or one nobody holds; never one
            // another member, someone outside, a system or a time holds.
            let theirs = match &row.holder {
                pill_proto::Holder::None => false,
                pill_proto::Holder::Member { member: holder } => holder != member,
                _ => true,
            };
            if matches!(name, "item.close" | "item.reopen") && theirs {
                return Err(format!("a page does not {} an item another member, someone outside, a system or a time holds: `{item}` is theirs", if name == "item.close" { "close" } else { "reopen" }));
            }
            // A close proved by an answer names an ask, and one by an event
            // or a check may name a thing: rows no wall was checked for. A
            // page closes by hand (`manual`), or by a check or event of no
            // thing.
            if name == "item.close" {
                let proof = args.get("proof");
                if proof.and_then(|p| p.get("ask")).is_some_and(|ask| !ask.is_null()) || proof.and_then(|p| p.get("kind")).and_then(Value::as_str) == Some("answer") {
                    return Err("a page closes an item without `proof.ask`: an answer closes it on its own, or an agent does".into());
                }
                if proof.and_then(|p| p.get("thing")).is_some_and(|thing| !thing.is_null()) {
                    return Err("a page closes an item without a `proof.thing`: close it by hand (`manual`)".into());
                }
            }
            // Where it is moved to is held alike.
            if let Some(project) = id_of::<ProjectId>(args, "project") {
                if !sees_project(page, sight, &project) {
                    return Err(not_there(RowKind::Project, project.as_str()));
                }
            }
            if let Some(outcome) = id_of::<pill_proto::OutcomeId>(args, "outcome") {
                outcome_seen(record, page, sight, &outcome).await?;
            }
            Ok(())
        }
        Scope::Thread => {
            let Some(thread) = id_of::<ThreadId>(args, "thread") else {
                return Err("name the `thread`".into());
            };
            thread_seen(record, page, sight, &thread).await?;
            if name == "thread.send" {
                page_says(page, args, "text")?;
            }
            Ok(())
        }
        Scope::Outcome => {
            let Some(outcome) = id_of::<pill_proto::OutcomeId>(args, "outcome") else {
                return Err("name the `outcome`".into());
            };
            outcome_seen(record, page, sight, &outcome).await
        }
        Scope::OwnPage => {
            // A dataset a Page pushes is sent whole, never named by a hash
            // the hub would look up for it: no Page learns which blobs any
            // page keeps.
            if name == "sidebar_page.dataset_put" && ["data_sha256", "data_bytes"].iter().any(|key| given(args, key)) {
                return Err("a page sends its dataset's `data` itself: `data_sha256` and `data_bytes` are the hub's to fill".into());
            }
            match id_of::<pill_proto::SidebarPageId>(args, "page") {
                Some(named) if named == page.id => Ok(()),
                Some(named) => Err(not_there(RowKind::SidebarPage, named.as_str())),
                None => {
                    args["page"] = json!(page.id);
                    Ok(())
                }
            }
        }
        Scope::Page => {
            let Some(named) = id_of::<pill_proto::SidebarPageId>(args, "page") else {
                return Err("name the `page`".into());
            };
            let id = named.clone();
            let found = record.read(move |store| store.find::<SidebarPage>(id.as_str())).await.map_err(|err| err.to_string())?;
            // A pin (a deliverable or a wiki doc) is the member's to open,
            // never a View's to read: to a View it is not there, whoever's
            // sidebar it is on.
            if !found.is_some_and(|other| !other.is_pin() && sees_sidebar(page, sight, other.project.as_ref())) {
                return Err(not_there(RowKind::SidebarPage, named.as_str()));
            }
            Ok(())
        }
        Scope::Ask => {
            ask_raise_held(page, member, args)?;
            if args.get("item").is_some_and(|v| !v.is_null()) {
                let Some(item) = id_of::<pill_proto::ItemId>(args, "item") else {
                    return Err("`item` is no item's id".into());
                };
                item_seen(record, page, sight, &item).await?;
            }
            Ok(())
        }
        // Read under the scope's sight, and of a View's own collections
        // alone: held here, before `reads::read_seen` touches the store.
        Scope::Seen => match name {
            "record.rows" => record_rows_held(args).map(|_| ()),
            _ => Err(format!("a page's bridge does not make `{name}`")),
        },
        Scope::Nodes => Ok(()),
    }
}

/// `ask.raise` from a View: a plain question for the member viewing it
/// alone (`to` that member, filled in when left out). Read as the record
/// will read it, then held: no chosen `id`, no `thread` (whose an ask is
/// says who is told its answers: a View passes one on itself with
/// `thread.send`), no `gate`, never `blocking`, no part `on` a thing, no
/// `attachments`, only the parts [`pill_proto::page_may_ask`] and the
/// blocks [`pill_proto::page_may_show`] allow; and its own words in
/// `context` (flattened from the brief), checked as an agent's are before
/// the line saying which view raised it is put first
/// (`[via view "<Title>" v<n>] `), and checked again with it.
fn ask_raise_held(page: &SidebarPage, member: &MemberId, args: &mut Value) -> Result<(), String> {
    let pill_proto::Command::AskRaise(asked) = crate::tool_args::command("ask.raise", args.clone())? else {
        return Err("`ask.raise` takes an ask".into());
    };
    if asked.id.is_some() {
        return Err("a view raises an ask without an `id`: the record names it".into());
    }
    if asked.thread.is_some() {
        return Err("a view's ask names no `thread`: read the answer in the view and pass it on with `thread.send`".into());
    }
    if asked.has_gate() {
        return Err("a view raises an ask for no `gate`".into());
    }
    if asked.blocking {
        return Err("a view's ask holds up no work: leave out `blocking`".into());
    }
    match &asked.to {
        Some(to) if to != member => return Err("a view asks the member viewing it, never another member: leave out `to`".into()),
        Some(_) => {}
        None => args["to"] = json!(member),
    }
    if !asked.attachments.is_empty() {
        return Err("a view's ask brings no `attachments`: show what it rests on inline, in `blocks`".into());
    }
    for part in &asked.parts {
        if !pill_proto::page_may_ask(&part.spec) {
            return Err(format!("a view asks only a `choice`, `approve`, `text` or `pick`: not a `{}`", part.spec.kind().as_str()));
        }
        if part.on.is_some() {
            return Err("a view's ask is on no thing: leave out each part's `on`".into());
        }
    }
    let options = asked.parts.iter().flat_map(|part| match &part.spec {
        pill_proto::PartSpec::Choice { options, .. } => options.iter().flat_map(|o| o.blocks.iter()).collect::<Vec<_>>(),
        _ => Vec::new(),
    });
    if !asked.blocks.iter().chain(asked.parts.iter().flat_map(|p| p.blocks.iter())).chain(options).all(pill_proto::page_may_show) {
        return Err("a view's ask shows data written inline alone (a quote, chart, table, facts, link or code of no file): never a page, a file, a picture, a diff, a comparison or HTML".into());
    }
    // Its own words first, then where they came from.
    let words = asked.brief.context.trim();
    if words.is_empty() {
        return Err("say in `context`, in plain words, what the view asks and what each answer does".into());
    }
    pill_proto::check_context(words)?;
    let prefixed = format!("[via view \"{}\" v{}] {words}", page.title, page.version);
    if prefixed.chars().count() > pill_proto::BRIEF_CONTEXT_MOST {
        return Err(format!("a view's `context` is at most {} characters with the line saying which view raised it: say it in fewer words", pill_proto::BRIEF_CONTEXT_MOST));
    }
    pill_proto::check_context(&prefixed)?;
    args["context"] = json!(prefixed);
    Ok(())
}

/// An item a View's ask is about: one of a project the scope sees (never
/// one of no project, as [`Scope::Item`]), owed by no thread the scope does
/// not see, nor by one of a project it does not (as an ask's item is held
/// to a thread's sight, `reads::ask_item_seen`); refused as not there else.
async fn item_seen(record: &Record, page: &SidebarPage, sight: &Sight, item: &pill_proto::ItemId) -> Result<(), String> {
    let id = item.clone();
    let found = record
        .read(move |store| {
            let Some(row) = store.find::<Item>(id.as_str())? else { return Ok(None) };
            let owner = match &row.thread {
                Some(owner) => store.find::<Thread>(owner.as_str())?,
                None => None,
            };
            Ok(Some((row, owner)))
        })
        .await
        .map_err(|err| err.to_string())?;
    let seen = found.is_some_and(|(row, owner)| {
        row.project.as_ref().is_some_and(|project| sees_project(page, sight, project)) && owner.is_none_or(|owner| sight.sees_thread(&owner) && owner.project.as_ref().is_none_or(|project| sees_project(page, sight, project)))
    });
    if !seen {
        return Err(not_there(RowKind::Item, item.as_str()));
    }
    Ok(())
}

/// The scope a call is held to, once its arguments are read: a member's
/// own store (`scope` other than the View's shared `page`) is read by that
/// View alone ([`Scope::OwnPage`]), never another View's, in the same
/// project or across a wall. Its writes are held to it already.
fn own_store_scope(name: &str, args: &Value, scope: Scope) -> Scope {
    let shared = matches!(args.get("scope"), None | Some(Value::Null)) || args.get("scope").and_then(Value::as_str) == Some("page");
    if name == "sidebar_page.store_get" && !shared {
        Scope::OwnPage
    } else {
        scope
    }
}

/// Whether an argument is given: present, and neither null nor empty.
fn given(args: &Value, key: &str) -> bool {
    match args.get(key) {
        None | Some(Value::Null) => false,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(list)) => !list.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        Some(_) => true,
    }
}

/// `wiki.write` to a pinned wiki page: an agreed decision or constraint,
/// which a thread's write is asked of the member for. A Page cannot ask, so
/// it writes none (`rules` included).
async fn pinned_refused(record: &Record, args: &Value) -> Result<(), String> {
    // A Page is a project's: it writes no contact's wiki.
    if args.get("contact").is_some_and(|contact| !contact.is_null()) {
        return Err("a page writes its project's wiki alone, never a contact's".into());
    }
    // The rules page is refused whether or not it is there yet: a page
    // that wrote it first would make the rules it is later held to.
    if args.get("slug").and_then(Value::as_str).is_some_and(pill_proto::wiki_is_rules) {
        return Err("a page does not write the project's rules: they are the member's, changed by them or asked of them by an agent".into());
    }
    let (Some(project), Some(slug)) = (id_of::<ProjectId>(args, "project"), args.get("slug").and_then(Value::as_str).map(|slug| slug.trim().to_owned())) else {
        return Ok(());
    };
    let found = record.read(move |store| store.wiki_page_by_slug(&project, &slug)).await.map_err(|err| err.to_string())?;
    if found.is_some_and(|wiki| wiki.pinned) {
        return Err("a page does not write a pinned wiki page: it is an agreed decision, changed by the member or asked of them by an agent".into());
    }
    Ok(())
}

/// A thread a Page starts is started plainly: its project, title, role,
/// outcomes and what it is about. Where it comes from, its parent, an id, a
/// model (or its speed), a place, its folders or a claim would each be passed off as
/// someone else's choice, or name a row no wall was checked for.
fn thread_create_held(args: &Value) -> Result<(), String> {
    for key in ["id", "origin", "parent", "claim_item", "ask", "place", "model", "harness", "source", "effort", "speed", "target", "folder", "paths", "anywhere", "role", "focus_paths"] {
        if given(args, key) && args.get(key) != Some(&Value::Bool(false)) {
            return Err(format!("a page starts a thread without `{key}`: a `project`, `title`, `outcomes` and `short_desc` alone"));
        }
    }
    Ok(())
}

/// The words a Page sends a thread, marked as the Page's, so the agent
/// reading them never takes them for the member's ("via page"). It tags no
/// role or model.
fn page_says(page: &SidebarPage, args: &mut Value, key: &str) -> Result<(), String> {
    if given(args, "mentions") {
        return Err("a page's message tags no role or model: leave out `mentions`".into());
    }
    let Some(text) = args.get(key).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) else {
        return Err(format!("say what the page sends, in `{key}`"));
    };
    args[key] = json!(format!("[via view \"{}\" v{}, not the member's words] {text}", page.title, page.version));
    Ok(())
}

/// `item.file` from a Page names no row but its project, outcome and
/// thread (held by [`hold`]): what it waits on, where it came from, who
/// claims it, where it runs, the files it reads, the ask that closes it
/// and a chosen id would each name a row no wall was checked for.
fn item_file_held(args: &Value) -> Result<(), String> {
    for key in ["id", "waits_on", "source", "claim", "place", "paths"] {
        if given(args, key) {
            return Err(format!("a page files an item without `{key}`: file it plainly and let an agent set the rest"));
        }
    }
    if args.get("closes_on").and_then(|on| on.get("ask")).is_some_and(|ask| !ask.is_null()) {
        return Err("a page files an item without `closes_on.ask`: file it plainly and let an agent set the rest".into());
    }
    Ok(())
}

/// A thread the scope sees: one of its project (or, for a Home Page, one
/// outside projects or of a project it sees), never one held from it or
/// across a wall; refused as not there else.
async fn thread_seen(record: &Record, page: &SidebarPage, sight: &Sight, thread: &ThreadId) -> Result<(), String> {
    let id = thread.clone();
    let found = record.read(move |store| store.find::<Thread>(id.as_str())).await.map_err(|err| err.to_string())?;
    let ours = found.is_some_and(|row| match (&row.project, &page.project) {
        (Some(project), _) => sees_project(page, sight, project),
        (None, own) => own.is_none(),
    });
    if !ours || !sight.sees_thread_id(thread) {
        return Err(not_there(RowKind::Thread, thread.as_str()));
    }
    Ok(())
}

/// An outcome the scope sees, by its project; refused as not there else.
async fn outcome_seen(record: &Record, page: &SidebarPage, sight: &Sight, outcome: &pill_proto::OutcomeId) -> Result<(), String> {
    let id = outcome.clone();
    let found = record.read(move |store| store.find::<Outcome>(id.as_str())).await.map_err(|err| err.to_string())?;
    if !found.is_some_and(|row| sees_project(page, sight, &row.project)) {
        return Err(not_there(RowKind::Outcome, outcome.as_str()));
    }
    Ok(())
}

/// `sidebar_page.call`: one tool call a Page makes, as the member viewing
/// it, held to the Page's scope. Boxed and erased here, at its own
/// signature: a read the bridge makes leads back through `board::read`,
/// and the erased type is what lets that loop be shown `Send`.
pub(crate) fn call<'a, 'b: 'a>(record: &'a Record, with: &'a ReadWith<'b>, actor: &'a Actor, args: Value) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, String>> + Send + 'a>> {
    Box::pin(call_unboxed(record, with, actor, args))
}

/// A list of pages as a View reads it: no pinned deliverable or wiki doc,
/// whoever's sidebar it is on (the member's own pins never reach a View's
/// script).
fn without_pins(mut answer: Value) -> Value {
    if let Some(pages) = answer.get_mut("pages").and_then(Value::as_array_mut) {
        pages.retain(|entry| ["deliverable", "wiki_page"].iter().all(|pin| entry.get(*pin).is_none_or(Value::is_null)));
        let total = pages.len();
        answer["total"] = json!(total);
    }
    answer
}

/// A View's `record.rows` answer, its rows without the fields
/// [`VIEW_UNSAID_FIELDS`] keeps from a View for their collection, nor the
/// `<field>_truncated` a brief row would say of one cut short. Any other
/// collection, and an answer with no `rows`, goes on as it came.
fn without_unsaid_fields(collection: RowCollection, mut answer: Value) -> Value {
    let Some((_, unsaid)) = VIEW_UNSAID_FIELDS.iter().find(|(of, _)| *of == collection) else {
        return answer;
    };
    if let Some(rows) = answer.get_mut("rows").and_then(Value::as_array_mut) {
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            for field in *unsaid {
                row.remove(*field);
                row.remove(&format!("{field}_truncated"));
            }
        }
    }
    answer
}

/// Call only through [`call`].
async fn call_unboxed(record: &Record, with: &ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    if matches!(actor, Actor::Thread { .. }) {
        return Box::pin(call_as_thread(record, with, actor, args)).await;
    }
    let Actor::Member { member } = actor else {
        return Err("a page's bridge calls as the member viewing it, or as a thread that sees it".into());
    };
    let asked: SidebarPageCallArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `sidebar_page.call`: {err}"))?;
    let way = with.way.ok_or("a page's bridge runs on the hub")?;
    let (who, of) = (actor.clone(), asked.page.clone());
    let page = record.read(move |store| Ok(store.sidebar_page_for_call(&who, &of))).await.map_err(|err| err.to_string())?.map_err(|err| err.to_string())?;
    // The version it runs: one the page has had, never past its live one.
    let version = asked.version.unwrap_or(page.version);
    if version == 0 || version > page.version {
        return Err(format!("the page has no version {version}: it is at version {}", page.version));
    }
    let Some((name, is_read)) = resolve(&asked.tool) else {
        return Err(format!("`{}` is no read or command of Pill's", asked.tool));
    };
    let scope = if is_read { read_scope(name) } else { command_scope(name) };
    let Some(scope) = scope else {
        return Err(format!("a page's bridge does not {} `{name}`", if is_read { "make" } else { "send" }));
    };
    let mut inner = if asked.args.is_null() { json!({}) } else { asked.args.clone() };
    if !inner.is_object() {
        return Err("a call's `args` are an object".into());
    }
    let scope = own_store_scope(name, &inner, scope);
    let sight = page_sight(record, &page, member.clone()).await?;
    hold(record, &page, &sight, member, scope, name, &mut inner).await?;
    if is_read {
        // The collection a `record.rows` reads, as `hold` let it through.
        let rows_of = if name == "record.rows" { Some(record_rows_held(&inner)?) } else { None };
        let answer = match scope {
            Scope::Seen => crate::reads::read_seen(record, with, sight, actor, name, inner).await?,
            _ => crate::board::read(record, with, actor, name, inner).await?,
        };
        let answer = match rows_of {
            Some(collection) => without_unsaid_fields(collection, answer),
            None if name == "sidebar_page.list" => without_pins(answer),
            None => answer,
        };
        return Ok(json!({ "tool": name, "read": true, "answer": answer }));
    }
    // The workspace asks the member before commands: a Page sends none.
    let asks = record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| err.to_string())?.map(|w| w.asks_first).unwrap_or_default();
    if matches!(asks, AsksFirst::Commands | AsksFirst::Everything) {
        return Err("this workspace asks the member before commands, and a page cannot ask: its writes are refused".into());
    }
    // Its id names the page and the version: every event the command causes
    // carries it, in the command's own transaction.
    let call = match asked.call.as_deref().map(str::trim).filter(|call| !call.is_empty()) {
        Some(call) if call.contains(':') => return Err("a call's `call` id holds no `:`".into()),
        Some(call) => pill_proto::sidebar_page_cut(call, 64),
        None => way.fresh_ulid(),
    };
    let id = format!("spg:{}:v{version}:{call}", page.id);
    // What a page sends as itself goes as the page ("via page"), never as
    // the member viewing it; the rest goes as the member. Either way from one
    // who showed the hub what the page's viewer did.
    let sender = if pill_proto::SIDEBAR_PAGE_SENDS.contains(&name) { Actor::Page { page: page.id.clone(), member: member.clone() } } else { actor.clone() };
    let applied = Box::pin(way.send_shown(with.shown.clone(), sender, Some(id.clone()), name, inner, Vec::new())).await.map_err(|rejected| crate::tools::refusal(&rejected))?;
    // And noted on the page in words: the hub's own, straight to the record.
    let noted = SidebarPageCallNoted { page: page.id.clone(), version, tool: name.to_owned(), command: id.clone(), member: Some(member.clone()) };
    if let Err(why) = record.hub(format!("spg-note:{}:v{version}:{call}", page.id), pill_proto::Command::HubSidebarPageCalled(noted)).await {
        eprintln!("pill-hub: a call page {} made through its bridge ({name}) was not noted: {why}", page.id);
    }
    // Read by the member viewing the page: an ask it raised, whole.
    let mut answer = crate::tools::whole_command_answer(&applied);
    answer["tool"] = json!(name);
    answer["command"] = json!(id);
    answer["via"] = json!(format!("via page \"{}\" v{version}", page.title));
    Ok(answer)
}

/// `sidebar_page.call` from a thread (a lazy tool since TP-2): the tool a
/// View's bridge carries, made or sent as the thread itself, never as the
/// member and never with the View's sight: the thread may do through a
/// View no more than it may alone (every read held to its own sight, every
/// command to its own authority, a setting asked of the member as its own
/// call would be). Only a View it sees (`sidebar_page_for_call`: never a
/// contact's conversation, never across a sealed wall); only what the
/// bridge carries for a View, and never a member's own store, an ask
/// raised as the View for the member viewing it (the thread raises its own
/// with `ask_raise`), nor what is a tool of its own ([`THREADS_OWN_TOOLS`]). A command is noted on the View, by no member.
async fn call_as_thread(record: &Record, with: &ReadWith<'_>, actor: &Actor, args: Value) -> Result<Value, String> {
    let asked: SidebarPageCallArgs = crate::tool_args::from_args(args).map_err(|err| format!("the arguments of `sidebar_page.call`: {err}"))?;
    let way = with.way.ok_or("a page's bridge runs on the hub")?;
    let (who, of) = (actor.clone(), asked.page.clone());
    let page = record.read(move |store| Ok(store.sidebar_page_for_call(&who, &of))).await.map_err(|err| err.to_string())?.map_err(|err| err.to_string())?;
    let version = asked.version.unwrap_or(page.version);
    if version == 0 || version > page.version {
        return Err(format!("the page has no version {version}: it is at version {}", page.version));
    }
    let Some((name, is_read)) = resolve(&asked.tool) else {
        return Err(format!("`{}` is no read or command of Pill's", asked.tool));
    };
    let scope = if is_read { read_scope(name) } else { command_scope(name) };
    let Some(scope) = scope else {
        return Err(format!("a page's bridge does not {} `{name}`", if is_read { "make" } else { "send" }));
    };
    if !carried_for_a_thread(name) {
        return Err(format!("a thread does not do `{name}` through a View: `{}` is a tool of its own, for the threads that have it", crate::tools::tool_name(name)));
    }
    let inner = if asked.args.is_null() { json!({}) } else { asked.args.clone() };
    if !inner.is_object() {
        return Err("a call's `args` are an object".into());
    }
    match own_store_scope(name, &inner, scope) {
        Scope::OwnPage if name == "sidebar_page.store_get" => return Err("a member's own store of a View is read by that member's View alone".into()),
        Scope::Ask => return Err("a View raises an ask as itself for the member viewing it alone: raise your own with `ask_raise`".into()),
        _ => {}
    }
    if is_read {
        let answer = crate::board::read(record, with, actor, name, inner).await?;
        let answer = if name == "sidebar_page.list" { without_pins(answer) } else { answer };
        return Ok(json!({ "tool": name, "read": true, "answer": answer }));
    }
    let call = match asked.call.as_deref().map(str::trim).filter(|call| !call.is_empty()) {
        Some(call) if call.contains(':') => return Err("a call's `call` id holds no `:`".into()),
        Some(call) => pill_proto::sidebar_page_cut(call, 64),
        None => way.fresh_ulid(),
    };
    // Under the thread's own name (TP-2 A4): a thread's call never takes a
    // member's View call id (`spg:{page}:v{n}:{call}`), which would refuse
    // the member's own as one already used.
    let Actor::Thread { thread } = actor else { return Err("a View is called through as a thread by a thread".into()) };
    let id = format!("spg:{}:v{version}:t:{thread}:{call}", page.id);
    let applied = Box::pin(way.send_shown(with.shown.clone(), actor.clone(), Some(id.clone()), name, inner, Vec::new())).await.map_err(|rejected| crate::tools::refusal(&rejected))?;
    let noted = SidebarPageCallNoted { page: page.id.clone(), version, tool: name.to_owned(), command: id.clone(), member: None };
    if let Err(why) = record.hub(format!("spg-note:{}:v{version}:t:{thread}:{call}", page.id), pill_proto::Command::HubSidebarPageCalled(noted)).await {
        eprintln!("pill-hub: a call a thread made through page {}'s bridge ({name}) was not noted: {why}", page.id);
    }
    let mut answer = crate::tools::command_answer(&applied);
    answer["tool"] = json!(name);
    answer["command"] = json!(id);
    answer["via"] = json!(format!("via page \"{}\" v{version}", page.title));
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command and every read of Pill is classified for Pages: sent
    /// or made (with its scope), or refused by name or group. One added
    /// later fails here until it is one or the other.
    #[test]
    fn every_command_and_read_is_classified_for_pages() {
        let mut unclassified = Vec::new();
        for name in pill_proto::COMMAND_NAMES {
            let allowed = command_scope(name).is_some();
            let blocked = listed(BLOCKED_COMMANDS, name);
            assert!(!(allowed && blocked), "{name} is both sent by pages and refused");
            if !allowed && !blocked {
                unclassified.push(*name);
            }
        }
        let reads: Vec<&str> = pill_proto::read_names().into_iter().chain(pill_proto::reads::PARITY_READS.iter().copied()).collect();
        for name in &reads {
            let allowed = read_scope(name).is_some();
            let blocked = listed(BLOCKED_READS, name);
            assert!(!(allowed && blocked), "{name} is both made by pages and refused");
            if !allowed && !blocked {
                unclassified.push(name);
            }
        }
        assert!(unclassified.is_empty(), "classify these for Sidebar Pages (sidebar_page_bridge.rs): {unclassified:?}");
        // Every name in an allowlist is a real command or read.
        for (name, _) in COMMANDS {
            assert!(pill_proto::COMMAND_NAMES.contains(name), "{name}");
        }
        for (name, _) in READS {
            assert!(reads.contains(name), "{name}");
        }
    }

    /// What a Page may never do, whatever else is classified: answer for
    /// the member, change a setting, reach outside, run code, or manage
    /// Pages themselves.
    #[test]
    fn a_page_never_answers_sets_reaches_out_or_runs_code() {
        for name in [
            "ask.answer", "ask.answer_many", "thread.respond", "page.sign_off", "rule.mark", "rule.add", "role.update", "model.add", "routine.create", "routine.update",
            "project.set_gates", "project.set_compartment", "compartment.update", "reach.set", "thread.allow_paths", "thread.set_vm_network", "project.set_vm_network",
            "workspace.set_folder_access", "node.set_folder_access", "project.set_folder_access",
            "hold.set", "workspace.set_asks_first", "channel.send", "job.start", "mcp_server.update", "skill.create", "connection.make", "account.add", "node.join_token",
            "node.detach_agent_managed", "agent_node.attach", "agent_node.detach",
            "device.pair_link", "token.revoke", "sidebar_page.upsert", "sidebar_page.update_meta", "sidebar_page.delete", "sidebar_page.ready_ack", "sidebar_page.report_error",
            "hub.sidebar_page_called", "attachment.upload", "outcome.propose",
            "outcome.create", "outcome.close", "outcome.move", "outcome.hand_over", "outcome.reorder", "settings.propose",
        ] {
            assert!(pill_proto::COMMAND_NAMES.contains(&name), "{name} is a command");
            assert_eq!(command_scope(name), None, "{name}");
        }
        for name in pill_proto::COMMAND_NAMES {
            if pill_proto::settings::human_only(name) || pill_proto::settings::is_setting(name) || name.starts_with("assistant.") {
                assert_eq!(command_scope(name), None, "{name} is the member's own say");
            }
        }
        for name in ["assistant.contacts.list", "assistant.contact.thread", "attachment.file", "attachment.picture", "recall.ask", "recall.search", "sidebar_page.call", "files.download_link", "files.stream_ticket", "files.upload_ticket", "secrets.list", "hub.status", "agent_node.list", "inbox.history"] {
            assert_eq!(read_scope(name), None, "{name}");
        }
        assert!(listed(BLOCKED_READS, "inbox.history"), "the Inbox's past is refused as a read");
        for name in pill_proto::reads::MEMBER_ONLY_READS.iter().chain(pill_proto::reads::ONCE_MEMBER_ONLY_READS).chain(pill_proto::reads::APP_ONLY_READS).chain(pill_proto::reads::SANDBOX_ONLY_READS) {
            // A page's own datasets, and running its own actions, are the
            // member's as they view it: held to the page alone (`OwnPage`).
            if !matches!(*name, "sidebar_page.dataset_get" | "sidebar_page.action_run") {
                assert_eq!(read_scope(name), None, "{name} is the member's, the app's, a sandbox's or once one of those");
            }
        }
    }

    /// A mounted View's typed data and a project's Kept-in-Pill rows are
    /// never carried by the generic bridge (Foundations F2): refused by
    /// name, read or command, under any spelling a tool gives them.
    #[test]
    fn a_views_generic_bridge_never_reaches_its_typed_data_or_kept_rows() {
        for name in pill_proto::reads::VIEW_CONTRACT_READS.iter().chain([&pill_proto::reads::CONTRACT_STORE_LIST_READ, &pill_proto::reads::CONTRACT_STORE_UPSERT_READ]) {
            assert_eq!(read_scope(name), None, "{name}");
            assert_eq!(command_scope(name), None, "{name}");
            assert!(listed(BLOCKED_READS, name), "{name} is refused as a read");
            assert!(listed(BLOCKED_COMMANDS, name), "{name} is refused as a command");
        }
        // The host's reads are no read a View may name at all: never in the
        // list of reads, so `resolve` finds none.
        for name in pill_proto::reads::VIEW_CONTRACT_READS.iter().chain(pill_proto::reads::VIEW_OFFER_READS) {
            assert_eq!(resolve(name), None, "{name}");
            assert_eq!(resolve(&name.replace('.', "_")), None, "{name}");
        }
        // A View offer is no read a View may make, by name or by group.
        for name in pill_proto::reads::VIEW_OFFER_READS {
            assert_eq!(read_scope(name), None, "{name}");
            assert!(listed(BLOCKED_READS, name), "{name} is refused as a read");
        }
        // The agents' tools are reads a View cannot make.
        let (name, is_read) = resolve("sidebar_page_contract_store_upsert").unwrap();
        assert!(is_read && read_scope(name).is_none());
    }

    /// What a page sends as itself is each one the bridge carries, and the
    /// record's own list of a page's sends is the same list.
    #[test]
    fn what_a_page_sends_as_itself_is_carried_and_nothing_else() {
        for name in pill_proto::SIDEBAR_PAGE_SENDS {
            assert!(command_scope(name).is_some(), "{name} is carried");
            assert!(!pill_proto::settings::human_only(name), "{name}");
        }
        for name in ["wiki.write", "item.close", "sidebar_page.store_set"] {
            assert!(!pill_proto::SIDEBAR_PAGE_SENDS.contains(&name), "{name} goes as the member");
        }
        let held = thread_create_held(&json!({ "project": "prj_01JD0000000000000000000001", "title": "Triage", "outcomes": [], "anywhere": false }));
        assert!(held.is_ok(), "{held:?}");
        for key in ["origin", "parent", "claim_item", "model", "place", "paths", "id"] {
            let why = thread_create_held(&json!({ "title": "Triage", key: "x" })).unwrap_err();
            assert!(why.contains(key), "{key}: {why}");
        }
    }

    /// A page raises an ask as itself (`ask.raise`, S2c) and does nothing
    /// else with asks: every other ask command is refused by name.
    #[test]
    fn a_page_raises_an_ask_and_nothing_else_of_asks() {
        assert_eq!(command_scope("ask.raise"), Some(Scope::Ask));
        assert!(pill_proto::SIDEBAR_PAGE_SENDS.contains(&"ask.raise"), "a page's ask is its own, never the member's");
        let others: Vec<&str> = pill_proto::COMMAND_NAMES.iter().copied().filter(|name| name.starts_with("ask.") && *name != "ask.raise").collect();
        assert_eq!(others.len(), 9, "{others:?}");
        for name in others {
            assert_eq!(command_scope(name), None, "{name}");
            assert!(BLOCKED_COMMANDS.contains(&name), "{name} is refused by name");
        }
    }

    #[test]
    fn an_item_a_page_files_names_no_row_unchecked() {
        assert!(item_file_held(&json!({ "title": "Ship", "waits_on": [], "source": null, "paths": [] })).is_ok());
        for (key, value) in [
            ("waits_on", json!([{ "on": { "kind": "item", "item": "itm_01JD0000000000000000000001" } }])),
            ("source", json!({ "kind": "thread", "thread": "thr_01JD0000000000000000000001" })),
            ("claim", json!({ "lease": 1000 })),
            ("id", json!("itm_01JD0000000000000000000001")),
            ("paths", json!(["~/secrets"])),
            ("closes_on", json!({ "kind": "answer", "ask": "ask_01JD0000000000000000000001" })),
        ] {
            let why = item_file_held(&json!({ "title": "Ship", key: value })).unwrap_err();
            assert!(why.contains(key), "{key}: {why}");
        }
        assert!(item_file_held(&json!({ "title": "Ship", "closes_on": { "kind": "manual" } })).is_ok());
    }

    /// A member's own store is read by its View alone, whatever the read
    /// is otherwise held to; the View's shared store keeps its scope.
    #[test]
    fn a_members_own_store_is_read_by_its_view_alone() {
        assert_eq!(read_scope("sidebar_page.store_get"), Some(Scope::Page));
        assert_eq!(command_scope("sidebar_page.store_set"), Some(Scope::OwnPage));
        for scope in [json!("member"), json!("Member"), json!({ "kind": "member" }), json!(1)] {
            assert_eq!(own_store_scope("sidebar_page.store_get", &json!({ "page": "spg_x", "scope": scope }), Scope::Page), Scope::OwnPage, "{scope}");
        }
        for args in [json!({ "page": "spg_x" }), json!({ "page": "spg_x", "scope": null }), json!({ "page": "spg_x", "scope": "page" })] {
            assert_eq!(own_store_scope("sidebar_page.store_get", &args, Scope::Page), Scope::Page, "{args}");
        }
        assert_eq!(own_store_scope("sidebar_page.dataset_get", &json!({ "scope": "member" }), Scope::Page), Scope::Page);
    }

    #[test]
    fn a_tool_is_found_by_either_name() {
        assert_eq!(resolve("item_close"), Some(("item.close", false)));
        assert_eq!(resolve("board.read"), Some(("board.read", true)));
        assert_eq!(resolve("record_rows"), Some(("record.rows", true)));
        assert_eq!(resolve("nothing_here"), None);
    }

    #[test]
    fn a_views_list_of_pages_keeps_no_pinned_deliverable() {
        let answer = json!({ "pages": [
            { "slug": "board", "deliverable": null },
            { "slug": "salary-letter", "deliverable": "del_01JD0000000000000000000001" },
            { "slug": "notes" },
            { "slug": "wk-rules", "deliverable": null, "wiki_page": "wk_01JD0000000000000000000001" },
            { "slug": "tracker", "wiki_page": null },
        ], "total": 5 });
        let kept = without_pins(answer);
        assert_eq!(kept, json!({ "pages": [{ "slug": "board", "deliverable": null }, { "slug": "notes" }, { "slug": "tracker", "wiki_page": null }], "total": 3 }));
        // An answer with no pages is left as it is.
        assert_eq!(without_pins(json!({ "error": "x" })), json!({ "error": "x" }));
    }

    /// A View's `places` and `members` rows come without what reaches past
    /// the work (a place's node and harness tools, a member's own
    /// preferences), `fields` named or not; every other field and every
    /// other collection's rows go on as they came.
    #[test]
    fn a_views_places_and_members_rows_keep_no_indirect_fields() {
        let places = json!({ "collection": "places", "total": 2, "rows": [
            { "id": "plc_1", "name": "Studio", "node": "nod_1", "mcp_servers": [{ "name": "dia" }], "skills": [{ "name": "ship" }], "reach": { "everywhere": true } },
            { "id": "plc_2", "name": "Cloud" },
        ] });
        assert_eq!(
            without_unsaid_fields(RowCollection::Places, places),
            json!({ "collection": "places", "total": 2, "rows": [{ "id": "plc_1", "name": "Studio", "reach": { "everywhere": true } }, { "id": "plc_2", "name": "Cloud" }] })
        );
        let members = json!({ "collection": "members", "rows": [{ "id": "mem_1", "name": "Ana", "role": "owner", "notification_prefs": { "push": false }, "ui_prefs": { "starred_models": ["m"] }, "whats_new_seen": "1.2.0" }] });
        assert_eq!(without_unsaid_fields(RowCollection::Members, members), json!({ "collection": "members", "rows": [{ "id": "mem_1", "name": "Ana", "role": "owner" }] }));
        // A thread's machine and the folders it may read there go; its
        // place, title and anything else of it stay.
        let threads = json!({ "collection": "threads", "rows": [{ "id": "thr_1", "title": "Ships", "place": "plc_1", "node": "nod_1", "node_paths": [{ "node": "nod_1", "path": "/srv/notes" }], "target": "node:nod_1", "runs_at": "vm:nod_1", "skills": ["x"] }] });
        assert_eq!(
            without_unsaid_fields(RowCollection::Threads, threads),
            json!({ "collection": "threads", "rows": [{ "id": "thr_1", "title": "Ships", "place": "plc_1", "skills": ["x"] }] })
        );
        // What a brief row says of an unsaid field cut short goes with it.
        let cut = json!({ "rows": [{ "id": "mem_1", "name": "Ana", "whats_new_seen": "1.2.0", "whats_new_seen_truncated": true, "name_truncated": true }] });
        assert_eq!(without_unsaid_fields(RowCollection::Members, cut), json!({ "rows": [{ "id": "mem_1", "name": "Ana", "name_truncated": true }] }));
        // Another collection's rows, even holding a field of the same name,
        // and an answer with no rows, are left as they are.
        let items = json!({ "collection": "items", "rows": [{ "id": "itm_1", "node": "nod_1", "skills": ["x"] }] });
        assert_eq!(without_unsaid_fields(RowCollection::Items, items.clone()), items);
        assert_eq!(without_unsaid_fields(RowCollection::Places, json!({ "error": "x" })), json!({ "error": "x" }));
        // Every field named is one its collection's rows really hold.
        for (collection, fields) in VIEW_UNSAID_FIELDS {
            assert!(ALLOWED_RECORD_COLLECTIONS.contains(collection), "{collection:?} is a View's to read at all");
            let keys = crate::projection::row_entry_keys(*collection).full;
            for field in *fields {
                assert!(keys.iter().any(|key| key == field), "{collection:?} rows hold `{field}`: {keys:?}");
            }
        }
    }

    /// Default-deny for the keys of the rows [`VIEW_UNSAID_FIELDS`] scrubs,
    /// as the commands, reads and collections are: each key of a `places`,
    /// `members` and `threads` row is either shown to a View (listed here)
    /// or kept from it (listed there), never both. A key added to `Place`,
    /// `Member` or `Thread` fails here until someone decides which.
    #[test]
    fn every_key_of_a_scrubbed_collections_rows_is_classified_for_views() {
        use std::collections::BTreeSet;
        const SHOWN: &[(RowCollection, &[&str])] = &[
            (RowCollection::Places, &["id", "provider", "name", "kind", "where", "at_once", "when_full", "state", "keeps_idle", "updates", "region", "reach", "auto_node", "rev", "created_rev"]),
            (RowCollection::Members, &["id", "name", "role", "revoked", "rev", "created_rev"]),
            (
                RowCollection::Threads,
                &[
                    "id", "project", "handle", "hue", "title", "named_by", "ask", "role", "model", "harness", "source", "effort", "speed", "chosen", "follows_assistant", "place", "paths", "state", "account", "origin", "parent", "outcomes", "queued", "sent_with", "context",
                    "pinned", "no_auto_settle", "prompt_cache_ttl", "rank", "snoozed_until", "last_seq", "last_line", "last_at", "holds_work", "holds_work_drains", "session_started_at", "rotation_nudged_at", "rotation_pending", "session_generation", "started_by", "settle_after_at", "pinned_place",
                    "turn", "running_since", "turn_message", "turn_unsaid", "turn_by", "joined_at", "project_setup", "last_member_at", "granted_models", "cut_for", "last_turn", "wait_cancelled_at", "quiet", "peer_questions", "waiting_on", "waits_on_helpers", "helper_wait_mode", "helper_wait_indefinite",
                    "helper_wait_armed", "helper_answers_pending", "helper_answers_pending_directed", "helper_wake_on_blocked", "helper_wait_until", "settlement", "helper_turns_told", "helper_blocks_told", "helper_of_turn", "reply_on", "turn_reply_on", "heard", "sent", "reply_sent",
                    "wrote_to", "integration_choices", "vm_network", "assistant", "handoff", "versions", "forked_from_seq", "folder", "sandbox_status", "lease_wait", "sandbox_provider", "sandbox_image", "turn_in_sandbox", "turn_sandbox_provider", "turn_sandbox_workspace", "turn_in_vm", "turn_off_machines", "turn_placed_in_vm", "turn_node", "turn_routine", "turn_routine_run", "routine_runs",
                    "from_routine_turn", "routine_hold", "directed_by", "let_go_turn", "local_key", "granted_threads", "rev", "created_rev",
                ],
            ),
        ];
        // Every collection scrubbed is classified here, and only those.
        let scrubbed: BTreeSet<String> = VIEW_UNSAID_FIELDS.iter().map(|(c, _)| collection_name(*c)).collect();
        let classified: BTreeSet<String> = SHOWN.iter().map(|(c, _)| collection_name(*c)).collect();
        assert_eq!(scrubbed, classified);
        for (collection, shown) in SHOWN {
            let hidden: &[&str] = VIEW_UNSAID_FIELDS.iter().find(|(c, _)| c == collection).map(|(_, f)| *f).unwrap_or_default();
            let (keys, open) = collection.row_keys();
            assert!(!open, "{collection:?} rows hold no key beyond their type's");
            let keys: BTreeSet<&str> = keys.iter().map(String::as_str).collect();
            let shown: BTreeSet<&str> = shown.iter().copied().collect();
            let hidden: BTreeSet<&str> = hidden.iter().copied().collect();
            let both: Vec<&&str> = shown.intersection(&hidden).collect();
            assert!(both.is_empty(), "{collection:?}: {both:?} both shown and kept from a View");
            let unclassified: Vec<&&str> = keys.iter().filter(|key| !shown.contains(*key) && !hidden.contains(*key)).collect();
            assert!(unclassified.is_empty(), "{collection:?}: classify {unclassified:?} as shown to a View (here) or kept from it (VIEW_UNSAID_FIELDS)");
            let gone: Vec<&&str> = shown.union(&hidden).filter(|key| !keys.contains(*key)).collect();
            assert!(gone.is_empty(), "{collection:?}: {gone:?} are no longer keys of its rows");
        }
    }

    /// Every `RowCollection`, read from what serde says it expects of an
    /// unknown name (each variant, by its name), so none is left out.
    fn every_collection() -> Vec<RowCollection> {
        let said = serde_json::from_value::<RowCollection>(json!("no_such_collection")).unwrap_err().to_string();
        let (_, expected) = said.split_once("expected one of").unwrap_or_else(|| panic!("{said}"));
        let names: Vec<&str> = expected.split('`').skip(1).step_by(2).collect();
        let mut every: Vec<RowCollection> = names.iter().map(|name| serde_json::from_value(json!(name)).unwrap_or_else(|err| panic!("{name}: {err}"))).collect();
        let found = every.len();
        every.dedup();
        assert_eq!(every.len(), found, "{said}");
        every
    }

    /// Whether a View reads a collection, said for each by name with no
    /// wildcard: a `RowCollection` added later fails to build here until
    /// it is classified, here and in one of the two lists.
    fn view_reads(collection: RowCollection) -> bool {
        match collection {
            RowCollection::Projects
            | RowCollection::Outcomes
            | RowCollection::Items
            | RowCollection::Asks
            | RowCollection::Roles
            | RowCollection::Playbooks
            | RowCollection::Rules
            | RowCollection::Routines
            | RowCollection::Places
            | RowCollection::Pages
            | RowCollection::Notices
            | RowCollection::Threads
            | RowCollection::Decisions
            | RowCollection::Members => true,
            RowCollection::Channels
            | RowCollection::Contacts
            | RowCollection::Devices
            | RowCollection::Nodes
            | RowCollection::Models
            | RowCollection::Harnesses
            | RowCollection::Connections
            | RowCollection::Resources
            | RowCollection::Holds
            | RowCollection::Compartments
            | RowCollection::GitAccounts
            | RowCollection::Wakes
            | RowCollection::Skills
            | RowCollection::McpServers
            | RowCollection::IntegrationConnections
            | RowCollection::IntegrationProfiles
            | RowCollection::IntegrationAccess
            | RowCollection::IntegrationThreadGrants
            | RowCollection::IntegrationAccessRequests
            | RowCollection::Workspace
            | RowCollection::Health
            | RowCollection::Sources
            | RowCollection::Plugins
            | RowCollection::ChannelRules
            | RowCollection::PrLinks
            | RowCollection::Jobs
            | RowCollection::Runs
            | RowCollection::QueueEntries
            | RowCollection::SignIns
            | RowCollection::Things
            | RowCollection::ItemThings
            | RowCollection::RuleUses
            | RowCollection::Snippets => false,
        }
    }

    fn collection_name(collection: RowCollection) -> String {
        serde_json::to_value(collection).unwrap().as_str().unwrap().to_owned()
    }

    /// Every `RowCollection` is in exactly one of the two lists, as the
    /// exhaustive match says; neither list names one twice.
    #[test]
    fn every_row_collection_is_classified_for_views() {
        let every = every_collection();
        assert!(every.len() >= 46, "the schema read finds every collection: {every:?}");
        for collection in &every {
            let allowed = ALLOWED_RECORD_COLLECTIONS.contains(collection);
            let blocked = BLOCKED_RECORD_COLLECTIONS.contains(collection);
            assert!(allowed != blocked, "{collection:?} is in {} of the lists: classify it once for Views (sidebar_page_bridge.rs)", if allowed { "both" } else { "neither" });
            assert_eq!(allowed, view_reads(*collection), "{collection:?}: the lists and the match disagree");
        }
        assert_eq!(ALLOWED_RECORD_COLLECTIONS.len() + BLOCKED_RECORD_COLLECTIONS.len(), every.len(), "a list names a collection twice");
        for list in [ALLOWED_RECORD_COLLECTIONS, BLOCKED_RECORD_COLLECTIONS] {
            for (at, collection) in list.iter().enumerate() {
                assert!(!list[..at].contains(collection), "{collection:?} is listed twice");
            }
        }
        assert_eq!(ALLOWED_RECORD_COLLECTIONS.len(), 14);
    }

    /// The allowlist is the one `pill.data` reads (`viewHost.ts`,
    /// `COLLECTIONS`): the same names, in the same order.
    #[test]
    fn the_allowlist_is_the_one_a_views_data_reads() {
        let at = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../client/app/src/views/viewHost.ts");
        let source = std::fs::read_to_string(&at).unwrap_or_else(|err| panic!("{}: {err}", at.display()));
        let line = source.lines().find(|line| line.starts_with("export const COLLECTIONS")).expect("viewHost.ts says its COLLECTIONS");
        // After the `=`: its type (`readonly string[]`) holds brackets too.
        let (_, value) = line.split_once('=').expect("COLLECTIONS is given a value");
        let list = value.split_once('[').and_then(|(_, rest)| rest.split_once(']')).map(|(list, _)| list).expect("COLLECTIONS is a list");
        let theirs: Vec<String> = list.split(',').map(|name| name.trim().trim_matches('"').to_owned()).filter(|name| !name.is_empty()).collect();
        assert_eq!(theirs.len(), 14, "{line}");
        let ours: Vec<String> = ALLOWED_RECORD_COLLECTIONS.iter().map(|c| collection_name(*c)).collect();
        assert_eq!(ours, theirs, "ALLOWED_RECORD_COLLECTIONS and viewHost.ts COLLECTIONS");
    }

    /// A View's `record.rows` of a blocked collection is refused before
    /// anything is read, in the same words whether it is named or inferred
    /// from an `id`, listed or looked up, with `fields` and a `cursor` or
    /// not; so is one malformed, unknown, or of no collection at all.
    #[test]
    fn a_views_record_rows_reads_its_own_collections_alone() {
        use pill_proto::ids::*;
        let refused = record_rows_refused();
        for collection in ALLOWED_RECORD_COLLECTIONS {
            assert!(refused.contains(&format!("`{}`", collection_name(*collection))), "{refused}");
        }
        for collection in BLOCKED_RECORD_COLLECTIONS {
            let name = collection_name(*collection);
            assert!(!refused.contains(&format!("`{name}`")), "{name}: {refused}");
            for args in [
                json!({ "collection": name }),
                json!({ "collection": name, "fields": ["id", "name"], "cursor": "c1", "limit": 5 }),
                json!({ "collection": name, "id": "anything_01JD0000000000000000000001" }),
                json!({ "collection": name, "id": "itm_01JD0000000000000000000001", "fields": ["id"] }),
                json!({ "collection": name, "project": "prj_01JD0000000000000000000001", "view": "full" }),
            ] {
                assert_eq!(record_rows_held(&args), Err(refused.clone()), "{args}");
            }
        }
        // Inferred from an id: each prefix of a blocked collection, those the
        // spec names that are no prefix of any (`ipc_`, `plg_`), and one
        // whose row is read elsewhere (`wk_`), each refused alike.
        let rest = "01JD0000000000000000000001";
        for prefix in [
            IntegrationConnectionId::PREFIX,
            IntegrationProfileId::PREFIX,
            IntegrationGrantId::PREFIX,
            IntegrationRequestId::PREFIX,
            ConnectionId::PREFIX,
            DeviceId::PREFIX,
            NodeId::PREFIX,
            ContactId::PREFIX,
            McpServerId::PREFIX,
            GitAccountId::PREFIX,
            JobId::PREFIX,
            RunId::PREFIX,
            SkillId::PREFIX,
            ResourceId::PREFIX,
            HoldId::PREFIX,
            CompartmentId::PREFIX,
            WakeId::PREFIX,
            PrLinkId::PREFIX,
            ThingId::PREFIX,
            "ipc_",
            "plg_",
            "IPF_",
            WikiPageId::PREFIX,
            BoardPostId::PREFIX,
        ] {
            let id = format!("{prefix}{rest}");
            if let Some(collection) = RowCollection::of_id(&id) {
                assert!(BLOCKED_RECORD_COLLECTIONS.contains(&collection), "{id} infers {collection:?}");
            }
            for args in [json!({ "id": id }), json!({ "id": format!("  {id} "), "fields": ["id", "secret"], "cursor": "c1" }), json!({ "collection": null, "id": id })] {
                let why = record_rows_held(&args).unwrap_err();
                assert_eq!(why, refused, "{args}");
                assert!(!why.contains(rest) && !why.contains("collection_from"), "{why}");
            }
        }
        // Malformed, unknown, or none at all: refused alike.
        for args in [
            json!({}),
            json!({ "fields": ["id"] }),
            json!({ "collection": "Integration_Connections" }),
            json!({ "collection": " connections" }),
            json!({ "collection": "items_closed" }),
            json!({ "collection": "" }),
            json!({ "collection": 7 }),
            json!({ "collection": ["projects", "connections"] }),
            json!({ "collection": { "kind": "projects" } }),
            json!({ "id": "no-prefix" }),
            json!({ "id": 7 }),
            json!({ "item": "itm_01JD0000000000000000000001" }),
            json!({ "thread": "thr_01JD0000000000000000000001" }),
        ] {
            assert_eq!(record_rows_held(&args), Err(refused.clone()), "{args}");
        }
        // A View's own collections: named, or inferred from an id.
        for collection in ALLOWED_RECORD_COLLECTIONS {
            let name = collection_name(*collection);
            assert_eq!(record_rows_held(&json!({ "collection": name, "fields": ["id"], "limit": 3 })), Ok(*collection), "{name}");
        }
        for (prefix, collection) in [
            (ProjectId::PREFIX, RowCollection::Projects),
            (OutcomeId::PREFIX, RowCollection::Outcomes),
            (ItemId::PREFIX, RowCollection::Items),
            (AskId::PREFIX, RowCollection::Asks),
            (PageId::PREFIX, RowCollection::Pages),
            (ThreadId::PREFIX, RowCollection::Threads),
            (DecisionId::PREFIX, RowCollection::Decisions),
            (MemberId::PREFIX, RowCollection::Members),
        ] {
            assert_eq!(record_rows_held(&json!({ "id": format!("{prefix}{rest}") })), Ok(collection), "{prefix}");
        }
        // A collection named wins over an id's prefix, as the read does.
        assert_eq!(record_rows_held(&json!({ "collection": "outcomes", "id": format!("{}{rest}", ConnectionId::PREFIX) })), Ok(RowCollection::Outcomes));
        assert_eq!(record_rows_held(&json!({ "collection": "connections", "id": format!("{}{rest}", OutcomeId::PREFIX) })), Err(refused));
    }
}
