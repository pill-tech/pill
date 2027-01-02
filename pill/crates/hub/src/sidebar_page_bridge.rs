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
//!   place's node and the tools it gives, a member's own preferences, the
//!   machine an item, a role or a project is pinned to; and, deeper in a
//!   row, [`VIEW_UNSAID_NESTED_FIELDS`]) is taken off before the View reads
//!   them, and a machine named inside what it does read
//!   ([`VIEW_MACHINELESS_FIELDS`]) is taken out of it.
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
use pill_proto::{Actor, AsksFirst, Item, MemberId, NodeId, Outcome, ProjectId, Rejected, RowKind, RowRef, SidebarPage, SidebarPageCallArgs, SidebarPageCallNoted, Thread, ThreadId, Workspace, WORKSPACE_KEY};
use serde_json::{json, Map, Value};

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
    /// Files on a machine, or the hub's kept ones: read as the Page itself
    /// ([`Actor::Page`]), never as the member viewing it, under every wall
    /// an agent's read is held to, and only in its project's folders and
    /// those a machine's owner let it read ([`crate::files`],
    /// `sidebar_page.allow_paths`).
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
    // More folders for itself: the record asks the machine's owner.
    ("sidebar_page.allow_paths", Scope::OwnPage),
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
    // A cloud sandbox's screen taken over or handed back: a person's press.
    "integration_session",
    "item.decide_overlap",
    "item.drop",
    "item.hold",
    "item.park",
    "item.release",
    "item.renew",
    "item.resume",
    "item.set_scope",
    "item.stuck",
    "item.update",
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
    // Its own settings are chosen by whoever may change the View, and read
    // by it: never chosen by its own code.
    "sidebar_page.customize",
    "sidebar_page.delete",
    // No command or read of the record's: the hub's own tool, an agent's
    // alone (`crate::sidebar_pages::patch`). Refused by name should it ever
    // be made one.
    "sidebar_page.patch",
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
    "tts",
    "usage",
    // Password-manager sync for the vault (VS-1): its sources, syncs and
    // conflicts are the owner's alone, never a View's.
    "vault",
    "wait",
    "wake",
    "wiki.archive",
    "wiki.asset_upload",
    "wiki.check_watch_paths",
    "wiki.clear_review",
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
    // A cloud sandbox screen's VNC ticket: the owner's app's alone, which
    // drives a machine with it.
    "integration_session",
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
    "tts",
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
/// thread the machine it runs on, the one the hub placed its turn on
/// (`turn_node`), those it may be tried at (`turn_tried`) or whose VM that
/// turn is in (`turn_vm_host`), the folders it was let read there, and where
/// it is pinned to run (`target`, and a contact's `runs_at`: written
/// `node:<nod_…>` or `vm:<nod_…>` for a machine); and where an item's, a
/// role's and a project's threads (and a project's new discussions) are
/// pinned to run. Beside a `place`, any of
/// these would give back each place's node. What a row holds deeper down is
/// [`VIEW_UNSAID_NESTED_FIELDS`]'s, and what stays with its machine taken
/// out [`VIEW_MACHINELESS_FIELDS`]'s.
/// Taken off every row after the read ([`without_unsaid_fields`]), with
/// any `<field>_truncated` a brief row says of them, `fields` named or
/// not; the member's own reads keep them whole, and a thread's own reads
/// and its call through a View keep them as `Seer::see` tells a thread (a
/// member's `notification_prefs` with only the overrides of projects it
/// sees and none of his per-device choices, and no `in_app_read_at`,
/// #27952). Every other key of a View's rows is shown, and a test holds each
/// key of every allowed collection's to one or the other
/// (`every_key_of_a_scrubbed_collections_rows_is_classified_for_views`).
///
/// What this and the two lists below hold back is a machine named in a
/// field of its own, in a gate's key, in an event a routine keeps waiting
/// and in the words the record writes of a change. Free text is read as it
/// was written: an id someone put in a title, a body, a rule's words or a
/// routine's own script is not looked for there. Nor is one in an event's
/// payload that the record appends to such text (a message an event's
/// routine queues, `threads.queued[].text`, or a task it files,
/// `items.body`): the hub, which builds the payload, leaves the machines
/// the event names out of it (`routines::payload_of`).
pub const VIEW_UNSAID_FIELDS: &[(RowCollection, &[&str])] = &[
    (RowCollection::Places, &["node", "mcp_servers", "skills"]),
    (RowCollection::Members, &["notification_prefs", "ui_prefs", "whats_new_seen", "in_app_read_at"]),
    (RowCollection::Threads, &["node", "node_paths", "granted_paths", "target", "runs_at", "turn_vm_host", "turn_node", "turn_tried"]),
    (RowCollection::Items, &["target"]),
    (RowCollection::Roles, &["target"]),
    (RowCollection::Projects, &["target", "discussion_target"]),
];

/// The fields a View's `record.rows` never carries inside a key of an
/// allowed collection's rows whose other fields it reads: each names a
/// machine by its `nod_` id, or may. `[]` is each element of a list. Taken
/// out whole, in place ([`without_unsaid_fields`]), all beside them kept:
///
/// - a project's word on folders for one machine, and the machine a folder
///   sent with its work is on (its `path` stays);
/// - where a routine's threads are pinned to run, the machine its watcher
///   is on, and the payloads of the events it keeps waiting: each is a
///   record event's detail as JSON text, any machine in it included in one
///   kept from before the hub left them out (which event, how many and what
///   set it off stay);
/// - where a file sent with a thread's queued message is kept (`runs_at`,
///   written as a thread's own is; the file's name, kind and size stay),
///   and where its last turn was tried (how it ended, why and when stay);
/// - where the thread whose claim on an item was taken back had its turn
///   tried (`fenced`: which thread and why stay). A routine's run keeps
///   the same (`runs`), a collection no View reads at all
///   ([`BLOCKED_RECORD_COLLECTIONS`]);
/// - in an ask's parts, the machine computer use is asked for on, and the
///   command a setting's yes sends (any command, so any machine in it).
///
/// Said to the agents writing Views beside [`VIEW_UNSAID_FIELDS`]
/// ([`view_unsaid_fields_said`]), so an entry holds no `)`, and held to the
/// rows' own keys by the same test.
pub const VIEW_UNSAID_NESTED_FIELDS: &[(RowCollection, &[&str])] = &[
    (RowCollection::Projects, &["settings.folder_access_machines", "settings.sent.folders[].node"]),
    (RowCollection::Asks, &["parts[].spec.node", "parts[].spec.of.command"]),
    (RowCollection::Routines, &["settings.target", "watch.status.node", "pending.payloads"]),
    (RowCollection::Threads, &["queued[].attachments[].runs_at", "last_turn.tried"]),
    (RowCollection::Items, &["fenced.tried"]),
];

/// The fields a View's `record.rows` does carry, with any machine they name
/// taken out, written as [`VIEW_UNSAID_NESTED_FIELDS`]'s are and said to
/// the agents writing Views beside them. `[kind=change]` is each element of
/// a list whose `spec` is of that kind; what the others say there is free
/// text, read as it was written:
///
/// - an ask's gates, and the gate a standing approval covers: a remote
///   command's is `job.remote:<nod_…>:<where it holds>`, told with
///   [`GATE_MACHINE`] for its machine ([`gate_unnamed`]); any other gate
///   (`outside`, `spends`) as it is;
/// - a routine an ask proposes, scrubbed as a routine's row is, and the
///   words and blocks the record wrote of a change, a machine's id in them
///   said as [`A_MACHINE`];
/// - where a routine's programs are pinned to run: a `runs_on` goes only
///   when it names a machine; one by `place`, by `kind` or the project's
///   default stays.
pub const VIEW_MACHINELESS_FIELDS: &[(RowCollection, &[&str])] = &[
    (RowCollection::Asks, &["gate", "gates[]", "parts[].spec.of.routine", "parts[kind=change].spec.before", "parts[kind=change].spec.after", "parts[kind=change].blocks"]),
    (RowCollection::Rules, &["kind.standing.gate"]),
    (RowCollection::Routines, &["does.runs_on", "when.runs_on", "gate.runs_on"]),
];

/// A collection's name, as `record.rows` takes it (`integration_connections`).
fn row_collection_name(collection: &RowCollection) -> String {
    serde_json::to_value(collection).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// [`ALLOWED_RECORD_COLLECTIONS`] by name, in order: what `pill.data` reads
/// (the publish smoke check's stub refuses any other, as the app does).
pub(crate) fn allowed_record_collection_names() -> Vec<String> {
    ALLOWED_RECORD_COLLECTIONS.iter().map(row_collection_name).collect()
}

/// [`ALLOWED_RECORD_COLLECTIONS`] as the guide and a refusal say them:
/// each name in backticks, in order, comma-separated.
pub(crate) fn allowed_record_collections_said() -> String {
    ALLOWED_RECORD_COLLECTIONS.iter().map(|c| format!("`{}`", row_collection_name(c))).collect::<Vec<_>>().join(", ")
}

/// The fields `list` keeps from a View of a collection's rows; none for a
/// collection it does not name.
fn unsaid_of(list: &[(RowCollection, &'static [&'static str])], collection: RowCollection) -> &'static [&'static str] {
    list.iter().find(|(of, _)| *of == collection).map(|(_, fields)| *fields).unwrap_or_default()
}

/// `fields` in backticks as a clause lists them, the last after `last`
/// (`or`, `and`); none for no fields.
fn fields_said(fields: &[&str], last: &str) -> Option<String> {
    let named: Vec<String> = fields.iter().map(|field| format!("`{field}`")).collect();
    let (end, rest) = named.split_last()?;
    Some(if rest.is_empty() { end.clone() } else { format!("{} {last} {end}", rest.join(", ")) })
}

/// [`VIEW_UNSAID_FIELDS`], [`VIEW_UNSAID_NESTED_FIELDS`] and
/// [`VIEW_MACHINELESS_FIELDS`] as the guide says them, one clause a
/// collection (what its rows come without, its own keys, then those deeper
/// down; then what stays with no machine named in it), in the order of
/// [`ALLOWED_RECORD_COLLECTIONS`], joined by `; `: a ``places`` row comes
/// without ``node``, ``mcp_servers`` or ``skills``.
pub(crate) fn view_unsaid_fields_said() -> String {
    let each: Vec<String> = ALLOWED_RECORD_COLLECTIONS
        .iter()
        .filter_map(|collection| {
            let gone: Vec<&str> = [VIEW_UNSAID_FIELDS, VIEW_UNSAID_NESTED_FIELDS].iter().flat_map(|list| unsaid_of(list, *collection)).copied().collect();
            let gone = fields_said(&gone, "or").map(|fields| format!("comes without {fields}"));
            let machineless = fields_said(unsaid_of(VIEW_MACHINELESS_FIELDS, *collection), "and").map(|fields| format!("names no machine in {fields}"));
            let said: Vec<String> = gone.into_iter().chain(machineless).collect();
            (!said.is_empty()).then(|| format!("a `{}` row {}", row_collection_name(collection), said.join(" and ")))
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

/// A thread of work in a Page's scope, as the reach rules read one: in its
/// project, or outside every project for a Home Page. No row of the
/// record's: under an id no thread has.
pub(crate) fn scope_thread(page: &SidebarPage) -> Result<Thread, String> {
    let scope: ThreadId = format!("thr_{}", &page.id.as_str()["spg_".len()..]).parse().map_err(|err| format!("{err:?}"))?;
    serde_json::from_value(json!({
        "id": scope,
        "project": page.project,
        "state": "asleep",
        "origin": { "kind": "hub", "why": "a sidebar page's bridge" },
        "rev": 0,
        "created_rev": 0,
    }))
    .map_err(|err| err.to_string())
}

/// [`page_sight`], worked out now.
async fn page_sight_now(record: &Record, page: &SidebarPage, member: MemberId) -> Result<Sight, String> {
    let row = scope_thread(page)?;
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
            // page keeps. Nor by a kept file's id or a path: the call goes
            // as the member, whose files a Page never reads so.
            if name == "sidebar_page.dataset_put" && ["data_sha256", "data_bytes"].iter().any(|key| given(args, key)) {
                return Err("a page sends its dataset's `data` itself: `data_sha256` and `data_bytes` are the hub's to fill".into());
            }
            if name == "sidebar_page.dataset_put" && ["path", "attachment"].iter().any(|key| given(args, key)) {
                return Err("a page sends its dataset's `data` itself: `path` and `attachment` are an agent's to name".into());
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
    for key in ["id", "origin", "parent", "claim_item", "ask", "place", "model", "harness", "source", "effort", "speed", "target", "folder", "paths", "anywhere", "role", "focus_paths", "worktree"] {
        // `false` says nothing of any of them but `worktree`, where it is the
        // choice: a thread that edits its folder itself.
        if given(args, key) && (key == "worktree" || args.get(key) != Some(&Value::Bool(false))) {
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
/// and a chosen id would each name a row no wall was checked for. What
/// closes it is held as it is read ([`pill_proto::ClosesOn::said`]), never
/// by its shape: an ask is named by an object or in words alike, and what
/// is not read as either goes no further.
fn item_file_held(args: &Value) -> Result<(), String> {
    for key in ["id", "waits_on", "source", "claim", "place", "paths"] {
        if given(args, key) {
            return Err(format!("a page files an item without `{key}`: file it plainly and let an agent set the rest"));
        }
    }
    let closes_on = args.get("closes_on").map(pill_proto::ClosesOn::said).transpose().map_err(|why| format!("`closes_on`: {why}"))?;
    if matches!(closes_on, Some(pill_proto::ClosesOn::Answer { ask: Some(_) })) {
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
/// `<field>_truncated` a brief row would say of one cut short, nor those
/// [`VIEW_UNSAID_NESTED_FIELDS`] names deeper in them, and with no machine
/// named in those [`VIEW_MACHINELESS_FIELDS`] names. Any other collection,
/// and an answer with no `rows`, goes on as it came.
fn without_unsaid_fields(collection: RowCollection, mut answer: Value) -> Value {
    let unsaid = unsaid_of(VIEW_UNSAID_FIELDS, collection);
    if let Some(rows) = answer.get_mut("rows").and_then(Value::as_array_mut) {
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            for field in unsaid {
                row.remove(*field);
                row.remove(&format!("{field}_truncated"));
            }
            match collection {
                RowCollection::Projects => scrub_project_row(row),
                RowCollection::Routines => scrub_routine_row(row),
                RowCollection::Asks => scrub_ask_row(row),
                RowCollection::Rules => scrub_rule_row(row),
                RowCollection::Threads => scrub_thread_row(row),
                RowCollection::Items => scrub_item_row(row),
                _ => {}
            }
        }
    }
    answer
}

/// The object a row keeps under `key`; none for a row without it (one read
/// by `fields`, or brief) or one that keeps something else there.
fn object_in<'a>(row: &'a mut Map<String, Value>, key: &str) -> Option<&'a mut Map<String, Value>> {
    row.get_mut(key).and_then(Value::as_object_mut)
}

/// A project's row without the machines its settings name
/// ([`VIEW_UNSAID_NESTED_FIELDS`]).
fn scrub_project_row(row: &mut Map<String, Value>) {
    let Some(settings) = object_in(row, "settings") else { return };
    settings.remove("folder_access_machines");
    let folders = object_in(settings, "sent").and_then(|sent| sent.get_mut("folders")).and_then(Value::as_array_mut);
    // A folder on any machine is its bare path: nothing to take off.
    for folder in folders.into_iter().flatten().filter_map(Value::as_object_mut) {
        folder.remove("node");
    }
}

/// A routine without the machines it names ([`VIEW_UNSAID_NESTED_FIELDS`],
/// [`VIEW_MACHINELESS_FIELDS`]): its row, whole or brief (which keeps a
/// short `when` whole), or one an ask proposes. What its own script says is
/// left as it is. The payloads of its waiting events go whole, never with
/// their ids looked for: they are JSON text, where one after an escaped
/// newline (`\nnod_…`) reads as the rest of another word.
fn scrub_routine_row(row: &mut Map<String, Value>) {
    if let Some(settings) = object_in(row, "settings") {
        settings.remove("target");
    }
    for key in ["does", "when", "gate"] {
        let Some(program) = object_in(row, key) else { continue };
        let on_a_machine = program.get("runs_on").and_then(Value::as_object).is_some_and(|on| on.contains_key("node") || on.get("kind").is_some_and(|kind| kind == "node"));
        if on_a_machine {
            program.remove("runs_on");
        }
    }
    if let Some(status) = object_in(row, "watch").and_then(|watch| object_in(watch, "status")) {
        status.remove("node");
    }
    if let Some(pending) = object_in(row, "pending") {
        pending.remove("payloads");
    }
}

/// A thread's row without the machine a file of a queued message is on, nor
/// those its last turn was tried at ([`VIEW_UNSAID_NESTED_FIELDS`]). A brief
/// row holds no `queued`.
fn scrub_thread_row(row: &mut Map<String, Value>) {
    if let Some(last) = object_in(row, "last_turn") {
        last.remove("tried");
    }
    for message in row.get_mut("queued").and_then(Value::as_array_mut).into_iter().flatten() {
        for file in message.get_mut("attachments").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
            file.remove("runs_at");
        }
    }
}

/// An item's row without where the thread its claim was taken back from had
/// its turn tried ([`VIEW_UNSAID_NESTED_FIELDS`]). A brief row holds no
/// `fenced`.
fn scrub_item_row(row: &mut Map<String, Value>) {
    if let Some(fenced) = object_in(row, "fenced") {
        fenced.remove("tried");
    }
}

/// A rule's row without the machine a standing approval for remote commands
/// covers ([`VIEW_MACHINELESS_FIELDS`]). A brief row's `kind` is its tag.
fn scrub_rule_row(row: &mut Map<String, Value>) {
    if let Some(gate) = object_in(row, "kind").and_then(|kind| object_in(kind, "standing")).and_then(|standing| standing.get_mut("gate")) {
        scrub_gate_key(gate);
    }
}

/// An ask's row without the machines its gates and its parts name
/// ([`VIEW_UNSAID_NESTED_FIELDS`], [`VIEW_MACHINELESS_FIELDS`]). A brief
/// row's `parts` is their count.
fn scrub_ask_row(row: &mut Map<String, Value>) {
    if let Some(gate) = row.get_mut("gate") {
        scrub_gate_key(gate);
    }
    row.get_mut("gates").and_then(Value::as_array_mut).into_iter().flatten().for_each(scrub_gate_key);
    for part in row.get_mut("parts").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        let Some(spec) = object_in(part, "spec") else { continue };
        let is = |of: &Map<String, Value>, kind: &str| of.get("kind").is_some_and(|k| k == kind);
        if is(spec, "computer_use") {
            spec.remove("node");
        }
        if !is(spec, "change") {
            continue;
        }
        if let Some(of) = object_in(spec, "of") {
            if is(of, "setting") {
                of.remove("command");
            }
            if is(of, "routine") {
                if let Some(routine) = object_in(of, "routine") {
                    scrub_routine_row(routine);
                }
            }
        }
        // The words the record wrote of the change: where a routine or a
        // role runs is said there as it is kept (`node:<nod_…>`).
        for words in ["before", "after"] {
            if let Some(words) = spec.get_mut(words) {
                machines_unnamed(words);
            }
        }
        if let Some(blocks) = part.get_mut("blocks") {
            machines_unnamed(blocks);
        }
    }
}

/// How the key a remote command is asked and approved under starts, before
/// its machine's id and where it holds (the record's `remote::key`).
pub(crate) const REMOTE_COMMAND_KEY: &str = "job.remote:";

/// What a View reads for the machine in such a key.
const GATE_MACHINE: &str = "machine";

/// A gate's name, where a row keeps one, without the machine it names.
fn scrub_gate_key(gate: &mut Value) {
    if let Value::String(name) = gate {
        *name = gate_unnamed(name);
    }
}

/// `gate` as a View reads it: a remote command's key with [`GATE_MACHINE`]
/// for its machine, whatever is written there, and where it holds as it is;
/// any other gate as it is, but for a machine's id in it
/// ([`machine_ids_unsaid`]).
pub(crate) fn gate_unnamed(gate: &str) -> String {
    match gate.strip_prefix(REMOTE_COMMAND_KEY).and_then(|key| key.split_once(':')) {
        Some((_, holds)) => format!("{REMOTE_COMMAND_KEY}{GATE_MACHINE}:{}", machine_ids_unsaid(holds)),
        None => machine_ids_unsaid(gate),
    }
}

/// How a machine's id reads to a View in words the record wrote, and to a
/// routine in what it is given of an event (`routines::payload_of`).
pub(crate) const A_MACHINE: &str = "a machine";

/// Every string in `value` with each machine's id in it said as
/// [`A_MACHINE`].
fn machines_unnamed(value: &mut Value) {
    match value {
        Value::String(text) if text.contains(NodeId::PREFIX) => *text = machine_ids_unsaid(text),
        Value::Array(items) => items.iter_mut().for_each(machines_unnamed),
        Value::Object(fields) => fields.values_mut().for_each(machines_unnamed),
        _ => {}
    }
}

/// `text` with each `nod_` id in it said as [`A_MACHINE`]: whole, or cut
/// short as long words are, down to eight characters after the prefix. One
/// that goes on from a letter, a digit or a `_` (`foo_nod_…`) is another
/// word, and stays.
pub(crate) fn machine_ids_unsaid(text: &str) -> String {
    /// The fewest characters after the prefix still read as an id.
    const CUT_ID: usize = 8;
    let mut told = String::with_capacity(text.len());
    let mut told_to = 0;
    for (at, prefix) in text.match_indices(NodeId::PREFIX) {
        let goes_on = text[..at].ends_with(|before: char| before.is_ascii_alphanumeric() || before == '_');
        let id = at + prefix.len();
        let length = text[id..].bytes().take_while(u8::is_ascii_alphanumeric).count();
        if at < told_to || goes_on || length < CUT_ID {
            continue;
        }
        told.push_str(&text[told_to..at]);
        told.push_str(A_MACHINE);
        told_to = id + length;
    }
    told.push_str(&text[told_to..]);
    told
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
            // Files as the Page itself: what the member may read on his
            // machines is not what a script an agent wrote may.
            Scope::Nodes => crate::board::read(record, with, &Actor::Page { page: page.id.clone(), member: member.clone() }, name, inner).await?,
            _ => crate::board::read(record, with, actor, name, inner).await?,
        };
        let answer = match rows_of {
            Some(collection) => without_unsaid_fields(collection, answer),
            None if name == "sidebar_page.list" => without_pins(answer),
            None => answer,
        };
        return Ok(json!({ "tool": name, "read": true, "answer": answer }));
    }
    // The workspace asks the member before commands: a Page sends none, an
    // ask of its own (`ask.raise`, `sidebar_page.allow_paths`) no more than
    // a write: where every command is asked about first, a script raises
    // nothing at him by itself. The record holds it so too
    // (`reduce::sidebar_page::page_may`); a thread may still ask for a
    // View's folders there.
    let asks = record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.map_err(|err| err.to_string())?.map(|w| w.asks_first).unwrap_or_default();
    if matches!(asks, AsksFirst::Commands | AsksFirst::Everything) {
        return Err("this workspace asks the member before commands, and a page cannot ask: its writes are refused".into());
    }
    // A View names a machine by its name or its place, never its id, which
    // it is not told: found among those its work reaches alone.
    if name == "sidebar_page.allow_paths" {
        let files = way.files.get().ok_or("this hub reads no files yet")?;
        let machine = files.view_machine(record, &page.id, member, &with.machines(record, actor).await?, inner.get("node").and_then(Value::as_str), id_of(&inner, "place").as_ref()).await?;
        inner["node"] = json!(machine);
        if let Some(sent) = inner.as_object_mut() {
            sent.remove("place");
        }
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
    let mut answer = match &applied.output {
        // The View is told which ask to wait on, not the machine it names.
        pill_proto::Output::Raised { ask } if name == "sidebar_page.allow_paths" => json!({ "ask": ask.id, "state": "asked" }),
        // Read by the member viewing the page: any other ask it raised, whole.
        _ => crate::tools::whole_command_answer(&applied),
    };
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
            // The one setting a View sends, which the record only ever turns
            // into an ask to the machine's owner, never applies
            // (`reduce::sidebar_page::allow_paths`): sent as the page.
            if *name == "sidebar_page.allow_paths" {
                assert!(command_scope(name) == Some(Scope::OwnPage) && pill_proto::SIDEBAR_PAGE_SENDS.contains(name), "{name}: as the page, for itself");
                continue;
            }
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
        for said in [true, false] {
            let why = thread_create_held(&json!({ "title": "Triage", "worktree": said })).unwrap_err();
            assert!(why.contains("`worktree`"), "{said}: {why}");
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

    /// A View reads what was chosen for it and never chooses: refused by
    /// name, by either name a View may write it, in neither list of what a
    /// View sends, and carried for no thread.
    #[test]
    fn a_page_never_changes_its_own_settings() {
        const NAME: &str = "sidebar_page.customize";
        assert!(BLOCKED_COMMANDS.contains(&NAME), "refused by name");
        assert_eq!(command_scope(NAME), None);
        assert!(!pill_proto::SIDEBAR_PAGE_SENDS.contains(&NAME));
        for said in [NAME, "sidebar_page_customize"] {
            assert_eq!(resolve(said), Some((NAME, false)), "{said}");
        }
        assert!(!carried_for_a_thread(NAME));
    }

    /// A View never edits a page, its own or another: the tool that does is
    /// none a View's bridge finds, by either name, for a member's View or a
    /// thread's call through one.
    #[test]
    fn a_page_never_patches_a_page() {
        const NAME: &str = "sidebar_page.patch";
        assert_eq!(crate::sidebar_pages::PATCH_TOOL, NAME.replace('.', "_"));
        for said in [NAME, crate::sidebar_pages::PATCH_TOOL] {
            assert_eq!(resolve(said), None, "{said}");
            assert_eq!((command_scope(said), read_scope(said)), (None, None), "{said}");
            assert!(!pill_proto::SIDEBAR_PAGE_SENDS.contains(&said) && !carried_for_a_thread(said), "{said}");
        }
        assert!(BLOCKED_COMMANDS.contains(&NAME), "refused by name too");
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
            // In words too, padded or not, and what reads as nothing.
            ("closes_on", json!("ask_01JD0000000000000000000001")),
            ("closes_on", json!(" \n\task_01JD0000000000000000000001  ")),
            ("closes_on", json!("ask_nope")),
            ("closes_on", json!("{\"kind\":\"answer\",\"ask\":\"ask_01JD0000000000000000000001\"}")),
            ("closes_on", json!(["ask_01JD0000000000000000000001"])),
        ] {
            let why = item_file_held(&json!({ "title": "Ship", key: value })).unwrap_err();
            assert!(why.contains(key), "{key}: {why}");
        }
        // What names no row is filed: by hand, any ask raised on the item
        // itself, an event or a check, as an object or in words.
        for value in [
            json!(null),
            json!({ "kind": "manual" }),
            json!({ "kind": "answer" }),
            json!({ "kind": "answer", "ask": null }),
            json!("manual"),
            json!("answer"),
            json!("event:deploy.done"),
            json!("check:ci"),
        ] {
            let held = item_file_held(&json!({ "title": "Ship", "closes_on": value }));
            assert!(held.is_ok(), "{value}: {held:?}");
        }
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
            without_unsaid_fields(RowCollection::Places, places.clone()),
            json!({ "collection": "places", "total": 2, "rows": [{ "id": "plc_1", "name": "Studio", "reach": { "everywhere": true } }, { "id": "plc_2", "name": "Cloud" }] })
        );
        let members = json!({ "collection": "members", "rows": [{ "id": "mem_1", "name": "Ana", "role": "owner", "notification_prefs": { "push": false }, "ui_prefs": { "starred_models": ["m"] }, "whats_new_seen": "1.2.0", "in_app_read_at": 5 }] });
        assert_eq!(without_unsaid_fields(RowCollection::Members, members.clone()), json!({ "collection": "members", "rows": [{ "id": "mem_1", "name": "Ana", "role": "owner" }] }));
        // A thread's machine, the one its turn was placed on and the
        // folders it may read there go, with what a brief row says of one
        // cut short; its place, title and anything else of it stay.
        let threads = json!({ "collection": "threads", "rows": [{ "id": "thr_1", "title": "Ships", "place": "plc_1", "node": "nod_1", "node_paths": [{ "node": "nod_1", "path": "/srv/notes" }], "granted_paths": ["/srv/notes"], "granted_paths_truncated": true, "target": "node:nod_1", "runs_at": "vm:nod_1", "turn_vm_host": { "on": "nod_1" }, "turn_node": "nod_1", "turn_node_truncated": true, "turn_tried": ["node:nod_1"], "skills": ["x"] }] });
        assert_eq!(
            without_unsaid_fields(RowCollection::Threads, threads.clone()),
            json!({ "collection": "threads", "rows": [{ "id": "thr_1", "title": "Ships", "place": "plc_1", "skills": ["x"] }] })
        );
        // What a brief row says of an unsaid field cut short goes with it.
        let cut = json!({ "rows": [{ "id": "mem_1", "name": "Ana", "whats_new_seen": "1.2.0", "whats_new_seen_truncated": true, "name_truncated": true }] });
        assert_eq!(without_unsaid_fields(RowCollection::Members, cut), json!({ "rows": [{ "id": "mem_1", "name": "Ana", "name_truncated": true }] }));
        // Where an item's, a role's and a project's threads are pinned to
        // run goes, cut short or not; its place and the rest stay.
        for collection in [RowCollection::Items, RowCollection::Roles, RowCollection::Projects] {
            let row = json!({ "rows": [{ "id": "row_1", "place": "plc_1", "target": "node:nod_1", "target_truncated": true, "rank": "a" }] });
            assert_eq!(without_unsaid_fields(collection, row), json!({ "rows": [{ "id": "row_1", "place": "plc_1", "rank": "a" }] }), "{collection:?}");
        }
        let project = json!({ "rows": [{ "id": "prj_1", "name": "Launch", "target": "node:nod_1", "discussion_target": "vm:nod_1", "discussion_target_truncated": true }] });
        assert_eq!(without_unsaid_fields(RowCollection::Projects, project), json!({ "rows": [{ "id": "prj_1", "name": "Launch" }] }));
        // Another collection's rows, even holding fields of the same names,
        // and an answer with no rows, are left as they are.
        let outcomes = json!({ "collection": "outcomes", "rows": [{ "id": "out_1", "node": "nod_1", "target": "node:nod_1", "skills": ["x"], "settings": { "target": "node:nod_1" }, "parts": [{ "spec": { "kind": "computer_use", "node": "nod_1" } }] }] });
        assert_eq!(without_unsaid_fields(RowCollection::Outcomes, outcomes.clone()), outcomes);
        assert_eq!(without_unsaid_fields(RowCollection::Places, json!({ "error": "x" })), json!({ "error": "x" }));
        assert_eq!(without_unsaid_fields(RowCollection::Asks, json!({ "error": "x" })), json!({ "error": "x" }));
        // The rows above hold every field kept from their collection's, so
        // none could leave the list unseen.
        for (collection, row) in [(RowCollection::Places, &places["rows"][0]), (RowCollection::Members, &members["rows"][0]), (RowCollection::Threads, &threads["rows"][0])] {
            for field in unsaid_of(VIEW_UNSAID_FIELDS, collection) {
                assert!(row.get(*field).is_some(), "{collection:?} `{field}` is held to a row here: {row}");
            }
        }
        // Every field named is one its collection's rows really hold.
        for (collection, fields) in VIEW_UNSAID_FIELDS {
            assert!(ALLOWED_RECORD_COLLECTIONS.contains(collection), "{collection:?} is a View's to read at all");
            let keys = crate::projection::row_entry_keys(*collection).full;
            for field in *fields {
                assert!(keys.iter().any(|key| key == field), "{collection:?} rows hold `{field}`: {keys:?}");
            }
        }
    }

    /// The values at a [`VIEW_UNSAID_NESTED_FIELDS`] or
    /// [`VIEW_MACHINELESS_FIELDS`] path of a row
    /// (`settings.sent.folders[].node`, `parts[kind=change].blocks`): none
    /// where the row holds none.
    fn at_path<'a>(row: &'a Value, path: &str) -> Vec<&'a Value> {
        path.split('.').fold(vec![row], |at, step| match step.strip_suffix(']').and_then(|step| step.split_once('[')) {
            Some((list, which)) => {
                let kind = which.strip_prefix("kind=");
                assert!(which.is_empty() || kind.is_some(), "`{path}` picks by `kind` alone");
                at.into_iter().filter_map(|v| v.get(list)?.as_array()).flatten().filter(|one| kind.is_none_or(|kind| one["spec"]["kind"] == kind)).collect()
            }
            None => at.into_iter().filter_map(|v| v.get(step)).collect(),
        })
    }

    /// Deeper in a View's `projects`, `routines`, `asks`, `rules`, `threads`
    /// and `items` rows
    /// ([`VIEW_UNSAID_NESTED_FIELDS`], [`VIEW_MACHINELESS_FIELDS`]): every
    /// machine they name goes, and all beside it stays.
    #[test]
    fn a_views_rows_keep_no_machine_deeper_in_them() {
        const NODE: &str = "nod_01JD0000000000000000000001";
        let on_node = json!({ "kind": "node", "node": NODE });
        let pinned = format!("node:{NODE}");
        let one = |collection: RowCollection, row: &Value| without_unsaid_fields(collection, json!({ "rows": [row] }))["rows"][0].clone();

        let project = json!({ "id": "prj_1", "settings": {
            "folder_access": "fine_grained",
            "folder_access_machines": [{ "node": NODE, "mode": "all_folders" }],
            "sent": { "folders": ["~/Books", { "path": "/srv/books", "node": NODE }], "credentials": ["DEPLOY_KEY"] },
            "repos": [{ "repo": "acme/launch" }],
            "task_places": [{ "place": "plc_1", "on": true }],
        } });
        assert_eq!(
            one(RowCollection::Projects, &project),
            json!({ "id": "prj_1", "settings": {
                "folder_access": "fine_grained",
                "sent": { "folders": ["~/Books", { "path": "/srv/books" }], "credentials": ["DEPLOY_KEY"] },
                "repos": [{ "repo": "acme/launch" }],
                "task_places": [{ "place": "plc_1", "on": true }],
            } })
        );

        let script = json!({ "kind": "argv", "program": "tail" });
        // Two events that wait for its next run, each as the hub writes it:
        // its detail's machine by itself, and in words after a newline.
        let payloads = [
            json!({ "event": "thread.turn_running", "seq": 7, "detail": { "node": NODE } }).to_string(),
            json!({ "event": "thread.target_set", "seq": 8, "detail": { "note": format!("Moved to\n{NODE}") } }).to_string(),
        ];
        assert!(payloads[1].contains(&format!("\\n{NODE}")) && machine_ids_unsaid(&payloads[1]).contains(NODE), "why they go whole: {}", payloads[1]);
        let routine = json!({
            "id": "rtn_1",
            "settings": { "ends": { "kind": "never" }, "place": "plc_1", "target": pinned, "limits": { "per_day": 4 } },
            "does": { "kind": "script", "script": script, "runs_on": on_node },
            "when": { "kind": "watch", "script": script, "runs_on": on_node, "coalesce": true },
            "gate": { "script": script, "runs_on": on_node },
            "watch": { "status": { "state": "running", "node": NODE, "started_at": 5 }, "consecutive_failures": 1, "updated_at": 6 },
            "pending": { "event": "thread.target_set", "payloads": payloads, "truncated": true, "coalesced": 1, "dropped": 2, "cause": 8 },
        });
        let routine_told = json!({
            "id": "rtn_1",
            "settings": { "ends": { "kind": "never" }, "place": "plc_1", "limits": { "per_day": 4 } },
            "does": { "kind": "script", "script": script },
            "when": { "kind": "watch", "script": script, "coalesce": true },
            "gate": { "script": script },
            "watch": { "status": { "state": "running", "started_at": 5 }, "consecutive_failures": 1, "updated_at": 6 },
            "pending": { "event": "thread.target_set", "truncated": true, "coalesced": 1, "dropped": 2, "cause": 8 },
        });
        assert_eq!(one(RowCollection::Routines, &routine), routine_told);
        // Where one runs that names no machine stays, wherever it is said.
        for runs_on in [json!({ "kind": "place", "place": "plc_1" }), json!({ "kind": "kind", "node_kind": "any" }), json!({ "kind": "project_default" })] {
            let elsewhere = json!({ "id": "rtn_2", "does": { "kind": "script", "runs_on": runs_on }, "when": { "kind": "watch", "runs_on": runs_on }, "gate": { "runs_on": runs_on }, "watch": { "status": { "state": "waiting", "reason": "no node is connected" } } });
            assert_eq!(one(RowCollection::Routines, &elsewhere), elsewhere);
        }
        // Each state of a watcher that names its machine keeps the rest.
        for (status, told) in [
            (json!({ "state": "starting", "node": NODE }), json!({ "state": "starting" })),
            (json!({ "state": "backoff", "node": NODE, "attempt": 2, "next_retry_at": 9, "last_error": "exit 1" }), json!({ "state": "backoff", "attempt": 2, "next_retry_at": 9, "last_error": "exit 1" })),
            (json!({ "state": "waiting", "node": NODE, "reason": "it is offline" }), json!({ "state": "waiting", "reason": "it is offline" })),
        ] {
            assert_eq!(one(RowCollection::Routines, &json!({ "watch": { "status": status } })), json!({ "watch": { "status": told } }));
        }
        // A brief row keeps a short `when` whole: scrubbed the same.
        let brief = crate::projection::brief_row(RowCollection::Routines, json!({ "id": "rtn_1", "name": "Feed", "state": "on", "when": { "kind": "watch", "script": script, "runs_on": on_node, "coalesce": true } }));
        assert_eq!(brief["when"]["runs_on"], on_node, "short enough to be kept whole: {brief}");
        assert_eq!(one(RowCollection::Routines, &brief)["when"], json!({ "kind": "watch", "script": script, "coalesce": true }));

        let remote = format!("job.remote:{NODE}:prj_1");
        let ask = json!({ "id": "ask_1", "title": "Pin it", "gate": remote, "gates": [remote, "outside"], "parts": [
            { "id": "p1", "spec": { "kind": "computer_use", "node": NODE, "what": "Open the proofs", "permissions": ["automation"] } },
            { "id": "p2", "spec": { "kind": "change", "of": { "kind": "setting", "command": { "name": "project.set_target", "args": { "project": "prj_1", "target": pinned } } }, "before": "Anywhere", "after": "Studio, directly" } },
            { "id": "p3", "spec": { "kind": "change", "of": { "kind": "routine", "routine": routine }, "before": format!("On {NODE}"), "after": format!("Its threads run: \"{pinned}\"\nEnds: never") }, "blocks": [{ "kind": "quote", "text": format!("vm:{NODE}, then {NODE}.") }] },
            { "id": "p4", "spec": { "kind": "text", "question": "Which one?" } },
        ] });
        let ask_told = json!({ "id": "ask_1", "title": "Pin it", "gate": "job.remote:machine:prj_1", "gates": ["job.remote:machine:prj_1", "outside"], "parts": [
            { "id": "p1", "spec": { "kind": "computer_use", "what": "Open the proofs", "permissions": ["automation"] } },
            { "id": "p2", "spec": { "kind": "change", "of": { "kind": "setting" }, "before": "Anywhere", "after": "Studio, directly" } },
            { "id": "p3", "spec": { "kind": "change", "of": { "kind": "routine", "routine": routine_told }, "before": "On a machine", "after": "Its threads run: \"node:a machine\"\nEnds: never" }, "blocks": [{ "kind": "quote", "text": "vm:a machine, then a machine." }] },
            { "id": "p4", "spec": { "kind": "text", "question": "Which one?" } },
        ] });
        assert_eq!(one(RowCollection::Asks, &ask), ask_told);
        // Blocks an agent wrote on any other part are its own words.
        let written = json!({ "id": "ask_4", "parts": [{ "id": "p1", "spec": { "kind": "text", "question": "Which one?" }, "blocks": [{ "kind": "quote", "text": format!("On {NODE}") }] }] });
        assert_eq!(one(RowCollection::Asks, &written), written);
        // A brief ask's `parts` is their count.
        let brief = json!({ "id": "ask_1", "kind": "change", "parts": 2 });
        assert_eq!(one(RowCollection::Asks, &brief), brief);
        // Any other gate of an ask is read as it is.
        let plain = json!({ "id": "ask_2", "gate": "outside", "gates": ["outside", "spends", "channel.send:tg:ctc_1:-"], "parts": [] });
        assert_eq!(one(RowCollection::Asks, &plain), plain);
        let none = json!({ "id": "ask_3", "gate": null, "parts": [] });
        assert_eq!(one(RowCollection::Asks, &none), none);

        // A standing approval for commands on a machine, one for a gate
        // that names none, a way of working, and a brief rule's tag.
        let standing = |gate: &str| json!({ "id": "rul_1", "text": "Allow it", "kind": { "kind": "standing", "standing": { "gate": gate, "limits": { "days": ["mon"] }, "never": [] } } });
        let rule = standing(&remote);
        assert_eq!(one(RowCollection::Rules, &rule), standing("job.remote:machine:prj_1"));
        for kept in [standing("outside"), json!({ "id": "rul_2", "text": "Ship on Fridays", "kind": { "kind": "way" } }), json!({ "id": "rul_1", "kind": "standing" })] {
            assert_eq!(one(RowCollection::Rules, &kept), kept);
        }

        // A file of a queued message, on a machine and on a place; one that
        // says neither, and a message with no file.
        let file = |name: &str, runs_at: Value| json!({ "id": format!("att_{name}"), "name": name, "mime": "image/png", "size": 10, "sha256": "ab", "class": "image", "path": format!("attachments/{name}"), "runs_at": runs_at });
        let told = |name: &str| {
            let mut file = file(name, Value::Null);
            file.as_object_mut().unwrap().remove("runs_at");
            file
        };
        let message = |id: &str, files: Vec<Value>| json!({ "id": id, "text": "Here", "by": { "kind": "hub" }, "at": 1, "via": "Line", "attachments": files });
        let bare = json!({ "id": "q3", "text": "No file", "by": { "kind": "hub" }, "at": 2 });
        // And where its last turn was tried, beside how it ended.
        let over = json!({ "turn": "trn_1", "how": "failed", "reason": "its disk is full", "at": 3 });
        let mut tried = over.clone();
        tried["tried"] = json!([pinned, format!("vm:{NODE}"), "sandbox:auto"]);
        let thread = json!({ "id": "thr_1", "title": "Proofs", "last_turn": tried, "queued": [message("q1", vec![file("a.png", json!(pinned)), file("b.png", json!("plc_1"))]), message("q2", vec![told("c.png")]), bare] });
        assert_eq!(
            one(RowCollection::Threads, &thread),
            json!({ "id": "thr_1", "title": "Proofs", "last_turn": over, "queued": [message("q1", vec![told("a.png"), told("b.png")]), message("q2", vec![told("c.png")]), bare] })
        );
        for kept in [json!({ "id": "thr_2", "last_turn": null }), json!({ "id": "thr_2", "last_turn": over }), json!({ "id": "thr_2", "queued": [] }), json!({ "id": "thr_2", "title": "Brief" }), json!({ "id": "thr_2", "queued": 2 })] {
            assert_eq!(one(RowCollection::Threads, &kept), kept);
        }

        // An item whose claim was taken back: where the turn it was taken
        // from was tried goes, and whose it was and why stay. One never
        // taken back, or read by other `fields`, is left as it is.
        let fenced = json!({ "thread": "thr_1", "epoch": 3, "why": "its disk is full" });
        let mut tried = fenced.clone();
        tried["tried"] = json!([pinned, format!("vm:{NODE}"), "sandbox:auto"]);
        let item = json!({ "id": "itm_1", "title": "Print the proofs", "fenced": tried });
        assert_eq!(one(RowCollection::Items, &item), json!({ "id": "itm_1", "title": "Print the proofs", "fenced": fenced }));
        for kept in [json!({ "id": "itm_2", "fenced": null }), json!({ "id": "itm_2", "fenced": fenced }), json!({ "id": "itm_2", "title": "Brief" })] {
            assert_eq!(one(RowCollection::Items, &kept), kept);
        }

        // The lists the guide says and what is taken off are one: each path
        // names a machine in the rows above, and none once scrubbed.
        for (collection, fields) in VIEW_UNSAID_NESTED_FIELDS.iter().chain(VIEW_MACHINELESS_FIELDS) {
            assert!(ALLOWED_RECORD_COLLECTIONS.contains(collection), "{collection:?} is a View's to read at all");
            let row = match collection {
                RowCollection::Projects => &project,
                RowCollection::Routines => &routine,
                RowCollection::Asks => &ask,
                RowCollection::Rules => &rule,
                RowCollection::Threads => &thread,
                RowCollection::Items => &item,
                other => panic!("{other:?}: hold its nested fields to a row here"),
            };
            let told = one(*collection, row);
            assert!(row.to_string().contains(NODE) && !told.to_string().contains(NODE), "{collection:?}: {told}");
            for field in *fields {
                assert!(at_path(row, field).iter().any(|value| value.to_string().contains(NODE)), "{collection:?} `{field}` names a machine: {row}");
                assert!(!field.contains(')'), "the guide's clause is read to its first `)`: {field}");
            }
        }
        // Those said to be gone are; an ask's of the others all stay.
        for (collection, row) in [(RowCollection::Projects, &project), (RowCollection::Routines, &routine), (RowCollection::Asks, &ask), (RowCollection::Threads, &thread), (RowCollection::Items, &item)] {
            let told = one(collection, row);
            for field in unsaid_of(VIEW_UNSAID_NESTED_FIELDS, collection) {
                assert!(at_path(&told, field).is_empty(), "{collection:?} `{field}` is gone: {told}");
            }
        }
        for (collection, row) in [(RowCollection::Asks, &ask), (RowCollection::Rules, &rule)] {
            let told = one(collection, row);
            for field in unsaid_of(VIEW_MACHINELESS_FIELDS, collection) {
                assert_eq!(at_path(&told, field).len(), at_path(row, field).len(), "{collection:?} `{field}` stays: {told}");
            }
        }
    }

    /// A machine's id in a gate's name and in words: taken out whole or cut
    /// short, wherever it stands by itself, and nothing else touched.
    #[test]
    fn a_machines_id_is_unsaid_whole_or_cut_and_no_other_word_is() {
        const NODE: &str = "nod_01JD0000000000000000000001";
        for (said, told) in [
            // A remote command's key, in a project, outside any, and across
            // a sealed wall; one whose machine is no id at all.
            (format!("job.remote:{NODE}:prj_01JD0000000000000000000002"), "job.remote:machine:prj_01JD0000000000000000000002"),
            (format!("job.remote:{NODE}:-"), "job.remote:machine:-"),
            (format!("job.remote:{NODE}:sealed"), "job.remote:machine:sealed"),
            (format!("job.remote:studio:{NODE}"), "job.remote:machine:a machine"),
            // Not that key, but naming a machine all the same.
            (format!("job.remote:{NODE}"), "job.remote:a machine"),
            (format!("deploy:{NODE}"), "deploy:a machine"),
        ] {
            assert_eq!(gate_unnamed(&said), told, "{said}");
        }
        for gate in ["outside", "spends", "irreversible", "rules", "job.remote", "job.remoteX:a:b", "channel.send:tg:ctc_1:-", "ship nod_short"] {
            assert_eq!(gate_unnamed(gate), gate);
        }

        for (said, told) in [
            (NODE.to_owned(), "a machine"),
            (format!("node:{NODE}, vm:{NODE}."), "node:a machine, vm:a machine."),
            (format!("\"{NODE}\"\n({NODE}) é{NODE}"), "\"a machine\"\n(a machine) éa machine"),
            // Cut short, as `clip` leaves long words, down to eight.
            ("runs on nod_01JD0000000…".to_owned(), "runs on a machine…"),
            ("nod_01JD0000".to_owned(), "a machine"),
            // Run on into more letters: all of it goes.
            (format!("{NODE}99, then"), "a machine, then"),
        ] {
            assert_eq!(machine_ids_unsaid(&said), told, "{said}");
        }
        // Too short to be one, or the rest of another word.
        for kept in ["nod_", "nod_ and nod_short, nod_é", "nod_01JD000", "foo_nod_01JD0000000000000000000001", "xnod_01JD0000000000000000000001", "9nod_01JD0000", "a nod to nodes"] {
            assert_eq!(machine_ids_unsaid(kept), kept);
        }
    }

    /// A field of a row's type as its source has it: the key it is written
    /// under, and whether its schema leaves it out (`schemars(skip)`).
    #[derive(Debug)]
    struct RowField {
        key: String,
        unsaid_in_schema: bool,
    }

    /// The type a collection's rows are, by name, as `RowCollection::row_keys`
    /// has it (held to it below, key for key).
    fn row_type(collection: RowCollection) -> &'static str {
        match collection {
            RowCollection::Projects => "Project",
            RowCollection::Outcomes => "Outcome",
            RowCollection::Items => "Item",
            RowCollection::Asks => "Ask",
            RowCollection::Roles => "Role",
            RowCollection::Playbooks => "Playbook",
            RowCollection::Rules => "Rule",
            RowCollection::Routines => "Routine",
            RowCollection::Places => "Place",
            RowCollection::Pages => "Page",
            RowCollection::Notices => "Notice",
            RowCollection::Threads => "Thread",
            RowCollection::Decisions => "DecisionRow",
            RowCollection::Members => "Member",
            other => panic!("{other:?}: name its rows' type"),
        }
    }

    /// Every source file of the protocol, where the row types are.
    fn proto_sources() -> Vec<String> {
        let mut sources = Vec::new();
        let mut folders = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../proto/src")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap_or_else(|err| panic!("{}: {err}", folder.display())) {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    sources.push(std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display())));
                }
            }
        }
        sources
    }

    /// The arguments of each `#[<name>(…)]` in `attributes`, apart
    /// (`serde(default, rename = "where")`: `default`, `rename = "where"`).
    fn attribute_args(attributes: &str, name: &str) -> Vec<String> {
        let mut args = Vec::new();
        for (at, opening) in attributes.match_indices(&format!("#[{name}(")) {
            let (mut depth, mut quoted, mut arg) = (0, false, String::new());
            for c in attributes[at + opening.len()..].chars() {
                match c {
                    '"' => quoted = !quoted,
                    '(' if !quoted => depth += 1,
                    ')' if !quoted && depth == 0 => break,
                    ')' if !quoted => depth -= 1,
                    ',' if !quoted && depth == 0 => {
                        args.push(std::mem::take(&mut arg).trim().to_owned());
                        continue;
                    }
                    _ => {}
                }
                arg.push(c);
            }
            args.push(arg.trim().to_owned());
        }
        args.retain(|arg| !arg.is_empty());
        args
    }

    /// A line of a field's attributes without the `//` comment it may end
    /// in (`//` in a string is no comment). `depth` and `quoted` say, from
    /// line to line, how deep in its brackets it is and whether in a string.
    /// Anything but attributes on it, a field on the same line, fails here.
    fn attribute_line<'a>(line: &'a str, depth: &mut usize, quoted: &mut bool) -> &'a str {
        assert!(*quoted || *depth == 0 || !line.starts_with("pub "), "a field inside an attribute: `{line}`");
        let mut escaped = false;
        for (at, c) in line.char_indices() {
            match c {
                _ if escaped => escaped = false,
                '\\' if *quoted => escaped = true,
                '"' => *quoted = !*quoted,
                _ if *quoted => {}
                '/' if line[at..].starts_with("//") => return line[..at].trim_end(),
                '[' | '(' | '{' => *depth += 1,
                ']' | ')' | '}' => *depth = depth.checked_sub(1).unwrap_or_else(|| panic!("a bracket closed twice: `{line}`")),
                _ => assert!(*depth > 0 || c == '#' || c.is_whitespace(), "more than attributes on their line: `{line}`"),
            }
        }
        line
    }

    /// The fields serde writes of the struct `name`, read from its source: a
    /// flattened struct's in its place, one never written (`serde(skip)`)
    /// left out, one written and never read (`skip_deserializing`) in. Its
    /// schema leaves out what `schemars(skip)` says to, and serde's own word
    /// of a type's fields (`deserialize_struct`) those it never reads and,
    /// for a type with a flattened field (a thread), every one. What it
    /// does not know how to read fails here, never passed over.
    fn row_fields(sources: &[String], name: &str) -> Vec<RowField> {
        let opening = format!("\npub struct {name} {{\n");
        let found: Vec<(&str, usize)> = sources.iter().flat_map(|source| source.match_indices(&opening).map(move |(at, _)| (source.as_str(), at))).collect();
        let [(source, at)] = found[..] else { panic!("`{name}` is one struct of the protocol's: found {}", found.len()) };
        let above: Vec<&str> = source[..at].lines().rev().take_while(|line| line.starts_with("#[") || line.starts_with("///")).filter(|line| line.starts_with("#[")).collect();
        let container = attribute_args(&above.join("\n"), "serde");
        assert!(container.is_empty(), "`{name}`: read what {container:?} does to its keys");
        let body = source[at + opening.len()..].split("\n}\n").next().unwrap();
        let (mut fields, mut attributes) = (Vec::new(), String::new());
        let (mut depth, mut quoted) = (0, false);
        for line in body.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("//")) {
            if quoted || depth > 0 || line.starts_with("#[") {
                attributes.push_str(attribute_line(line, &mut depth, &mut quoted));
                continue;
            }
            let (field, of) = line.strip_prefix("pub ").unwrap_or(line).strip_suffix(',').and_then(|line| line.split_once(": ")).unwrap_or_else(|| panic!("`{name}`: no field in `{line}`"));
            assert!(!field.is_empty() && field.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'), "`{name}`: no field in `{line}`");
            let serde = attribute_args(&attributes, "serde");
            let unsaid_in_schema = attribute_args(&attributes, "schemars").iter().any(|arg| arg == "skip");
            attributes.clear();
            let is = |what: &str| serde.iter().any(|arg| arg == what);
            assert!(!serde.iter().any(|arg| arg.starts_with("rename(")), "`{name}.{field}`: read what {serde:?} does to its key");
            if is("skip") || is("skip_serializing") {
                continue;
            }
            if is("flatten") {
                assert!(!unsaid_in_schema, "`{name}.{field}`: a flattened field its schema leaves out");
                fields.extend(row_fields(sources, of.rsplit("::").next().unwrap()));
                continue;
            }
            let renamed = serde.iter().find_map(|arg| arg.strip_prefix("rename = \"")?.strip_suffix('"'));
            fields.push(RowField { key: renamed.unwrap_or(field).to_owned(), unsaid_in_schema });
        }
        assert!(attributes.is_empty() && !fields.is_empty(), "`{name}`: read whole");
        fields
    }

    /// [`row_fields`] reads what each kind of attribute does to a key, and
    /// refuses what it does not know.
    #[test]
    fn a_rows_fields_are_read_from_its_type() {
        let source = r#"
#[derive(Clone)]
pub struct Row {
    /// Its id: `pub not_a_field: u8,`.
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub hidden: Option<Vec<(u8, u8)>>,
    #[serde(rename = "where", default)]
    pub location: String,
    #[serde(
        default,
        skip_deserializing
    )]
    #[schemars(skip)]
    pub told_only: BTreeMap<String, u8>,
    #[serde(skip)]
    pub never: u8,
    #[serde(default, flatten)]
    pub rest: crate::rest::Rest,
}

pub struct Rest {
    pub more: u8,
}

#[serde(rename_all = "camelCase")]
pub struct Renamed {
    pub some_key: u8,
}
"#;
        let sources = [source.to_owned()];
        let read: Vec<(String, bool)> = row_fields(&sources, "Row").into_iter().map(|field| (field.key, field.unsaid_in_schema)).collect();
        let want = [("id", false), ("hidden", true), ("where", false), ("told_only", true), ("more", false)];
        assert_eq!(read, want.map(|(key, unsaid)| (key.to_owned(), unsaid)));
        for unknown in ["Renamed", "NotThere"] {
            assert!(std::panic::catch_unwind(|| row_fields(&sources, unknown)).is_err(), "{unknown}");
        }
    }

    /// The record's own bookkeeping, taken off by the read itself
    /// (`reads::Seer::see`) before the bridge has the row. None is offered
    /// as a key of a row: each is left out of its type's schema.
    ///
    /// The read takes a project's three off for a thread's sight and leaves
    /// them for the member's own (`Seer::scrub_project`, `Seer::member`). A
    /// View the member opens is read with the first, though the member is
    /// the caller: [`page_sight`] always gives its sight a thread, made up
    /// for the page's scope, so `Seer::member` is false for every View. Were
    /// that to change, [`what_the_read_takes_off_reaches_no_view`] fails.
    const TAKEN_OFF_BY_THE_READ: &[(RowCollection, &[&str])] = &[
        (RowCollection::Projects, &["check_in_at_work", "check_in_ask_refreshed_at", "check_in_ask_refresh_at"]),
        (RowCollection::Items, &["placed_by", "own_rev"]),
        (RowCollection::Asks, &["own_rev"]),
        (RowCollection::Threads, &["placed_by"]),
    ];

    /// Every field of [`TAKEN_OFF_BY_THE_READ`] is kept on a row of the
    /// record and is in no row a View is read: the member's, on a project's
    /// sidebar and on Home's, nor a thread's that calls through one. Looked
    /// for in what the read answers, before the bridge takes off any more
    /// ([`without_unsaid_fields`]).
    #[tokio::test]
    async fn what_the_read_takes_off_reaches_no_view() {
        let dir = std::env::temp_dir().join(format!("pill-hub-view-taken-off-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = std::sync::Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: std::time::Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(64), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner.clone() };
        let made = async |name: &str, args: Value, id: &str| -> String {
            let command: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            let applied = record.apply(pill_proto::Envelope::new(format!("taken-off-{name}"), me.clone(), command)).await.unwrap_or_else(|why| panic!("{name} was refused: {why:?}"));
            let output = serde_json::to_value(&applied.output).unwrap();
            output.pointer(id).and_then(Value::as_str).unwrap_or_else(|| panic!("{name}: no {id} in {output}")).to_owned()
        };
        let project = made("project.create", json!({ "name": "Spring launch" }), "/row/id").await;
        let thread = made("thread.create", json!({ "project": project, "title": "Print run" }), "/row/id").await;
        let item = made("item.file", json!({ "project": project, "title": "Order the paper stock" }), "/item").await;
        let parts = json!([{ "id": "p1", "kind": "text", "question": "Which paper should it be?", "multiline": false, "required": true }]);
        let ask = made("ask.raise", json!({ "thread": thread, "title": "Which paper?", "blocking": false, "parts": parts }), "/ask/id").await;

        // Each written on its row, as the record keeps it.
        let row_of = |collection: RowCollection| match collection {
            RowCollection::Projects => ("r_project", project.as_str()),
            RowCollection::Items => ("r_item", item.as_str()),
            RowCollection::Asks => ("r_ask", ask.as_str()),
            RowCollection::Threads => ("r_thread", thread.as_str()),
            other => panic!("{other:?}: make a row of it here"),
        };
        let kept = |field: &str| match field {
            "check_in_at_work" => json!([thread]),
            "check_in_ask_refreshed_at" => json!({ (ask.as_str()): 1_800_000_000_000i64 }),
            "check_in_ask_refresh_at" => json!(1_800_000_000_000i64),
            "placed_by" => json!({ "kind": "thread", "thread": thread }),
            "own_rev" => json!(1),
            other => panic!("`{other}`: give it a value here"),
        };
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        for (collection, fields) in TAKEN_OFF_BY_THE_READ {
            let (table, id) = row_of(*collection);
            for field in *fields {
                let changed = raw.execute(&format!("UPDATE {table} SET body = json_set(body, '$.{field}', json(?2)) WHERE id = ?1"), [id, &kept(field).to_string()]).unwrap();
                assert_eq!(changed, 1, "{collection:?}: {id} is kept");
            }
        }
        // The premise: the record has each, as a field of the row's type.
        let (p, i, a, t) = (project.clone(), item.clone(), ask.clone(), thread.clone());
        let stored = record
            .read(move |store| {
                Ok([
                    (RowCollection::Projects, serde_json::to_value(store.find::<pill_proto::Project>(&p)?).unwrap()),
                    (RowCollection::Items, serde_json::to_value(store.find::<Item>(&i)?).unwrap()),
                    (RowCollection::Asks, serde_json::to_value(store.find::<pill_proto::Ask>(&a)?).unwrap()),
                    (RowCollection::Threads, serde_json::to_value(store.find::<Thread>(&t)?).unwrap()),
                ])
            })
            .await
            .unwrap();
        for (collection, fields) in TAKEN_OFF_BY_THE_READ {
            let (_, row) = stored.iter().find(|(of, _)| of == collection).unwrap();
            for field in *fields {
                assert_eq!(row[*field], kept(field), "{collection:?}: the premise, the record keeps `{field}`");
            }
        }

        let page = |n: u8, project: Option<&str>| -> SidebarPage {
            serde_json::from_value(json!({
                "id": format!("spg_01JD000000000000000000TK0{n}"), "project": project, "slug": "board", "title": "Board", "icon": "kanban",
                "rank": "VVVVVV", "version": 1, "created_at": 0, "updated_at": 0, "rev": 1, "created_rev": 1,
            }))
            .unwrap()
        };
        let through = Actor::Thread { thread: thread.parse().unwrap() };
        let sights = [
            ("the member's View on a project's sidebar", &me, page_sight(&record, &page(1, Some(&project)), owner.clone()).await.unwrap()),
            ("the member's View on Home's sidebar", &me, page_sight(&record, &page(2, None), owner.clone()).await.unwrap()),
            ("a thread through a View", &through, crate::reads::sight(&record, &through).await.unwrap()),
        ];
        let with = ReadWith { now: 1_800_000_000_000, transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        for (who, actor, sight) in &sights {
            for (collection, fields) in TAKEN_OFF_BY_THE_READ {
                let (_, id) = row_of(*collection);
                // Listed, by its key, and with each field asked for by name.
                let mut asked = vec![json!({ "limit": 1000, "view": "full" }), json!({ "id": id, "view": "full" })];
                asked.extend(fields.iter().map(|field| json!({ "id": id, "fields": ["id", field] })));
                for mut args in asked {
                    args["collection"] = json!(collection);
                    let answer = crate::reads::read_seen(&record, &with, sight.clone(), actor, "record.rows", args.clone()).await.unwrap_or_else(|why| panic!("{who}: {args}: {why}"));
                    let row = answer["rows"].as_array().unwrap().iter().find(|row| row["id"] == json!(id)).unwrap_or_else(|| panic!("{who} sees the row: {args}: {answer}"));
                    for field in *fields {
                        assert!(row.get(*field).is_none() && row.get(format!("{field}_truncated")).is_none(), "{who}: {collection:?}: `{field}` is told: {args}: {row}");
                    }
                }
            }
        }
        drop((record, transcripts, raw));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A comment after an attribute never takes the field below it out of
    /// what is read, where that field and the next are both ones the schema
    /// leaves out, so nothing else would miss it. A field on its attribute's
    /// own line, or inside one never closed, is refused.
    #[test]
    fn a_field_under_a_commented_attribute_is_never_passed_over() {
        let source = r#"
pub struct Row {
    pub id: String,
    #[schemars(skip)] // trailing comment
    pub secret_node: Option<NodeId>,
    #[schemars(skip)]
    pub other: Option<u8>,
    #[serde(
        default, // why, [in brackets
        rename = "https://a.b/[c" // and the key's own `//`
    )] // done
    #[schemars(skip)] // [again
    pub third: Option<u8>,
}

pub struct OnOneLine {
    pub id: String,
    #[schemars(skip)] pub secret_node: Option<NodeId>,
    #[schemars(skip)]
    pub other: Option<u8>,
}

pub struct NeverClosed {
    pub id: String,
    #[schemars(skip)
    pub secret_node: Option<NodeId>,
    #[schemars(skip)]]
    pub other: Option<u8>,
}
"#;
        let sources = [source.to_owned()];
        let read: Vec<(String, bool)> = row_fields(&sources, "Row").into_iter().map(|field| (field.key, field.unsaid_in_schema)).collect();
        let want = [("id", false), ("secret_node", true), ("other", true), ("https://a.b/[c", true)];
        assert_eq!(read, want.map(|(key, unsaid)| (key.to_owned(), unsaid)));
        for (refused, says) in [("OnOneLine", "more than attributes on their line"), ("NeverClosed", "a field inside an attribute")] {
            let why = std::panic::catch_unwind(|| row_fields(&sources, refused)).expect_err(refused);
            let why = why.downcast_ref::<String>().unwrap_or_else(|| panic!("{refused}: refused in words"));
            assert!(why.contains(says) && why.contains("secret_node"), "{refused}: {why}");
        }
    }

    /// Default-deny for the keys of every row a View reads
    /// ([`ALLOWED_RECORD_COLLECTIONS`]), as the commands, reads and
    /// collections are: each key is shown to a View whole, shown with what
    /// names a machine inside it taken out (both listed here), or kept from
    /// it ([`VIEW_UNSAID_FIELDS`], or by the read itself, before the bridge),
    /// and only one of them. A key added to one of their types fails here
    /// until someone decides which, one its schema leaves out
    /// (`schemars(skip)`) too: it is in the row all the same, so the keys
    /// are the type's own fields ([`row_fields`]), not its schema's.
    #[test]
    fn every_key_of_a_scrubbed_collections_rows_is_classified_for_views() {
        use std::collections::BTreeSet;
        const SHOWN: &[(RowCollection, &[&str])] = &[
            (RowCollection::Places, &["id", "provider", "name", "kind", "where", "at_once", "when_full", "state", "keeps_idle", "updates", "region", "reach", "auto_node", "rev", "created_rev"]),
            (RowCollection::Members, &["id", "name", "role", "revoked", "rev", "created_rev"]),
            (
                RowCollection::Items,
                &[
                    "id", "project", "outcome", "thread", "title", "body", "rank", "holder", "closes_on", "waits_on", "state", "wake_due", "round", "max_runs", "helper_runs", "limit_ask", "loops", "gate", "lifted", "claim", "repo", "sources", "proof", "overlaps", "drop_note", "stuck",
                    "behind", "place", "paths", "lanes", "touches", "auto_dispatch", "auto_dispatches", "held_note", "from_routine", "local_key", "handoff", "placing", "past_claims", "past_count", "retention_sources", "cut_hold", "rev", "created_rev",
                ],
            ),
            (
                RowCollection::Roles,
                &[
                    "id", "scope", "name", "built_in", "project_role", "model", "harness", "source", "effort", "speed", "fallbacks", "picks_up", "may_decide", "may_use", "drafts_outward", "reads_only", "auto_dispatch", "asks_first", "at_once", "compact", "context_window", "auto_compact_cold_over",
                    "auto_rotate_over", "prompt_cache_ttl", "text", "stuck_if_silent", "rev", "created_rev",
                ],
            ),
            (
                RowCollection::Projects,
                &[
                    "id", "name", "icon", "description", "rank", "state", "pause", "compartment", "vm_network", "hive_beat_at", "check_in_policy", "setup_thread", "check_in", "dispatch_pending", "check_in_shown", "check_in_ledger", "check_in_scorecards", "last_check_in_rev", "last_check_in_at",
                    "last_horizon_check_at", "periodic_pending", "recent_sandbox_failures", "micro_check_in_marks", "rev", "created_rev",
                ],
            ),
            (
                RowCollection::Routines,
                &[
                    "id", "scope", "name", "state", "note", "reads", "position", "running", "last_started", "runs", "failures", "infra_failing", "since_on", "limited", "proposed_in", "waits_on", "held", "assistant", "last_thread", "last_item", "next_at", "local_key", "skips_today", "last_skip_at",
                    "last_active_at", "rev", "created_rev",
                ],
            ),
            (
                RowCollection::Asks,
                &[
                    "id", "item", "thread", "to", "for_hive", "for_hive_sandbox", "via", "title", "attachments", "blocking", "state", "together", "raised", "withdrawn", "held", "surfaced_at", "surfaced_rev", "proved", "turn", "project", "behind", "brief", "merged", "combined", "from",
                    "on_channel", "channel_prompt", "blocks", "updates", "retired_parts", "record_raised", "always_scope", "from_routine", "retention_sources", "pinned_deliverables_count", "pins_rev", "rev", "created_rev",
                ],
            ),
            (
                RowCollection::Threads,
                &[
                    "id", "project", "handle", "hue", "title", "named_by", "title_by_hub", "ask", "role", "model", "harness", "source", "effort", "speed", "chosen", "follows_assistant", "place", "paths", "state", "account", "origin", "parent", "outcomes", "sent_with", "context", "peer_turn",
                    "pinned", "no_auto_settle", "prompt_cache_ttl", "rank", "bumped_rev", "snoozed_until", "last_seq", "last_line", "last_at", "holds_work", "holds_work_drains", "session_started_at", "rotation_nudged_at", "rotation_pending", "session_generation", "started_by", "settle_after_at", "pinned_place",
                    "turn", "running_since", "turn_message", "turn_unsaid", "turn_by", "joined_at", "project_setup", "last_member_at", "granted_models", "cut_for", "wait_cancelled_at", "quiet", "peer_questions", "waiting_on", "waits_on_helpers", "helper_wait_mode", "helper_wait_indefinite",
                    "helper_wait_armed", "helper_answers_pending", "helper_answers_pending_directed", "helper_wake_on_blocked", "helper_wait_until", "settlement", "helper_turns_told", "helper_blocks_told", "helper_of_turn", "reply_on", "turn_reply_on", "heard", "sent", "reply_sent",
                    "wrote_to", "integration_choices", "suggestions_dismissed", "vm_network", "assistant", "handoff", "versions", "forked_from_seq", "folder", "shares_folder", "sandbox_status", "lease_wait", "sandbox_provider", "sandbox_image", "turn_in_sandbox", "turn_sandbox_provider", "turn_sandbox_workspace", "turn_isolated", "session_isolated", "turn_in_vm", "turn_off_machines", "turn_placed_in_vm", "turn_vm_marked", "turn_routine", "turn_routine_run", "routine_runs",
                    "from_routine_turn", "routine_hold", "directed_by", "let_go_turn", "local_key", "granted_threads", "rev", "created_rev",
                ],
            ),
            (RowCollection::Outcomes, &["id", "project", "parent", "title", "rank", "state", "wake", "statement", "offered", "keeper", "playbook", "rev", "created_rev"]),
            (RowCollection::Playbooks, &["id", "scope", "name", "guidance", "steps", "created_by", "updated_by", "version", "rev", "created_rev"]),
            (RowCollection::Rules, &["id", "scope", "role", "text", "origin", "state", "private", "answers", "uses", "last_used", "removed", "replaced_by", "rev", "created_rev"]),
            (RowCollection::Pages, &["id", "project", "thread", "title", "kind", "versions", "sign_off", "inline", "retention_sources", "rev", "created_rev"]),
            (RowCollection::Notices, &["id", "from", "text", "key", "project", "thread", "at", "for_member", "past", "links", "pinned_deliverables_count", "pins_rev", "rev", "created_rev"]),
            (RowCollection::Decisions, &["id", "project", "title", "statement", "rationale", "thread", "message_id", "source_seq", "decided_by", "status", "supersedes", "superseded_by", "at", "updated_at", "retention_sources", "rev", "created_rev"]),
        ];
        // Shown with the fields [`VIEW_UNSAID_NESTED_FIELDS`] names in them
        // taken out, and the machines in [`VIEW_MACHINELESS_FIELDS`]'s.
        const NESTED_SCRUBBED: &[(RowCollection, &[&str])] = &[
            (RowCollection::Projects, &["settings"]),
            (RowCollection::Routines, &["settings", "does", "when", "gate", "watch", "pending"]),
            (RowCollection::Asks, &["gate", "gates", "parts"]),
            (RowCollection::Rules, &["kind"]),
            (RowCollection::Threads, &["queued", "last_turn"]),
            (RowCollection::Items, &["fenced"]),
        ];
        let named = |list: &[(RowCollection, &[&str])]| -> BTreeSet<String> { list.iter().map(|(c, _)| collection_name(*c)).collect() };
        // Every collection a View reads is classified here, and only those.
        let allowed: BTreeSet<String> = ALLOWED_RECORD_COLLECTIONS.iter().map(|c| collection_name(*c)).collect();
        assert_eq!(named(SHOWN), allowed);
        assert!(named(VIEW_UNSAID_FIELDS).is_subset(&allowed));
        assert_eq!(named(NESTED_SCRUBBED), named(VIEW_UNSAID_NESTED_FIELDS).union(&named(VIEW_MACHINELESS_FIELDS)).cloned().collect());
        assert!(named(TAKEN_OFF_BY_THE_READ).is_subset(&allowed));
        for list in [SHOWN, NESTED_SCRUBBED, TAKEN_OFF_BY_THE_READ, VIEW_UNSAID_FIELDS, VIEW_UNSAID_NESTED_FIELDS, VIEW_MACHINELESS_FIELDS] {
            assert_eq!(named(list).len(), list.len(), "a list names a collection twice");
        }
        let sources = proto_sources();
        for (collection, shown) in SHOWN {
            let (said, open) = collection.row_keys();
            assert!(!open, "{collection:?} rows hold no key beyond their type's");
            let said: BTreeSet<&str> = said.iter().map(String::as_str).collect();
            let fields = row_fields(&sources, row_type(*collection));
            let keys: BTreeSet<&str> = fields.iter().map(|field| field.key.as_str()).collect();
            // The source is read right: but for what is marked so, its keys
            // are the schema's, each of them.
            let in_schema: BTreeSet<&str> = fields.iter().filter(|field| !field.unsaid_in_schema).map(|field| field.key.as_str()).collect();
            assert_eq!(in_schema, said, "{collection:?}: `{}` as its source and its schema have it", row_type(*collection));
            let shown: BTreeSet<&str> = shown.iter().copied().collect();
            let hidden: BTreeSet<&str> = unsaid_of(VIEW_UNSAID_FIELDS, *collection).iter().copied().collect();
            let nested: BTreeSet<&str> = unsaid_of(NESTED_SCRUBBED, *collection).iter().copied().collect();
            // The keys scrubbed inside are those the nested fields start in.
            let inside = [VIEW_UNSAID_NESTED_FIELDS, VIEW_MACHINELESS_FIELDS].into_iter().flat_map(|list| unsaid_of(list, *collection));
            let roots: BTreeSet<&str> = inside.filter_map(|path| path.split(['.', '[']).next()).collect();
            assert_eq!(nested, roots, "{collection:?}: NESTED_SCRUBBED (here), VIEW_UNSAID_NESTED_FIELDS and VIEW_MACHINELESS_FIELDS");
            let full = crate::projection::row_entry_keys(*collection).full;
            assert!(roots.iter().all(|root| full.iter().any(|key| key == root)), "{collection:?} rows hold each of {roots:?}: {full:?}");
            let taken: BTreeSet<&str> = unsaid_of(TAKEN_OFF_BY_THE_READ, *collection).iter().copied().collect();
            assert!(taken.is_disjoint(&said), "{collection:?}: {taken:?} are offered as keys of its rows");
            for (one, other) in [(&shown, &hidden), (&shown, &nested), (&shown, &taken), (&hidden, &nested), (&hidden, &taken), (&nested, &taken)] {
                let both: Vec<&&str> = one.intersection(other).collect();
                assert!(both.is_empty(), "{collection:?}: {both:?} classified twice for a View");
            }
            let classified: BTreeSet<&str> = shown.iter().chain(&hidden).chain(&nested).chain(&taken).copied().collect();
            let unclassified: Vec<&&str> = keys.difference(&classified).collect();
            assert!(unclassified.is_empty(), "{collection:?}: classify {unclassified:?} as shown to a View (here), scrubbed inside (here and VIEW_UNSAID_NESTED_FIELDS or VIEW_MACHINELESS_FIELDS), kept from it (VIEW_UNSAID_FIELDS) or taken off by the read (here)");
            let gone: Vec<&&str> = classified.difference(&keys).collect();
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
