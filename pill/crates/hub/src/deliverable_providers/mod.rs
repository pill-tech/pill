//! Deliverables a cloud provider keeps (Deliverable Layer DL-4): a Google
//! Doc, Sheet or Slides deck linked into Pill as a deliverable whose source
//! is the provider's own document (`DeliverableSource::Provider`), with no
//! new rows and no schema change.
//!
//! - [`DeliverableProvider`]: one provider, behind one narrow seam. It
//!   parses its own links ([`DeliverableProvider::parse_url`]) and, where it
//!   syncs, reads a document's metadata, pulls a snapshot of it, pushes a
//!   revision back only while the document is still at the version the
//!   revision was made on (a compare-and-set on the provider's own
//!   version: a drift is [`ProviderError::Conflict`], never an overwrite),
//!   and lets go of what it holds for an account that disconnected.
//! - [`ProviderRegistry`]: the providers this hub knows. Google Workspace
//!   ([`google_workspace`]) syncs; Notion and Figma ([`stub_providers`]) are
//!   link-only passthroughs that prove a provider plugs in with no schema
//!   or reducer change.
//! - [`ProviderService`]: the four calls, as tools a thread calls and as
//!   reads the member's app makes (`deliverables.provider_*`), each read as
//!   its caller through the record's own `deliverables.get` (one it may not
//!   see is not there; another project's, across a sealed wall, too):
//!   - `deliverable_provider_link`: a provider's link registered as a
//!     deliverable (`deliverable.register`, as the caller).
//!   - `deliverable_provider_sync`: `pull` keeps the provider's document
//!     as a file of the hub's own, carried into the deliverable's project,
//!     and commits it as a new head. `push` (DL-4B, [`push`]) sends the
//!     typed edits made in Pill since the last pull back as the provider's
//!     own requests, one atomic batch under the provider's revision guard,
//!     only while the document is still at the version pulled; then the
//!     head is kept as the new sync point.
//!   - `deliverable_provider_status`: the provider, whether it is
//!     connected, the version last seen, the synced revision, whether there
//!     are edits in Pill not pushed yet (and whether they may be pushed),
//!     and the embeddable addresses.
//!   - `deliverable_provider_purge`: a deliverable's synced copies (or, for
//!     the member, every one of a provider's) let go: the kept snapshots and
//!     every asset derived from their revisions, so nothing of a
//!     disconnected account is kept (the Workspace AI Tools Addendum's
//!     zero retention after disconnect).
//!
//! A thread that only reads links, syncs and purges nothing.
//!
//! Synced copies are plain revisions kept as hub files
//! (`RevisionContentRef::Attachment`): the stream, Pill Office and
//! `deliverable_{inspect,patch,propose,diff}` read them as they read any
//! kept file, under the same walls. The sync point is content-addressed:
//! a pull sets the deliverable's `external_version` to
//! `<provider version>@<sha256 of the bytes pulled>` ([`sync_marker`]), and
//! the synced revision is the newest one on the head's line holding those
//! bytes; nothing a summary says makes a revision synced. While the head is
//! not it (edits made in Pill), a pull over it is the member's alone; a
//! purge always is. Pulls, pushes and purges of one deliverable run one at
//! a time. What each deliverable's last sync did (a conflict among them) is
//! kept across restarts, in the hub's data folder ([`SYNC_STATE_FILE`]).
//! Assets derived from a synced revision are let go once the revision is
//! [`DERIVED_TTL_MS`] old (the Addendum's 30 days at most), by a hub timer
//! ([`ProviderService::sweep`]).
//!
//! Nothing here calls a provider's REST API: Google's documents are reached
//! only through Google's own hosted Workspace MCP servers
//! ([`google_workspace`]).

pub mod google_workspace;
pub mod hub_credentials;
pub mod push;
pub mod stub_providers;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use pill_proto::wire::ToolSpec;
use pill_proto::{Actor, Deliverable, DeliverableId, DeliverableRevision, DeliverableRevisionId, DeliverableSource, Millis, Output, ProjectId, RevisionContentRef, RevisionState, ThreadId};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::deliverables::{BoxFut, ToolError, BYTES_MOST};
use crate::way_in::WayIn;

// ------------------------------------------------------------------ names

pub const LINK: &str = "deliverable_provider_link";
pub const SYNC: &str = "deliverable_provider_sync";
pub const STATUS: &str = "deliverable_provider_status";
pub const PURGE: &str = "deliverable_provider_purge";

/// The four tools, by name.
pub const TOOLS: [&str; 4] = [LINK, SYNC, STATUS, PURGE];

/// The three that change something: never a reading thread's.
pub const WRITES: [&str; 3] = [LINK, SYNC, PURGE];

/// The member's app's reads of the same four
/// (`pill_proto::reads::APP_ONLY_READS`).
pub const LINK_READ: &str = "deliverables.provider_link";
pub const SYNC_READ: &str = "deliverables.provider_sync";
pub const STATUS_READ: &str = "deliverables.provider_status";
pub const PURGE_READ: &str = "deliverables.provider_purge";
pub const READS: [&str; 4] = [LINK_READ, SYNC_READ, STATUS_READ, PURGE_READ];

/// How a pulled revision's summary starts (words only: what makes a
/// revision synced is its bytes, [`sync_marker`]).
pub const PULLED: &str = "Pulled from ";
/// Summaries the sync alone writes: refused on any other revision of a
/// provider's document, so none reads as a sync to a person either.
pub const RESERVED_SUMMARIES: [&str; 2] = [PULLED, "Pushed to "];

/// The longest an asset derived from a synced revision is kept, from the
/// revision's making: 30 days, the Addendum's most for derived information.
pub const DERIVED_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// How often the hub looks the derived assets of synced revisions over.
pub const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(60 * 60);
/// The most revisions walked back from a head to find its sync point.
const LINEAGE_MOST: usize = 10_000;

/// Where each deliverable's last sync is kept, in the hub's data folder.
pub const SYNC_STATE_FILE: &str = "provider_sync_state.json";
/// The most deliverables whose last sync is kept: the oldest go first.
const SYNC_STATES_MOST: usize = 10_000;

/// The words a deliverable with no synced copy gives a reader.
pub fn pull_hint(provider_name: &str) -> String {
    format!("Pull a copy from {provider_name} to inspect or co-edit in Pill")
}

/// The words a link-only provider's document gives a reader.
pub fn link_hint(provider_name: &str) -> String {
    format!("Open it in {provider_name}: Pill links to it")
}

/// What a reader of a provider's document with no copy in Pill is told,
/// by the provider's id: pull one from Google, or open a link-only one at
/// its provider.
pub fn no_copy_hint(provider: &str) -> String {
    match provider {
        google_workspace::ID => pull_hint("Google"),
        other => link_hint(provider_words(other)),
    }
}

/// Whether `summary` is one only the sync writes.
pub fn reserved_summary(summary: &str) -> bool {
    let summary = summary.trim_start();
    RESERVED_SUMMARIES.iter().any(|reserved| summary.starts_with(reserved))
}

/// A deliverable's `external_version` once pulled: the provider's version
/// and the SHA-256 of the bytes pulled at it.
pub fn sync_marker(provider_version: &str, sha256: &str) -> String {
    format!("{provider_version}@{sha256}")
}

/// A sync marker read back: the provider's version and the bytes' SHA-256;
/// none for anything else (an older or a hand-set version).
pub fn read_marker(external_version: &str) -> Option<(&str, &str)> {
    let (version, sha) = external_version.rsplit_once('@')?;
    (!version.is_empty() && pill_proto::is_sha256(sha)).then_some((version, sha))
}

/// Whether `name` is one of the four tools.
pub fn is_tool(name: &str) -> bool {
    TOOLS.contains(&name)
}

/// The tool a read of the member's app stands for.
pub fn tool_of_read(read: &str) -> Option<&'static str> {
    READS.iter().position(|r| *r == read).map(|i| TOOLS[i])
}

// ------------------------------------------------------------------ types

/// What a provider's document is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderDocKind {
    Document,
    Spreadsheet,
    Presentation,
    Page,
    Design,
}

impl ProviderDocKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderDocKind::Document => "document",
            ProviderDocKind::Spreadsheet => "spreadsheet",
            ProviderDocKind::Presentation => "presentation",
            ProviderDocKind::Page => "page",
            ProviderDocKind::Design => "design",
        }
    }
}

/// A provider's link, read: what it names and where it is shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ParsedProviderDoc {
    /// The provider's id (`google_workspace`), as the deliverable's source
    /// names it.
    pub provider: &'static str,
    /// The product, in words (`Google Docs`).
    pub provider_name: &'static str,
    pub external_id: String,
    pub doc_kind: ProviderDocKind,
    /// The document's own address, rebuilt: never a query or fragment
    /// carried over from the link given.
    pub canonical_url: String,
    /// The address a browser frames to edit it in the person's own session;
    /// none for a document that is never framed.
    pub embed_url: Option<String>,
    /// The address a browser frames to only look at it; none likewise.
    pub preview_url: Option<String>,
    /// The media type a synced copy is kept as.
    pub media_type: &'static str,
    /// A synced copy's file extension (`docx`), none for a link-only one.
    pub extension: Option<&'static str>,
    /// Whether this provider pulls and pushes, or only links.
    pub syncs: bool,
}

/// A document's metadata at its provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProviderDocMeta {
    pub name: String,
    pub media_type: String,
    /// The provider's own version of the document (an ETag).
    pub external_version: String,
    pub web_url: Option<String>,
    pub can_edit: bool,
}

/// A document's bytes as its provider exported them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderSnapshot {
    pub bytes: Vec<u8>,
    pub media_type: String,
    pub external_version: String,
    pub name: String,
    pub summary: String,
    /// The connected account (profile) it was read with, where known.
    pub account: Option<String>,
}

/// Edits sent back: the typed edits made in Pill since the last pull
/// ([`push::edits_of`]), never a file to diff.
#[derive(Clone, Copy, Debug)]
pub struct ProviderPushRequest<'a> {
    pub external_id: &'a str,
    pub doc_kind: ProviderDocKind,
    pub edits: &'a [push::PushEdit],
    /// The provider's version the synced copy was pulled at: pushed only
    /// while the document is still at it.
    pub expected_external_version: &'a str,
}

/// What a push did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProviderPushResult {
    /// The provider's version once pushed.
    pub external_version: String,
    /// How many changes were sent.
    pub applied: usize,
    pub summary: String,
    /// The connected account (profile) it was pushed with, where known.
    #[serde(skip)]
    pub account: Option<String>,
    /// Whether the provider's version said is the one Pill's own write made
    /// (a revision the write named, read again between two equal versions):
    /// else the next pull reads the document again whatever its version.
    #[serde(skip)]
    pub pinned: bool,
}

/// Why a provider's call did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderError {
    /// No account is connected for it, or its sign-in ran out.
    NotConnected(String),
    /// The account may only read it (a Read-only grant, a viewer's share).
    ReadOnlyScope(String),
    /// The provider asked to slow down.
    RateLimited { retry_after_s: Option<u64> },
    /// The document moved past the version the push was made on.
    Conflict { current_version: Option<String> },
    /// Not there, or not this account's to see.
    NotFound(String),
    /// Not something this provider does (a link-only one's sync, a change
    /// a push cannot carry).
    Unsupported(String),
    /// The provider did not answer as it should.
    Unavailable(String),
    /// Asked wrongly.
    Invalid(String),
    /// A push the provider applied whose replies did not say it did what
    /// was meant: no sync point is kept, and the document is pulled again.
    Unverified(String),
}

impl ProviderError {
    pub fn code(&self) -> &'static str {
        match self {
            ProviderError::NotConnected(_) => "not_connected",
            ProviderError::ReadOnlyScope(_) => "read_only_scope",
            ProviderError::RateLimited { .. } => "rate_limited",
            ProviderError::Conflict { .. } => "conflict",
            ProviderError::NotFound(_) => "not_found",
            ProviderError::Unsupported(_) => "unsupported",
            ProviderError::Unavailable(_) => "provider_unavailable",
            ProviderError::Invalid(_) => "invalid_arguments",
            ProviderError::Unverified(_) => "push_unverified",
        }
    }

    pub fn message(&self) -> String {
        match self {
            ProviderError::NotConnected(why) | ProviderError::ReadOnlyScope(why) | ProviderError::NotFound(why) | ProviderError::Unsupported(why) | ProviderError::Unavailable(why) | ProviderError::Invalid(why) | ProviderError::Unverified(why) => why.clone(),
            ProviderError::RateLimited { retry_after_s: Some(s) } => format!("the provider asked to wait {s} s before trying again"),
            ProviderError::RateLimited { retry_after_s: None } => "the provider asked to slow down: try again in a minute".into(),
            ProviderError::Conflict { .. } => "the document changed at its provider since it was last synced: pull it again, then push".into(),
        }
    }

    fn to_tool(&self) -> ToolError {
        let mut error = ToolError::new(self.code(), self.message());
        match self {
            ProviderError::Conflict { current_version } => error = error.with("current_external_version", current_version),
            ProviderError::RateLimited { retry_after_s } => error = error.with("retry_after_s", retry_after_s),
            _ => {}
        }
        error
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

/// Who a provider's call is made for, and in which project: what the
/// credentials hand a token to (an integration's profiles and tiers, the
/// Addendum's user-authorized tasks), never a token for whoever asks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProviderCallCtx {
    /// Who asked: the member, the hub, or a thread.
    pub actor: Option<Actor>,
    /// The deliverable's project, none for work outside projects.
    pub project: Option<ProjectId>,
    /// The connected account (a profile), when more than one is.
    pub account: Option<String>,
}

impl ProviderCallCtx {
    pub fn of(actor: &Actor, project: Option<&ProjectId>) -> ProviderCallCtx {
        ProviderCallCtx { actor: Some(actor.clone()), project: project.cloned(), account: None }
    }
}

/// What a provider let go of for a disconnected account.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ProviderPurged {
    /// Sign-ins (token sets) forgotten.
    pub credentials: usize,
}

// ------------------------------------------------------------ credentials

/// An account's access to a provider, as the hub holds it.
#[derive(Clone, PartialEq, Eq)]
pub struct ProviderToken {
    pub access_token: String,
    /// A Read-only grant (its level, or what the provider granted): nothing
    /// is pushed with it.
    pub read_only: bool,
    /// The scopes the provider granted, where it said them: a push to a
    /// kind of document needs that kind's write scope among them
    /// ([`ProviderToken::may_write`]). None: not limited past `read_only`.
    pub granted: Option<Vec<String>>,
    /// The connected account (an integration's profile id) it is.
    pub account: Option<String>,
}

/// Google's write scope for each kind of document, and Drive's whole one
/// (never asked for by Pill, but a grant that holds it writes every kind).
const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive";

pub fn write_scope(kind: ProviderDocKind) -> Option<&'static str> {
    match kind {
        ProviderDocKind::Document => Some("https://www.googleapis.com/auth/documents"),
        ProviderDocKind::Spreadsheet => Some("https://www.googleapis.com/auth/spreadsheets"),
        ProviderDocKind::Presentation => Some("https://www.googleapis.com/auth/presentations"),
        _ => None,
    }
}

impl ProviderToken {
    /// A token with no scopes said: tests, and a provider that grants none.
    pub fn new(access_token: impl Into<String>, read_only: bool) -> ProviderToken {
        ProviderToken { access_token: access_token.into(), read_only, granted: None, account: None }
    }

    /// Whether a `kind` document may be written with it: not Read-only, and
    /// the kind's write scope granted where scopes were said.
    pub fn may_write(&self, kind: ProviderDocKind) -> bool {
        if self.read_only {
            return false;
        }
        match (&self.granted, write_scope(kind)) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(granted), Some(scope)) => granted.iter().any(|g| g == scope || g == DRIVE_SCOPE),
        }
    }
}

impl std::fmt::Debug for ProviderToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderToken").field("access_token", &"<redacted>").field("read_only", &self.read_only).field("granted", &self.granted).field("account", &self.account).finish()
    }
}

/// Where a provider's access tokens come from: the connected integration's
/// own token sets. Never a token in an answer or a log.
pub trait ProviderCredentials: Send + Sync {
    /// A token for `ctx`'s caller and project at `provider`, or why not.
    fn token<'a>(&'a self, provider: &'a str, ctx: &'a ProviderCallCtx) -> BoxFut<'a, Result<ProviderToken, ProviderError>>;
    /// A token again after the provider refused `stale` (a `401`): renewed
    /// once where it can be (the hub's own renewal, one at a time per
    /// sign-in), else the same.
    fn refresh<'a>(&'a self, provider: &'a str, ctx: &'a ProviderCallCtx, stale: &'a str) -> BoxFut<'a, Result<ProviderToken, ProviderError>> {
        let _ = stale;
        self.token(provider, ctx)
    }
    /// Lets go of an account's sign-in (a disconnect): how many were held.
    fn forget<'a>(&'a self, provider: &'a str, account: Option<&'a str>) -> BoxFut<'a, usize> {
        let _ = (provider, account);
        Box::pin(async { 0 })
    }
}

/// No account connected: a hub with no way to the record's integrations
/// (tests). Every sync says so; links and live views still work. The hub's
/// own are [`hub_credentials::HubProviderCredentials`].
pub struct NoCredentials;

impl ProviderCredentials for NoCredentials {
    fn token<'a>(&'a self, provider: &'a str, _: &'a ProviderCallCtx) -> BoxFut<'a, Result<ProviderToken, ProviderError>> {
        let name = provider_words(provider);
        Box::pin(async move { Err(ProviderError::NotConnected(format!("{name} isn't connected to Pill yet: open it in {name}, or connect it to pull a copy"))) })
    }
}

/// Tokens held in memory by provider (and account): tests, and a hub that
/// is handed a token set by its integration.
#[derive(Default)]
pub struct MemoryCredentials {
    tokens: Mutex<HashMap<(String, String), ProviderToken>>,
}

impl MemoryCredentials {
    pub fn new() -> Arc<MemoryCredentials> {
        Arc::default()
    }

    pub fn set(&self, provider: &str, account: Option<&str>, token: ProviderToken) {
        self.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert((provider.to_owned(), account.unwrap_or_default().to_owned()), token);
    }

    pub fn holds(&self, provider: &str) -> bool {
        self.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keys().any(|(p, _)| p == provider)
    }
}

impl ProviderCredentials for MemoryCredentials {
    fn token<'a>(&'a self, provider: &'a str, ctx: &'a ProviderCallCtx) -> BoxFut<'a, Result<ProviderToken, ProviderError>> {
        let found = self.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&(provider.to_owned(), ctx.account.clone().unwrap_or_default())).cloned();
        let name = provider_words(provider);
        Box::pin(async move { found.ok_or_else(|| ProviderError::NotConnected(format!("{name} isn't connected to Pill yet"))) })
    }

    fn forget<'a>(&'a self, provider: &'a str, account: Option<&'a str>) -> BoxFut<'a, usize> {
        let mut tokens = self.tokens.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = tokens.len();
        tokens.retain(|(p, a), _| !(p == provider && account.is_none_or(|account| a == account)));
        let gone = before - tokens.len();
        Box::pin(async move { gone })
    }
}

/// A provider's id in words, for a message.
fn provider_words(provider: &str) -> &'static str {
    match provider {
        google_workspace::ID => "Google Workspace",
        stub_providers::NOTION => "Notion",
        stub_providers::FIGMA => "Figma",
        crate::integrations::appdrop::INTEGRATION => "AppDrop",
        // A pull request's card (`crate::integrations::git_forge`).
        "github" => "GitHub",
        "gitlab" => "GitLab",
        "forgejo" => "Forgejo",
        "vercel" => "Vercel",
        "cloudflare" => "Cloudflare",
        "netlify" => "Netlify",
        "railway" => "Railway",
        "flyctl" => "Fly.io",
        _ => "That provider",
    }
}

// ----------------------------------------------------------------- provider

/// One cloud provider.
pub trait DeliverableProvider: Send + Sync {
    /// Its id, as a deliverable's source names it (`google_workspace`).
    fn id(&self) -> &'static str;
    /// It in words (`Google Workspace`).
    fn display_name(&self) -> &'static str;
    /// One of its documents' links, read; none for anything else.
    fn parse_url(&self, url: &str) -> Option<ParsedProviderDoc>;
    /// Whether it pulls and pushes (else a link-only passthrough).
    fn syncs(&self) -> bool {
        false
    }
    /// Whether an account is connected now: `Ok` when one is.
    fn connection<'a>(&'a self, ctx: &'a ProviderCallCtx) -> BoxFut<'a, Result<(), ProviderError>> {
        let _ = ctx;
        let name = self.display_name();
        Box::pin(async move { Err(ProviderError::Unsupported(format!("{name} documents open at {name}: Pill links to them"))) })
    }
    /// Whether a `kind` document may be written now (its kind's write
    /// scope granted): `Ok` when it may; as [`Self::connection`] by default.
    fn writable<'a>(&'a self, ctx: &'a ProviderCallCtx, kind: ProviderDocKind) -> BoxFut<'a, Result<(), ProviderError>> {
        let _ = kind;
        self.connection(ctx)
    }
    fn fetch_metadata<'a>(&'a self, ctx: &'a ProviderCallCtx, external_id: &'a str) -> BoxFut<'a, Result<ProviderDocMeta, ProviderError>> {
        let _ = (ctx, external_id);
        Box::pin(async move { Err(self.no_sync()) })
    }
    fn pull_snapshot<'a>(&'a self, ctx: &'a ProviderCallCtx, external_id: &'a str) -> BoxFut<'a, Result<ProviderSnapshot, ProviderError>> {
        let _ = (ctx, external_id);
        Box::pin(async move { Err(self.no_sync()) })
    }
    fn push_revision<'a>(&'a self, ctx: &'a ProviderCallCtx, request: ProviderPushRequest<'a>) -> BoxFut<'a, Result<ProviderPushResult, ProviderError>> {
        let _ = (ctx, request);
        Box::pin(async move { Err(self.no_sync()) })
    }
    /// Lets go of what it holds for a disconnected account.
    fn purge_account<'a>(&'a self, ctx: &'a ProviderCallCtx) -> BoxFut<'a, Result<ProviderPurged, ProviderError>> {
        let _ = ctx;
        Box::pin(async { Ok(ProviderPurged::default()) })
    }
    /// What a link-only provider says to a sync.
    fn no_sync(&self) -> ProviderError {
        let name = self.display_name();
        ProviderError::Unsupported(format!("{name} documents aren't synced into Pill yet: open it in {name}"))
    }
}

/// Whether `url` may be read as a provider's link at all: an absolute
/// `https://` address with a host, no user, no control character or space,
/// within the source's bound. Every provider's parser asks this first.
pub fn safe_link(url: &str) -> Option<&str> {
    let url = url.trim();
    if url.is_empty() || url.len() > pill_proto::DELIVERABLE_EXTERNAL_MOST || url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return None;
    }
    let rest = url.get(..8).filter(|scheme| scheme.eq_ignore_ascii_case("https://")).map(|_| &url[8..])?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    Some(url)
}

/// The host of a link [`safe_link`] let through, lowercased, with no port
/// (a link that names one is none of a provider's).
pub fn host_of(url: &str) -> Option<String> {
    let rest = safe_link(url).and_then(|url| url.get(8..))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains(':') {
        return None;
    }
    Some(authority.to_ascii_lowercase())
}

/// The path of a link [`safe_link`] let through, split on `/`, empty
/// segments dropped; its query and fragment left off.
pub fn path_segments(url: &str) -> Vec<&str> {
    let Some(rest) = safe_link(url).and_then(|url| url.get(8..)) else { return Vec::new() };
    let path = rest.find('/').map_or("", |at| &rest[at..]);
    let path = path.split(['?', '#']).next().unwrap_or_default();
    path.split('/').filter(|s| !s.is_empty()).collect()
}

/// Whether `id` is a provider's document id: letters, digits, `-` and `_`,
/// within `min..=max` characters.
pub fn plain_id(id: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// ----------------------------------------------------------------- registry

/// The providers a hub knows, newest registration of an id winning.
#[derive(Default)]
pub struct ProviderRegistry {
    providers: RwLock<Vec<Arc<dyn DeliverableProvider>>>,
}

impl ProviderRegistry {
    pub fn empty() -> ProviderRegistry {
        ProviderRegistry::default()
    }

    /// Google Workspace through `google`, and Notion's and Figma's links.
    pub fn with_defaults(google: Arc<dyn DeliverableProvider>) -> ProviderRegistry {
        let registry = ProviderRegistry::empty();
        registry.register(google);
        registry.register(Arc::new(stub_providers::NotionProvider));
        registry.register(Arc::new(stub_providers::FigmaProvider));
        registry
    }

    /// Adds a provider, replacing one of the same id.
    pub fn register(&self, provider: Arc<dyn DeliverableProvider>) {
        let mut all = self.providers.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        all.retain(|p| p.id() != provider.id());
        all.push(provider);
    }

    /// A provider by its id, in any case.
    pub fn get(&self, id: &str) -> Option<Arc<dyn DeliverableProvider>> {
        let id = id.trim();
        self.providers.read().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|p| p.id().eq_ignore_ascii_case(id)).cloned()
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.providers.read().unwrap_or_else(std::sync::PoisonError::into_inner).iter().map(|p| p.id()).collect()
    }

    /// A link read by the first provider that knows it; none when it is no
    /// safe `https://` link ([`safe_link`]) or no provider's.
    pub fn parse_url(&self, url: &str) -> Option<ParsedProviderDoc> {
        let url = safe_link(url)?;
        let all = self.providers.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        all.iter().find_map(|p| p.parse_url(url).filter(|parsed| parsed.provider == p.id()))
    }
}

// ------------------------------------------------------------------ service

/// What the last sync of a deliverable did: kept across restarts where
/// the hub keeps them ([`SYNC_STATE_FILE`]), so a conflict is still said
/// after one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    /// `pull`, `push` or `purge`.
    pub direction: String,
    /// `ok`, `unchanged`, `error` or `purged`.
    pub outcome: String,
    pub at: Millis,
    /// Why it failed (`conflict`, `read_only_scope`, …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl SyncState {
    fn new(direction: &str, outcome: &str, at: Millis) -> SyncState {
        SyncState { direction: direction.to_owned(), outcome: outcome.to_owned(), at, code: None, message: None }
    }
}

/// What the hub keeps of its deliverables' syncs: each one's last sync, and
/// the account (an integration's profile) its copy was last synced with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    states: HashMap<DeliverableId, SyncState>,
    #[serde(default)]
    accounts: HashMap<DeliverableId, String>,
    /// Copies whose sync point a push could not pin to its own write (a
    /// Sheet: Google names no revision): read again by the next pull,
    /// whatever version the provider says.
    #[serde(default)]
    reexport: HashSet<DeliverableId>,
    /// The account (an integration's profile) each revision a pull or push
    /// made was synced with, by deliverable: a copy pulled with one profile
    /// and later with another keeps each revision's own, so a profile's
    /// removal lets go of its revisions alone ([`purge_plan`]). A revision
    /// named nowhere here (a Pill edit, a sync with no profile, one kept
    /// before this was) is the deliverable's last account's. Let go with
    /// the revisions it names, and with its deliverable's last sync.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    revision_accounts: HashMap<DeliverableId, HashMap<DeliverableRevisionId, String>>,
    /// The syncs about to commit a revision, by deliverable: each kept (and
    /// written) before its revision is committed, and let go once the
    /// revision's account is kept. A hub stopped between the two leaves the
    /// revision named nowhere in `revision_accounts`; its intent still says
    /// whose it was (the revision it was made on, and its bytes), so a
    /// scoped purge never takes it for the account beneath it, a sibling's
    /// perhaps ([`purge_plan`]). At most [`INTENTS_MOST`] each.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    intents: HashMap<DeliverableId, Vec<SyncIntent>>,
}

/// A sync about to commit its revision ([`Kept::intents`]): the revision it
/// is made on (none: the copy's first), its bytes' hash, and the account it
/// was synced with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SyncIntent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<DeliverableRevisionId>,
    sha256: String,
    account: String,
}

/// The most intents kept for one deliverable: the newest.
const INTENTS_MOST: usize = 8;

/// A synced copy as a scoped purge reads it ([`purge_plan`]): its head,
/// and each revision with the one it was made on (its first parent).
#[derive(Clone, Debug, PartialEq, Eq)]
struct CopyLine {
    deliverable: DeliverableId,
    head: Option<DeliverableRevisionId>,
    revisions: Vec<(DeliverableRevisionId, Option<DeliverableRevisionId>)>,
    /// Each revision's bytes' hash: what a sync's intent names it by.
    sha256: HashMap<DeliverableRevisionId, String>,
}

impl CopyLine {
    fn of(deliverable: &Deliverable, revisions: &[DeliverableRevision]) -> CopyLine {
        let own: Vec<&DeliverableRevision> = revisions.iter().filter(|r| r.deliverable == deliverable.id).collect();
        CopyLine {
            deliverable: deliverable.id.clone(),
            head: deliverable.head_revision.clone(),
            revisions: own.iter().map(|r| (r.id.clone(), r.parents.first().cloned())).collect(),
            sha256: own.iter().map(|r| (r.id.clone(), r.sha256.clone())).collect(),
        }
    }
}

/// What a scoped purge of synced copies lets go of, per deliverable
/// ([`purge_plan`]).
#[derive(Clone, Debug, PartialEq, Eq)]
struct PurgeTarget {
    deliverable: DeliverableId,
    /// The revisions whose bytes and derived assets go.
    revisions: Vec<DeliverableRevisionId>,
    /// Whether the copy itself is let go: its last sync `purged`, no
    /// account and nothing owed (its head went, every revision synced went,
    /// or it was last synced with the account going).
    cleared: bool,
}

/// What a purge of `profile`'s synced copies (none: the whole
/// integration's) takes of `copies`, as `kept` attributes their revisions.
/// The whole integration's takes everything. A profile's takes each
/// revision synced with it, and each Pill edit made on one (the nearest
/// synced revision it was made on names its account); a revision with no
/// synced one beneath it (kept before revisions' accounts were) is the
/// copy's last account's, and with `include_bare` taken where that is none
/// known. Never a revision a sibling profile synced, nor an edit on one: a
/// copy pulled with profile A and later with profile B keeps B's line when
/// A goes, and A's when B does. A synced revision whose account was never
/// kept (the hub stopped once it was committed) is its sync's intent's
/// ([`Kept::intents`]: made on the same revision, of the same bytes), never
/// the account beneath it.
fn purge_plan(kept: &Kept, copies: &[CopyLine], profile: Option<&str>, include_bare: bool) -> Vec<PurgeTarget> {
    let none = HashMap::new();
    let mut out = Vec::new();
    for copy in copies {
        let all: Vec<DeliverableRevisionId> = copy.revisions.iter().map(|(id, _)| id.clone()).collect();
        let Some(target) = profile else {
            out.push(PurgeTarget { deliverable: copy.deliverable.clone(), revisions: all, cleared: true });
            continue;
        };
        let attributed = kept.revision_accounts.get(&copy.deliverable).unwrap_or(&none);
        let parent: HashMap<&DeliverableRevisionId, &DeliverableRevisionId> = copy.revisions.iter().filter_map(|(id, parent)| parent.as_ref().map(|p| (id, p))).collect();
        let intents = kept.intents.get(&copy.deliverable).map(Vec::as_slice).unwrap_or_default();
        // The account a revision was synced with: kept, else its sync's
        // intent's (the newest made on its parent, of its bytes).
        let own = |at: &DeliverableRevisionId| -> Option<String> {
            if let Some(account) = attributed.get(at) {
                return Some(account.clone());
            }
            let sha = copy.sha256.get(at)?;
            let made_on = parent.get(at).map(|p| (*p).clone());
            intents.iter().rev().find(|intent| intent.sha256 == *sha && intent.parent == made_on).map(|intent| intent.account.clone())
        };
        // The copy's last account: a head whose account was never kept is
        // its intent's, the sync after the one kept.
        let intended_head = copy.head.as_ref().filter(|head| !attributed.contains_key(*head)).and_then(own);
        let account = intended_head.as_deref().or_else(|| kept.accounts.get(&copy.deliverable).map(String::as_str));
        let owned = account == Some(target);
        let bare = account.is_none() && include_bare;
        // The account the nearest synced revision at or beneath `id` names.
        let synced_with = |id: &DeliverableRevisionId| -> Option<String> {
            let mut at = id;
            for _ in 0..=copy.revisions.len() {
                if let Some(account) = own(at) {
                    return Some(account);
                }
                at = *parent.get(at)?;
            }
            None
        };
        let taken: Vec<DeliverableRevisionId> = all
            .iter()
            .filter(|revision| match synced_with(revision) {
                Some(by) => by == target,
                None => owned || bare,
            })
            .cloned()
            .collect();
        if taken.is_empty() && !owned {
            continue;
        }
        let head_taken = copy.head.as_ref().is_some_and(|head| taken.contains(head));
        let synced: Vec<&DeliverableRevisionId> = all.iter().filter(|revision| own(revision).is_some()).collect();
        let all_synced = !synced.is_empty() && synced.iter().all(|revision| taken.contains(revision));
        out.push(PurgeTarget { deliverable: copy.deliverable.clone(), revisions: taken, cleared: owned || head_taken || all_synced });
    }
    out
}

/// A provider's copies and all their revisions, as the record has them.
async fn provider_copies(way: &WayIn, provider: &str) -> Result<(Vec<Deliverable>, Vec<DeliverableRevision>), String> {
    let id = provider.to_owned();
    way.record
        .read(move |store| {
            let deliverables: Vec<Deliverable> = store.all::<Deliverable>()?.into_iter().filter(|d| matches!(&d.source, DeliverableSource::Provider { provider, .. } if provider.eq_ignore_ascii_case(&id))).collect();
            let ids: HashSet<DeliverableId> = deliverables.iter().map(|d| d.id.clone()).collect();
            let revisions: Vec<DeliverableRevision> = if ids.is_empty() { Vec::new() } else { store.all::<DeliverableRevision>()?.into_iter().filter(|r| ids.contains(&r.deliverable)).collect() };
            Ok((deliverables, revisions))
        })
        .await
        .map_err(|err| err.to_string())
}

/// What [`ProviderService::purge_for_integration`] let go of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ProviderPurgeReport {
    /// The provider's id (`google_workspace`); none for an integration no
    /// provider stands for.
    pub provider: Option<String>,
    pub deliverables: usize,
    pub snapshots: usize,
    pub derived_assets: usize,
    pub credentials: usize,
}

/// The provider an integration's id stands for.
pub fn provider_of_integration(integration_id: &str) -> Option<&'static str> {
    let id = integration_id.trim();
    (id == hub_credentials::GOOGLE_WORKSPACE_INTEGRATION || id == hub_credentials::GOOGLE_WORKSPACE_MANIFEST).then_some(google_workspace::ID)
}

/// The four calls over the registry.
pub struct ProviderService {
    registry: ProviderRegistry,
    kept: Mutex<Kept>,
    /// Where [`Kept`] is written; none: in memory alone (tests).
    kept_at: Option<PathBuf>,
    /// Moved on by every change to what is kept.
    kept_generation: AtomicU64,
    /// The newest generation written (or tried): writes run on blocking
    /// threads, and an older one never lands over a newer.
    written: Arc<Mutex<u64>>,
    /// One pull, push or purge of a deliverable at a time.
    locks: Mutex<HashMap<DeliverableId, Arc<tokio::sync::Mutex<()>>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkArgs {
    url: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    thread: Option<String>,
    #[serde(default)]
    outcome: Option<String>,
    /// The connected account (a profile's id or slug) to read it with.
    #[serde(default)]
    account: Option<String>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Direction {
    Pull,
    Push,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SyncArgs {
    deliverable: DeliverableId,
    direction: Direction,
    /// Pull over edits made in Pill since the last pull (they stay in the
    /// lineage, under the new head). The member's alone.
    #[serde(default)]
    force: bool,
    /// The connected account (a profile's id or slug) to sync with; else the
    /// one the copy was last synced with, the thread's route, the default.
    #[serde(default)]
    account: Option<String>,
    /// A push's compare-and-set: the provider's version the caller read as
    /// the last pull's (`external_version` of the status). Another is a
    /// conflict, never a newer base to push over.
    #[serde(default)]
    expected_external_version: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusArgs {
    deliverable: DeliverableId,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PurgeArgs {
    #[serde(default)]
    deliverable: Option<DeliverableId>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    account: Option<String>,
}

fn parse<T: serde::de::DeserializeOwned>(tool: &str, args: Value) -> Result<T, ToolError> {
    let args = if args.is_null() { json!({}) } else { args };
    crate::tool_args::from_args(args).map_err(|err| ToolError::new("invalid_arguments", format!("the arguments of `{tool}`: {err}")))
}

/// A deliverable's provider, its document id there, and its link read.
type ProviderOf = (Arc<dyn DeliverableProvider>, String, Option<ParsedProviderDoc>);

/// A deliverable and its revisions as the record has them, once the caller
/// was let see it.
struct Seen {
    deliverable: Deliverable,
    head: Option<DeliverableRevision>,
    /// The newest revision on the head's line holding the bytes last
    /// pulled ([`sync_marker`]).
    synced: Option<DeliverableRevision>,
}

impl Seen {
    /// Edits made in Pill since the last pull: a head that is not the
    /// bytes pulled.
    fn local_changes(&self) -> bool {
        match (&self.head, self.deliverable.external_version.as_deref().and_then(read_marker)) {
            (Some(head), Some((_, sha))) => head.sha256 != sha,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    /// The provider's version last pulled.
    fn provider_version(&self) -> Option<&str> {
        self.deliverable.external_version.as_deref().and_then(read_marker).map(|(version, _)| version)
    }
}

/// Whether `actor` is the member (or the hub): who alone may let go of, or
/// pull over, edits made in Pill.
fn is_member(actor: &Actor) -> bool {
    matches!(actor, Actor::Member { .. } | Actor::Hub)
}

impl ProviderService {
    /// One whose syncs are kept in memory alone.
    pub fn new(registry: ProviderRegistry) -> Arc<ProviderService> {
        Arc::new(ProviderService { registry, kept: Mutex::default(), kept_at: None, kept_generation: AtomicU64::new(0), written: Arc::default(), locks: Mutex::default() })
    }

    /// One whose syncs are kept in `data` ([`SYNC_STATE_FILE`]), read back
    /// from what an earlier run kept there.
    pub fn keeping(registry: ProviderRegistry, data: &Path) -> Arc<ProviderService> {
        let at = data.join(SYNC_STATE_FILE);
        let kept = match std::fs::read(&at) {
            Ok(bytes) => serde_json::from_slice::<Kept>(&bytes).unwrap_or_else(|err| {
                eprintln!("pill-hub: cloud documents' last syncs ({}) do not read: starting from none ({err})", at.display());
                Kept::default()
            }),
            Err(_) => Kept::default(),
        };
        Arc::new(ProviderService { registry, kept: Mutex::new(kept), kept_at: Some(at), kept_generation: AtomicU64::new(0), written: Arc::default(), locks: Mutex::default() })
    }

    /// The hub's own: Google Workspace over its hosted MCP servers, with
    /// the connected integration's sign-ins (`credentials`), its syncs kept
    /// in `data` where given.
    pub fn for_hub(trusted: &[std::path::PathBuf], credentials: Arc<dyn ProviderCredentials>, data: Option<&Path>) -> Arc<ProviderService> {
        let google: Arc<dyn DeliverableProvider> = match crate::remote_mcp::HyperTransport::public(trusted) {
            Ok(transport) => Arc::new(google_workspace::GoogleWorkspaceProvider::new(transport.with_response_most(google_workspace::EXPORT_RESPONSE_MOST).with_within(google_workspace::EXPORT_WITHIN), credentials)),
            Err(why) => {
                eprintln!("pill-hub: Google Workspace documents link but do not sync: no TLS client ({why})");
                Arc::new(google_workspace::GoogleWorkspaceProvider::new(Unreachable, credentials))
            }
        };
        let registry = ProviderRegistry::with_defaults(google);
        match data {
            Some(data) => ProviderService::keeping(registry, data),
            None => ProviderService::new(registry),
        }
    }

    pub fn registry(&self) -> &ProviderRegistry {
        &self.registry
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A deliverable's last sync, as kept.
    pub fn state_of(&self, deliverable: &DeliverableId) -> Option<SyncState> {
        self.kept().states.get(deliverable).cloned()
    }

    /// The account a deliverable's copy was last synced with.
    pub fn account_of(&self, deliverable: &DeliverableId) -> Option<String> {
        self.kept().accounts.get(deliverable).cloned()
    }

    /// Whether the next pull of a copy reads it again whatever the
    /// provider's version ([`Kept::reexport`]).
    fn reexport_owed(&self, deliverable: &DeliverableId) -> bool {
        self.kept().reexport.contains(deliverable)
    }

    fn note(&self, deliverable: &DeliverableId, state: SyncState) {
        self.change(|kept| {
            kept.states.insert(deliverable.clone(), state);
        });
    }

    /// A sync that landed, in one change: its state, the account its copy
    /// (and the revision it made) was synced with (none: not known), and
    /// whether the next pull reads it again.
    fn settle(&self, deliverable: &DeliverableId, revision: Option<&DeliverableRevisionId>, state: SyncState, account: Option<&str>, reexport: bool) {
        self.change(|kept| {
            kept.states.insert(deliverable.clone(), state);
            match account {
                Some(account) => kept.accounts.insert(deliverable.clone(), account.to_owned()),
                None => kept.accounts.remove(deliverable),
            };
            if let (Some(revision), Some(account)) = (revision, account) {
                kept.revision_accounts.entry(deliverable.clone()).or_default().insert(revision.clone(), account.to_owned());
            }
            if reexport {
                kept.reexport.insert(deliverable.clone());
            } else {
                kept.reexport.remove(deliverable);
            }
        });
    }

    /// A sync about to commit its revision, made on `parent` of bytes
    /// `sha256` with `account` (none known: nothing to keep), kept and
    /// written before it is ([`Kept::intents`]).
    async fn intend(&self, deliverable: &DeliverableId, parent: Option<&DeliverableRevisionId>, sha256: &str, account: Option<&str>) {
        let Some(account) = account else { return };
        self.change(|kept| {
            let intents = kept.intents.entry(deliverable.clone()).or_default();
            intents.retain(|intent| !(intent.parent.as_ref() == parent && intent.sha256 == sha256));
            intents.push(SyncIntent { parent: parent.cloned(), sha256: sha256.to_owned(), account: account.to_owned() });
            let over = intents.len().saturating_sub(INTENTS_MOST);
            intents.drain(..over);
        });
        if self.kept_at.is_some() {
            self.flush().await;
        }
    }

    /// A sync's intent let go ([`Self::intend`]): its revision's account
    /// kept ([`Self::settle`]), or its revision never committed.
    fn let_go_intent(&self, deliverable: &DeliverableId, parent: Option<&DeliverableRevisionId>, sha256: &str) {
        self.change(|kept| {
            if let Some(intents) = kept.intents.get_mut(deliverable) {
                intents.retain(|intent| !(intent.parent.as_ref() == parent && intent.sha256 == sha256));
                if intents.is_empty() {
                    kept.intents.remove(deliverable);
                }
            }
        });
    }

    /// Copies let go, in one change: each one's last sync `purged`, no
    /// account and nothing owed, and no revision's account kept.
    fn purged_all(&self, deliverables: &[Deliverable], at: Millis) {
        self.change(|kept| {
            for deliverable in deliverables {
                kept.states.insert(deliverable.id.clone(), SyncState::new("purge", "purged", at));
                kept.accounts.remove(&deliverable.id);
                kept.reexport.remove(&deliverable.id);
                kept.revision_accounts.remove(&deliverable.id);
                kept.intents.remove(&deliverable.id);
            }
        });
    }

    /// A scoped purge's copies let go, in one change ([`purge_plan`]): the
    /// revisions taken no longer named an account; a copy cleared, its
    /// last sync `purged`, no account and nothing owed.
    fn purged_scoped(&self, targets: &[PurgeTarget], at: Millis) {
        self.change(|kept| {
            for target in targets {
                if let Some(accounts) = kept.revision_accounts.get_mut(&target.deliverable) {
                    for revision in &target.revisions {
                        accounts.remove(revision);
                    }
                    if accounts.is_empty() {
                        kept.revision_accounts.remove(&target.deliverable);
                    }
                }
                if target.cleared {
                    kept.states.insert(target.deliverable.clone(), SyncState::new("purge", "purged", at));
                    kept.accounts.remove(&target.deliverable);
                    kept.reexport.remove(&target.deliverable);
                    kept.intents.remove(&target.deliverable);
                }
            }
        });
    }

    /// The call's context for a deliverable: the account named, else the
    /// one its copy was last synced with (the thread's route and the
    /// default are the credentials' to pick when neither is).
    fn ctx_for(&self, actor: &Actor, deliverable: &Deliverable, named: Option<&str>) -> ProviderCallCtx {
        let named = named.map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
        ProviderCallCtx { account: named.or_else(|| self.account_of(&deliverable.id)), ..ProviderCallCtx::of(actor, deliverable.project.as_ref()) }
    }

    /// `change` made to what is kept, then written whole where it is kept,
    /// on a blocking thread: to a file beside it, flushed, then renamed
    /// over it, so a crash leaves the one before or this one, never half of
    /// one; an older write never lands over a newer. A write that fails is
    /// said and the change is kept in memory.
    fn change(&self, change: impl FnOnce(&mut Kept)) {
        let (snapshot, generation) = {
            let mut kept = self.kept();
            change(&mut kept);
            if kept.states.len() > SYNC_STATES_MOST {
                let mut by_age: Vec<(Millis, DeliverableId)> = kept.states.iter().map(|(id, state)| (state.at, id.clone())).collect();
                by_age.sort();
                let over = kept.states.len() - SYNC_STATES_MOST;
                for (_, id) in by_age.into_iter().take(over) {
                    kept.states.remove(&id);
                    kept.accounts.remove(&id);
                    kept.reexport.remove(&id);
                    kept.revision_accounts.remove(&id);
                    kept.intents.remove(&id);
                }
            }
            // Numbered under the lock: the order of generations is the
            // order of changes.
            (kept.clone(), self.kept_generation.fetch_add(1, Ordering::SeqCst) + 1)
        };
        let Some(at) = self.kept_at.clone() else { return };
        let written = self.written.clone();
        let write = move || {
            let mut last = written.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if generation <= *last {
                return;
            }
            if let Err(err) = write_atomically(&at, &snapshot) {
                eprintln!("pill-hub: cloud documents' last syncs could not be kept in {}: {err}", at.display());
            }
            *last = generation;
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn_blocking(write);
            }
            Err(_) => write(),
        }
    }

    /// Waits (a few seconds at most) until every change made so far is
    /// written where it is kept.
    pub async fn flush(&self) {
        let target = self.kept_generation.load(Ordering::SeqCst);
        for _ in 0..2_000 {
            if *self.written.lock().unwrap_or_else(std::sync::PoisonError::into_inner) >= target {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    /// The lock one deliverable's pulls, pushes and purges take, made on first use;
    /// one no call holds is dropped the next time any is taken.
    fn lock_of(&self, deliverable: &DeliverableId) -> Arc<tokio::sync::Mutex<()>> {
        let mut all = self.locks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        all.retain(|_, lock| Arc::strong_count(lock) > 1);
        all.entry(deliverable.clone()).or_default().clone()
    }

    /// The specs of the four tools.
    pub fn specs() -> Vec<ToolSpec> {
        let compact = crate::tools::compact_schema;
        let deliverable = json!({ "type": "string", "pattern": "^del_", "description": "The deliverable's id (`del_…`)." });
        vec![
            ToolSpec {
                name: LINK.to_owned(),
                description: "Register a Google Docs, Sheets or Slides link (or a Notion page or Figma file, link only) as a deliverable. Nothing is copied until it is pulled with `deliverable_provider_sync`.".to_owned(),
                input: compact(json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "The document's https:// link." },
                        "name": { "type": "string", "description": "Its name in Pill; default the provider's title." },
                        "project": { "type": "string", "description": "The project (`prj_…`); default the thread's own." },
                        "thread": { "type": "string", "description": "The thread it is for (`thr_…`)." },
                        "outcome": { "type": "string", "description": "The outcome it serves (`out_…`)." },
                    },
                    "required": ["url"],
                })),
                label: Some("Link a cloud document".to_owned()),
                reads: false,
            },
            ToolSpec {
                name: SYNC.to_owned(),
                description: "Pull a provider deliverable into Pill as a new revision, or push accepted typed edits (cells, paragraph or shape text) back to Google in one batch while the pulled version still holds. Pull refuses over unpushed edits unless a person passes `force`; push refuses whole-file saves or newer remote versions.".to_owned(),
                input: compact(json!({
                    "type": "object",
                    "properties": {
                        "deliverable": deliverable,
                        "direction": { "type": "string", "enum": ["pull", "push"] },
                        "force": { "type": "boolean", "description": "Pull over edits made in Pill (kept in the history). A person's alone." },
                        "expected_external_version": { "type": "string", "description": "Push only while the last pull's version is this one (`external_version` of the status)." },
                    },
                    "required": ["deliverable", "direction"],
                })),
                label: Some("Sync a cloud document".to_owned()),
                reads: false,
            },
            ToolSpec {
                name: STATUS.to_owned(),
                description: "A provider deliverable's sync state: provider, whether it is connected, the version last pulled, the synced revision, edits made in Pill since, and its links.".to_owned(),
                input: compact(json!({ "type": "object", "properties": { "deliverable": deliverable }, "required": ["deliverable"] })),
                label: Some("Cloud document status".to_owned()),
                reads: true,
            },
            ToolSpec {
                name: PURGE.to_owned(),
                description: "Remove a provider deliverable's copies in Pill, every edit made on them, and everything derived from them (the link stays), as when an account is disconnected. A person's alone: a thread is refused, and asks them.".to_owned(),
                input: compact(json!({ "type": "object", "properties": { "deliverable": deliverable }, "required": ["deliverable"] })),
                label: Some("Remove synced copies".to_owned()),
                reads: false,
            },
        ]
    }

    /// One call of a tool (or of the app's read standing for it) as
    /// `actor`: its answer, or a refusal.
    pub async fn call(&self, way: &WayIn, actor: &Actor, tool: &str, args: Value) -> Result<Value, ToolError> {
        if WRITES.contains(&tool) {
            only_writer(way, actor).await?;
        }
        match tool {
            LINK => Box::pin(self.link(way, actor, parse(tool, args)?)).await,
            SYNC => {
                let asked: SyncArgs = parse(tool, args)?;
                match asked.direction {
                    Direction::Pull => Box::pin(self.pull(way, actor, &asked)).await,
                    Direction::Push => Box::pin(self.push(way, actor, &asked)).await,
                }
            }
            STATUS => {
                let asked: StatusArgs = parse(tool, args)?;
                self.status(way, actor, &asked.deliverable).await
            }
            PURGE => Box::pin(self.purge(way, actor, parse(tool, args)?)).await,
            other => Err(ToolError::new("unknown_tool", format!("`{other}` is not a provider tool"))),
        }
    }

    // --------------------------------------------------------------- link

    async fn link(&self, way: &WayIn, actor: &Actor, asked: LinkArgs) -> Result<Value, ToolError> {
        let parsed = self.registry.parse_url(&asked.url).ok_or_else(|| ToolError::new("invalid_url", "that is not a Google Docs, Sheets or Slides link (or a Notion or Figma one) Pill opens: an https:// link to the document itself"))?;
        let provider = self.registry.get(parsed.provider).ok_or_else(|| ToolError::new("invalid_url", "no provider opens that link"))?;
        let project = match asked.project.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            Some(named) => ProjectId::parse(named).ok(),
            // Registered under the thread's own project when none is named:
            // its credentials are asked for that one.
            None => match actor {
                Actor::Thread { thread } => {
                    let id = thread.clone();
                    way.record.read(move |store| Ok(store.find::<pill_proto::Thread>(id.as_str())?.and_then(|row| row.project))).await.ok().flatten()
                }
                _ => None,
            },
        };
        let ctx = ProviderCallCtx { account: asked.account.as_deref().map(str::trim).filter(|a| !a.is_empty()).map(str::to_owned), ..ProviderCallCtx::of(actor, project.as_ref()) };
        // Its title where an account is connected; the link is registered
        // either way. Its version is set by a pull alone.
        let meta = if parsed.syncs { provider.fetch_metadata(&ctx, &parsed.external_id).await.ok() } else { None };
        let given = asked.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        let mut name = given.map(str::to_owned).or_else(|| meta.as_ref().map(|m| m.name.trim().to_owned()).filter(|n| !n.is_empty())).unwrap_or_else(|| default_name(&parsed));
        if let Some(ext) = parsed.extension {
            if !name.to_ascii_lowercase().ends_with(&format!(".{ext}")) {
                name = format!("{name}.{ext}");
            }
        }
        name = name.chars().take(pill_proto::DELIVERABLE_NAME_MOST).collect();
        let mut args = json!({
            "name": name,
            "media_type": parsed.media_type,
            "source": { "kind": "provider", "provider": parsed.provider, "external_id": parsed.external_id, "url": parsed.canonical_url },
        });
        for (key, value) in [("project", &asked.project), ("thread", &asked.thread), ("outcome", &asked.outcome)] {
            if let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                args[key] = json!(value);
            }
        }
        let applied = Box::pin(way.send(actor.clone(), None, "deliverable.register", args, Vec::new())).await.map_err(crate::deliverables::rejected)?;
        let (deliverable, created) = match applied.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, created, .. } } => (deliverable, created),
            other => return Err(ToolError::new("refused", format!("the record answered {other:?}"))),
        };
        let connection = if parsed.syncs { connection_word(provider.connection(&ctx).await) } else { "link_only" };
        Ok(json!({
            "deliverable": deliverable,
            "created": created,
            "name": name,
            "provider": parsed.provider,
            "provider_name": parsed.provider_name,
            "doc_kind": parsed.doc_kind,
            "open_url": parsed.canonical_url,
            "embed_url": parsed.embed_url,
            "preview_url": parsed.preview_url,
            "syncs": parsed.syncs,
            "connection": connection,
            "connected": connection == "connected",
            "can_pull": connection == "connected" || connection == "read_only",
            "hint": if parsed.syncs { pull_hint(parsed.provider_name) } else { link_hint(parsed.provider_name) },
        }))
    }

    // ------------------------------------------------------------ reading

    /// The deliverable as `actor` sees it, its head and its sync point; a
    /// provider's alone.
    async fn seen(way: &WayIn, actor: &Actor, id: &DeliverableId) -> Result<Seen, ToolError> {
        let (who, id) = (actor.clone(), id.clone());
        way.record
            .read(move |store| {
                if let Err(err) = store.deliverables_read(&who, "deliverables.get", json!({ "deliverable": id })) {
                    return Ok(Err(crate::deliverables::store_error(err)));
                }
                let Some(deliverable) = store.find::<Deliverable>(id.as_str())? else {
                    return Ok(Err(ToolError::new("not_found", format!("deliverable {id} is not there"))));
                };
                if !matches!(deliverable.source, DeliverableSource::Provider { .. }) {
                    return Ok(Err(ToolError::new("not_a_provider_document", format!("{id} is not a provider's document: its bytes are in Pill already"))));
                }
                let head = match &deliverable.head_revision {
                    Some(head) => store.find::<DeliverableRevision>(head.as_str())?,
                    None => None,
                };
                let pulled = deliverable.external_version.as_deref().and_then(read_marker).map(|(_, sha)| sha.to_owned());
                let mut synced = None;
                let mut at = head.clone();
                for _ in 0..LINEAGE_MOST {
                    let (Some(revision), Some(sha)) = (at, pulled.as_deref()) else { break };
                    if revision.state == RevisionState::Committed && revision.sha256 == sha {
                        synced = Some(revision);
                        break;
                    }
                    at = match revision.parents.first() {
                        Some(parent) => store.find::<DeliverableRevision>(parent.as_str())?.filter(|p| p.deliverable == deliverable.id),
                        None => None,
                    };
                }
                Ok(Ok(Seen { deliverable, head, synced }))
            })
            .await
            .map_err(|err| ToolError::new("record_unread", err.to_string()))?
    }

    fn provider_of(&self, deliverable: &Deliverable) -> Result<ProviderOf, ToolError> {
        let DeliverableSource::Provider { provider, external_id, url } = &deliverable.source else {
            return Err(ToolError::new("not_a_provider_document", "not a provider's document"));
        };
        let found = self.registry.get(provider).ok_or_else(|| ToolError::new("unknown_provider", format!("this hub does not know the provider `{provider}`")))?;
        let parsed = url.as_deref().and_then(|url| self.registry.parse_url(url)).filter(|p| p.provider == found.id() && p.external_id == *external_id);
        Ok((found, external_id.clone(), parsed))
    }

    // --------------------------------------------------------------- pull

    async fn pull(&self, way: &WayIn, actor: &Actor, asked: &SyncArgs) -> Result<Value, ToolError> {
        let lock = self.lock_of(&asked.deliverable);
        let _pulling = lock.lock().await;
        let seen = Self::seen(way, actor, &asked.deliverable).await?;
        let local = seen.local_changes();
        let Seen { deliverable, head, .. } = seen;
        if deliverable.archived {
            return Err(ToolError::new("archived", "the deliverable is archived"));
        }
        let (provider, external_id, parsed) = self.provider_of(&deliverable)?;
        let provider_name = parsed.as_ref().map_or(provider.display_name(), |p| p.provider_name);
        if local && !asked.force {
            return Err(ToolError::new("local_changes", "there are edits in Pill since the last pull: pulling would put the provider's version over them (they stay in the revision history). A person pulls over them with `force`").with("head_revision", &deliverable.head_revision));
        }
        if local && !is_member(actor) {
            return Err(ToolError::new("member_only", "only a person pulls over edits made in Pill: ask them to, or propose on the copy instead"));
        }
        let ctx = self.ctx_for(actor, &deliverable, asked.account.as_deref());
        let snapshot = match provider.pull_snapshot(&ctx, &external_id).await {
            Ok(snapshot) => snapshot,
            Err(err) => return Err(self.failed(&deliverable.id, "pull", err)),
        };
        // The document is still the kind its link named: a Sheet's id under
        // a Docs link is never kept as a document.
        if snapshot.media_type.split(';').next().unwrap_or_default().trim() != deliverable.media_type.split(';').next().unwrap_or_default().trim() {
            return Err(self.failed(&deliverable.id, "pull", ProviderError::Invalid(format!("the link names a {} but the provider holds a {}: link it again with its own link", deliverable.media_type, snapshot.media_type))));
        }
        if snapshot.bytes.len() as u64 > BYTES_MOST {
            return Err(self.failed(&deliverable.id, "pull", ProviderError::Unsupported(format!("the document is over {} MiB as a file", BYTES_MOST >> 20))));
        }
        let sha256 = pill_proto::sha256_hex(&snapshot.bytes);
        // Nothing new at the provider and the copy still kept: no revision.
        if let (Some(head), Some((version, pulled))) = (&head, deliverable.external_version.as_deref().and_then(read_marker)) {
            // Not when a push left its sync point unpinned: read again once.
            if !local && version == snapshot.external_version && head.sha256 == pulled && !self.reexport_owed(&deliverable.id) && kept(way, head).await {
                self.note(&deliverable.id, SyncState::new("pull", "unchanged", crate::now_ms()));
                return Ok(json!({ "outcome": "unchanged", "deliverable": deliverable.id, "head_revision": head.id, "external_version": version }));
            }
        }
        let summary = clipped(&format!("{PULLED}{provider_name}"), &snapshot.summary);
        let attachment = crate::deliverables::keep_new(way, &snapshot.bytes, &deliverable.name, &deliverable.media_type, deliverable.project.as_ref()).await.map_err(|err| ToolError::new("not_kept", err.to_string()))?;
        let mut args = json!({
            "deliverable": deliverable.id,
            "state": RevisionState::Committed,
            "content_ref": RevisionContentRef::Attachment { attachment: attachment.clone() },
            "sha256": sha256,
            "byte_size": snapshot.bytes.len(),
            "summary": summary,
            "external_version": sync_marker(&snapshot.external_version, &sha256),
        });
        if let Some(head) = &head {
            args["expect_head"] = json!(head.id);
            args["parents"] = json!([head.id]);
        }
        // Whose the revision is, kept before it is committed.
        let made_on = head.as_ref().map(|head| head.id.clone());
        self.intend(&deliverable.id, made_on.as_ref(), &sha256, snapshot.account.as_deref()).await;
        let revision = match Box::pin(way.send(actor.clone(), None, "deliverable.commit_revision", args, Vec::new())).await {
            Ok(applied) => revision_of(&applied.output),
            Err(refused) => {
                self.let_go_intent(&deliverable.id, made_on.as_ref(), &sha256);
                crate::deliverables::forget_kept(way, &attachment).await;
                return Err(crate::deliverables::rejected(refused));
            }
        };
        self.settle(&deliverable.id, revision.as_ref().map(|r| &r.0), SyncState::new("pull", "ok", crate::now_ms()), snapshot.account.as_deref(), false);
        if revision.is_some() {
            self.let_go_intent(&deliverable.id, made_on.as_ref(), &sha256);
        }
        Ok(json!({
            "outcome": "pulled",
            "deliverable": deliverable.id,
            "revision_id": revision.as_ref().map(|r| &r.0),
            "seq": revision.as_ref().map(|r| r.1),
            "head_revision": revision.as_ref().map(|r| &r.0),
            "sha256": sha256,
            "byte_size": snapshot.bytes.len(),
            "media_type": snapshot.media_type,
            "external_version": snapshot.external_version,
            "replaced_local_edits": local,
        }))
    }

    /// A sync that failed, kept as the last sync's state and said as a
    /// tool's refusal.
    fn failed(&self, deliverable: &DeliverableId, direction: &'static str, err: ProviderError) -> ToolError {
        // Its code alone is kept: a refusal's words may quote the document.
        self.note(deliverable, SyncState { code: Some(err.code().to_owned()), ..SyncState::new(direction, "error", crate::now_ms()) });
        err.to_tool()
    }

    // --------------------------------------------------------------- push

    /// The revisions since the sync point, as the record has them
    /// ([`push::pending_chain`]).
    async fn chain(way: &WayIn, head: &DeliverableRevision, synced: &DeliverableRevision) -> Result<Vec<push::Pending>, push::Blocked> {
        let (head, synced) = (head.clone(), synced.clone());
        way.record.read(move |store| Ok(push::pending_chain(&head, &synced, |id| store.find::<DeliverableRevision>(id.as_str()).ok().flatten()))).await.unwrap_or(Err(push::Blocked::NoBase))
    }

    /// The typed edits made in Pill since the last pull, sent to the
    /// provider in one batch while it is still at the version pulled
    /// ([`DeliverableProvider::push_revision`]); then the head is kept as a
    /// file of the hub's own and committed as the new sync point. Refused,
    /// with nothing sent, for anything else than typed edits the provider
    /// takes as meant ([`push`]); a document moved on at the provider is a
    /// conflict, kept as the last sync's state until a pull, push or purge.
    async fn push(&self, way: &WayIn, actor: &Actor, asked: &SyncArgs) -> Result<Value, ToolError> {
        let lock = self.lock_of(&asked.deliverable);
        let _pushing = lock.lock().await;
        let seen = Self::seen(way, actor, &asked.deliverable).await?;
        let base_version = seen.provider_version().map(str::to_owned);
        let Seen { deliverable, head, synced } = seen;
        if deliverable.archived {
            return Err(ToolError::new("archived", "the deliverable is archived"));
        }
        if asked.force {
            return Err(ToolError::new("invalid_arguments", "`force` is a pull's: a push never goes over the provider's newer version"));
        }
        let (provider, external_id, parsed) = self.provider_of(&deliverable)?;
        if !provider.syncs() {
            return Err(provider.no_sync().to_tool());
        }
        let provider_name = parsed.as_ref().map_or(provider.display_name(), |p| p.provider_name);
        // The caller's compare-and-set: the version it read as the last
        // pull's, never a newer one to push over.
        if let Some(expected) = asked.expected_external_version.as_deref() {
            if Some(expected.trim()) != base_version.as_deref() {
                return Err(ProviderError::Conflict { current_version: base_version }.to_tool());
            }
        }
        let (Some(head), Some(base_version)) = (head, base_version) else {
            return Err(ToolError::new("nothing_pulled", pull_hint(provider_name)).with("hint_tool", SYNC));
        };
        let Some(synced) = synced else { return Err(self.failed(&deliverable.id, "push", push::Blocked::NoBase.error())) };
        if head.id == synced.id || head.sha256 == synced.sha256 {
            return Ok(json!({ "outcome": "nothing_to_push", "deliverable": deliverable.id, "head_revision": head.id, "external_version": base_version, "applied": 0 }));
        }
        let Some(kind) = parsed.as_ref().map(|p| p.doc_kind) else {
            return Err(self.failed(&deliverable.id, "push", ProviderError::Invalid("the deliverable's link no longer reads as its provider's: link it again".into())));
        };
        let pending = match Self::chain(way, &head, &synced).await.and_then(|pending| push::check_ops(kind, &pending).map(|()| pending)) {
            Ok(pending) => pending,
            Err(blocked) => return Err(self.failed(&deliverable.id, "push", blocked.error())),
        };
        // Both sides' bytes, each replayed and checked against its hash.
        let unread = |what: &str, why: String| ProviderError::Unsupported(format!("{what} can't be read ({why}): Pull latest first"));
        let synced_bytes = match crate::deliverables::materialized(way, &way.record, &deliverable, synced.clone()).await {
            Ok(bytes) => bytes,
            Err(why) => return Err(self.failed(&deliverable.id, "push", unread("the copy last pulled", why))),
        };
        let head_bytes = match crate::deliverables::materialized(way, &way.record, &deliverable, head.clone()).await {
            Ok(bytes) => bytes,
            Err(why) => return Err(self.failed(&deliverable.id, "push", unread("the edits made in Pill", why))),
        };
        let planned = tokio::task::spawn_blocking(move || push::plan(kind, &pending, &synced_bytes, &head_bytes).map(|edits| (edits, head_bytes))).await.map_err(|err| ToolError::new("push_failed", err.to_string()))?;
        let (edits, head_bytes) = match planned {
            Ok(planned) => planned,
            Err(err) => return Err(self.failed(&deliverable.id, "push", err)),
        };
        if edits.is_empty() {
            return Err(self.failed(&deliverable.id, "push", ProviderError::Unsupported("the edits made in Pill since the last pull are none Google can be sent: nothing was pushed. Make the change in Google, then Pull latest".into())));
        }
        let ctx = self.ctx_for(actor, &deliverable, asked.account.as_deref());
        let request = ProviderPushRequest { external_id: &external_id, doc_kind: kind, edits: &edits, expected_external_version: &base_version };
        let pushed = match provider.push_revision(&ctx, request).await {
            Ok(pushed) => pushed,
            Err(err) => return Err(self.failed(&deliverable.id, "push", err)),
        };
        // The head, kept as a file of the hub's own: the new sync point.
        let summary = clipped(&format!("Pushed to {provider_name}"), &pushed.summary);
        let attachment = match crate::deliverables::keep_new(way, &head_bytes, &deliverable.name, &deliverable.media_type, deliverable.project.as_ref()).await {
            Ok(attachment) => attachment,
            Err(err) => return Err(self.failed(&deliverable.id, "push", ProviderError::Unverified(format!("{provider_name} took the edits but the copy could not be kept ({err}): Pull latest")))),
        };
        let args = json!({
            "deliverable": deliverable.id,
            "state": RevisionState::Committed,
            "content_ref": RevisionContentRef::Attachment { attachment: attachment.clone() },
            "sha256": head.sha256,
            "byte_size": head_bytes.len(),
            "summary": summary,
            "external_version": sync_marker(&pushed.external_version, &head.sha256),
            "expect_head": head.id,
            "parents": [head.id],
        });
        // Whose the revision is, kept before it is committed.
        self.intend(&deliverable.id, Some(&head.id), &head.sha256, pushed.account.as_deref()).await;
        let revision = match Box::pin(way.send(actor.clone(), None, "deliverable.commit_revision", args, Vec::new())).await {
            Ok(applied) => revision_of(&applied.output),
            Err(refused) => {
                self.let_go_intent(&deliverable.id, Some(&head.id), &head.sha256);
                crate::deliverables::forget_kept(way, &attachment).await;
                let said = crate::deliverables::rejected(refused).message;
                return Err(self.failed(&deliverable.id, "push", ProviderError::Unverified(format!("{provider_name} took the edits but Pill could not mark them pushed ({said}): Pull latest"))));
            }
        };
        self.settle(&deliverable.id, revision.as_ref().map(|r| &r.0), SyncState::new("push", "ok", crate::now_ms()), pushed.account.as_deref(), !pushed.pinned);
        if revision.is_some() {
            self.let_go_intent(&deliverable.id, Some(&head.id), &head.sha256);
        }
        Ok(json!({
            "outcome": "pushed",
            "deliverable": deliverable.id,
            "revision_id": revision.as_ref().map(|r| &r.0),
            "seq": revision.as_ref().map(|r| r.1),
            "head_revision": revision.as_ref().map(|r| &r.0),
            "sha256": head.sha256,
            "external_version": pushed.external_version,
            "applied": pushed.applied,
            "summary": pushed.summary,
            "pinned": pushed.pinned,
        }))
    }

    // ------------------------------------------------------------- status

    async fn status(&self, way: &WayIn, actor: &Actor, id: &DeliverableId) -> Result<Value, ToolError> {
        let seen = Self::seen(way, actor, id).await?;
        let local = seen.local_changes();
        let version = seen.provider_version().map(str::to_owned);
        let Seen { deliverable, head, synced } = seen;
        let (provider, external_id, parsed) = self.provider_of(&deliverable)?;
        let provider_name = parsed.as_ref().map_or(provider.display_name(), |p| p.provider_name);
        let ctx = self.ctx_for(actor, &deliverable, None);
        let (connection, said) = if !provider.syncs() {
            ("link_only", None)
        } else {
            let found = provider.connection(&ctx).await;
            let said = found.as_ref().err().map(ProviderError::message);
            (connection_word(found), said)
        };
        let snapshot = match &head {
            None => "none",
            Some(head) if kept(way, head).await => "kept",
            Some(_) => "purged",
        };
        let last = self.state_of(&deliverable.id);
        // Edits made in Pill: pushed only when connected for writing, the
        // copy kept, and every edit one the provider takes (said in a few
        // words when not).
        let blocked: Option<String> = if !local {
            None
        } else {
            match (connection, snapshot) {
                ("link_only", _) => Some("Link only".into()),
                ("read_only", _) => Some("Read-only grant".into()),
                ("not_connected", _) => Some("Not connected".into()),
                ("unavailable", _) => Some("Provider unavailable".into()),
                (_, "purged" | "none") => Some("Copy removed".into()),
                _ => match (&head, &synced, parsed.as_ref().map(|p| p.doc_kind)) {
                    (Some(head), Some(synced), Some(kind)) => match Self::chain(way, head, synced).await.and_then(|pending| push::check_ops(kind, &pending)) {
                        Err(blocked) => Some(blocked.words()),
                        // Connected for writing, but not this kind of document.
                        Ok(()) => provider.writable(&ctx, kind).await.err().map(|_| "Write scope missing".to_owned()),
                    },
                    _ => Some(push::Blocked::NoBase.words()),
                },
            }
        };
        let can_push = local && blocked.is_none();
        let hint = match (snapshot, connection) {
            (_, "link_only") => link_hint(provider_name),
            ("none" | "purged", _) => pull_hint(provider_name),
            _ if can_push => format!("Edits in Pill not pushed to {provider_name} yet"),
            _ if local => format!("Edits in Pill stay in Pill: make them in {provider_name} to keep them there"),
            _ => format!("A copy of {provider_name}'s version"),
        };
        Ok(json!({
            "deliverable": deliverable.id,
            "name": deliverable.name,
            "provider": provider.id(),
            "provider_name": provider_name,
            "external_id": external_id,
            "doc_kind": parsed.as_ref().map(|p| p.doc_kind),
            "open_url": parsed.as_ref().map(|p| &p.canonical_url),
            "embed_url": parsed.as_ref().and_then(|p| p.embed_url.as_ref()),
            "preview_url": parsed.as_ref().and_then(|p| p.preview_url.as_ref()),
            "syncs": provider.syncs(),
            "connection": connection,
            "connected": connection == "connected",
            "can_pull": connection == "connected" || connection == "read_only",
            "can_push": can_push,
            "push_blocked_reason": blocked,
            "connection_message": said,
            "external_version": version,
            "head_revision": deliverable.head_revision,
            "head_seq": head.as_ref().map(|h| h.seq),
            "synced_revision": synced.as_ref().map(|s| &s.id),
            "synced_seq": synced.as_ref().map(|s| s.seq),
            "local_changes": local,
            "snapshot": snapshot,
            "last_sync": last,
            "hint": hint,
        }))
    }

    // -------------------------------------------------------------- purge

    async fn purge(&self, way: &WayIn, actor: &Actor, asked: PurgeArgs) -> Result<Value, ToolError> {
        let ctx = ProviderCallCtx { actor: Some(actor.clone()), project: None, account: asked.account.clone() };
        // A purge lets go of every revision's bytes, edits made in Pill among
        // them (those pulled over stay in the history until now): a person's
        // act alone, as a disconnect is.
        if !is_member(actor) {
            return Err(ToolError::new("member_only", "removing copies (and every edit made in Pill on them) is a person's to do: ask them to"));
        }
        let mut held = Vec::new();
        let (targets, provider): (Vec<Deliverable>, Option<Arc<dyn DeliverableProvider>>) = match (&asked.deliverable, &asked.provider) {
            (Some(id), _) => {
                // Its pulls wait for the purge (and it for them), the
                // deliverable read again under the lock.
                held.push(self.lock_of(id).lock_owned().await);
                (vec![Self::seen(way, actor, id).await?.deliverable], None)
            }
            (None, Some(provider)) => {
                let found = self.registry.get(provider).ok_or_else(|| ToolError::new("unknown_provider", format!("this hub does not know the provider `{provider}`")))?;
                let id = found.id().to_owned();
                let all = way
                    .record
                    .read(move |store| Ok(store.all::<Deliverable>()?.into_iter().filter(|d| matches!(&d.source, DeliverableSource::Provider { provider, .. } if provider.eq_ignore_ascii_case(&id))).collect::<Vec<_>>()))
                    .await
                    .map_err(|err| ToolError::new("record_unread", err.to_string()))?;
                (all, Some(found))
            }
            (None, None) => return Err(ToolError::new("invalid_arguments", "name the `deliverable`, or (the member) the `provider` whose synced copies go")),
        };
        // Each deliverable's pulls wait for its purge, and its purge for them,
        // taken in one order (by id) so two purges never wait on each other.
        let mut targets = targets;
        targets.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
        if asked.deliverable.is_none() {
            for deliverable in &targets {
                held.push(self.lock_of(&deliverable.id).lock_owned().await);
            }
        }
        let ids: HashSet<DeliverableId> = targets.iter().map(|d| d.id.clone()).collect();
        let revisions = way
            .record
            .read(move |store| Ok(store.all::<DeliverableRevision>()?.into_iter().filter(|r| ids.contains(&r.deliverable)).collect::<Vec<_>>()))
            .await
            .map_err(|err| ToolError::new("record_unread", err.to_string()))?;
        let (snapshots, derived) = forget_revisions(way, &revisions).await;
        let purged = match &provider {
            Some(provider) => provider.purge_account(&ctx).await.map_err(|err| err.to_tool())?,
            None => ProviderPurged::default(),
        };
        drop(held);
        let now = crate::now_ms();
        self.purged_all(&targets, now);
        Ok(json!({
            "outcome": "purged",
            "deliverables": targets.len(),
            "snapshots": snapshots,
            "derived_assets": derived,
            "credentials": purged.credentials,
        }))
    }

    /// The copies of the provider `integration_id` stands for let go, as its
    /// connection is disconnected (`profile_id` none: every copy, whole) or
    /// one of its profiles removed or signed out (the revisions synced with
    /// that profile, and those no account is known for where the copy was
    /// last synced with it, or with `include_bare` with none: never a
    /// sibling profile's, [`purge_plan`]): the kept snapshots, the bytes and
    /// every asset derived from those revisions, as [`ProviderService::purge`]
    /// does, and the provider's own hold on the account; the link stays. A
    /// copy whose head (or every synced revision) went is let go as a whole.
    /// Run by retention on disconnect/profile removal/secret clear/plugin
    /// removal (or directly for a non-retention provider integration), once
    /// the sign-in is let go. An integration no provider stands for lets go
    /// of nothing.
    pub async fn purge_for_integration(&self, way: &WayIn, integration_id: &str, profile_id: Option<&str>, include_bare: bool) -> Result<ProviderPurgeReport, String> {
        let Some(provider) = provider_of_integration(integration_id) else { return Ok(ProviderPurgeReport::default()) };
        // Every copy of the provider waits for the purge (and it for its
        // pulls), taken in one order (by id); then read again under the locks.
        let (mut all, _) = provider_copies(way, provider).await?;
        all.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
        let mut held = Vec::with_capacity(all.len());
        for deliverable in &all {
            held.push(self.lock_of(&deliverable.id).lock_owned().await);
        }
        let locked: HashSet<DeliverableId> = all.into_iter().map(|d| d.id).collect();
        let (deliverables, revisions) = provider_copies(way, provider).await?;
        let mut copies: Vec<CopyLine> = deliverables.iter().filter(|d| locked.contains(&d.id)).map(|d| CopyLine::of(d, &revisions)).collect();
        copies.sort_by(|a, b| a.deliverable.as_str().cmp(b.deliverable.as_str()));
        let targets = {
            let kept = self.kept();
            purge_plan(&kept, &copies, profile_id, include_bare)
        };
        let taken: HashSet<&DeliverableRevisionId> = targets.iter().flat_map(|t| t.revisions.iter()).collect();
        let going: Vec<DeliverableRevision> = revisions.iter().filter(|r| taken.contains(&r.id)).cloned().collect();
        let (snapshots, derived) = forget_revisions(way, &going).await;
        // And the provider's own hold on the account (its sign-in, already let
        // go by a disconnect: then none), never needing a live token.
        let credentials = match self.registry.get(provider) {
            Some(found) => found.purge_account(&ProviderCallCtx { actor: Some(Actor::Hub), project: None, account: profile_id.map(str::to_owned) }).await.map_err(|err| err.message())?.credentials,
            None => 0,
        };
        let now = crate::now_ms();
        self.purged_scoped(&targets, now);
        drop(held);
        Ok(ProviderPurgeReport { provider: Some(provider.to_owned()), deliverables: targets.len(), snapshots, derived_assets: derived, credentials })
    }

    /// Assets derived from synced revisions made [`DERIVED_TTL_MS`] ago or
    /// more (by the hub's clock), let go however lately they were read: how
    /// many. Run by the hub every [`SWEEP_EVERY`].
    pub async fn sweep(&self, way: &WayIn) -> usize {
        if way.derived_assets().is_none() {
            return 0;
        }
        let before = way.clock.now() - DERIVED_TTL_MS;
        let revisions = way
            .record
            .read(move |store| {
                let providers: HashSet<DeliverableId> = store.all::<Deliverable>()?.into_iter().filter(|d| matches!(d.source, DeliverableSource::Provider { .. })).map(|d| d.id).collect();
                if providers.is_empty() {
                    return Ok(Vec::new());
                }
                Ok(store.all::<DeliverableRevision>()?.into_iter().filter(|r| providers.contains(&r.deliverable) && r.created_at <= before).collect::<Vec<_>>())
            })
            .await
            .unwrap_or_default();
        if revisions.is_empty() {
            return 0;
        }
        forget_derived(way, &revisions).await
    }
}

/// `kept` written to `at` whole: to a file beside it, flushed, then renamed
/// over it (and the folder flushed, where it can be).
fn write_atomically(at: &Path, kept: &Kept) -> std::io::Result<()> {
    use std::io::Write as _;
    let bytes = serde_json::to_vec(kept).map_err(std::io::Error::other)?;
    let beside = at.with_extension("json.tmp");
    {
        let mut file = std::fs::File::create(&beside)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&beside, at)?;
    if let Some(folder) = at.parent() {
        if let Ok(folder) = std::fs::File::open(folder) {
            let _ = folder.sync_all();
        }
    }
    Ok(())
}

/// A connection's state in one word.
fn connection_word(found: Result<(), ProviderError>) -> &'static str {
    match found {
        Ok(()) => "connected",
        Err(ProviderError::ReadOnlyScope(_)) => "read_only",
        Err(ProviderError::NotConnected(_)) => "not_connected",
        Err(_) => "unavailable",
    }
}

/// Whether a revision's bytes are still kept (a copy not purged): a kept
/// file's, or an inline patch's stored revision beneath it.
async fn kept(way: &WayIn, revision: &DeliverableRevision) -> bool {
    let mut at = revision.clone();
    for _ in 0..=crate::deliverables::PATCH_CHAIN_MOST {
        match &at.content_ref {
            RevisionContentRef::Attachment { attachment } => {
                let (stores, attachment) = (crate::deliverables::stores_of(way), attachment.clone());
                return tokio::task::spawn_blocking(move || crate::attachments::recall(&stores.uploads, &attachment).is_some()).await.unwrap_or(false);
            }
            RevisionContentRef::InlinePatch { .. } => {
                let Some(parent) = at.parents.first().cloned() else { return false };
                match way.record.read(move |store| store.find::<DeliverableRevision>(parent.as_str())).await {
                    Ok(Some(found)) => at = found,
                    _ => return false,
                }
            }
            RevisionContentRef::NodeSnapshot { .. } => return true,
        }
    }
    false
}

/// The deliverable's first `n` characters of a summary: `head`, then the
/// provider's words, within a revision summary's bound.
fn clipped(head: &str, said: &str) -> String {
    let said = said.trim();
    let whole = if said.is_empty() { head.to_owned() } else { format!("{head}: {said}") };
    whole.chars().take(pill_proto::REVISION_SUMMARY_MOST).collect()
}

fn default_name(parsed: &ParsedProviderDoc) -> String {
    match parsed.doc_kind {
        ProviderDocKind::Document => "Google Doc",
        ProviderDocKind::Spreadsheet => "Google Sheet",
        ProviderDocKind::Presentation => "Google Slides deck",
        ProviderDocKind::Page => "Notion page",
        ProviderDocKind::Design => "Figma file",
    }
    .to_owned()
}

/// The revision a commit made, and its number.
fn revision_of(output: &Output) -> Option<(DeliverableRevisionId, u64)> {
    match output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, seq, .. } } => Some((revision.clone(), *seq)),
        _ => None,
    }
}

/// `revisions`' kept snapshots and derived assets let go: how many of
/// each. Each snapshot is held alone until it is gone
/// ([`crate::deliverables::hold_alone`]), one at a time: a command that names
/// it lands before, or finds it gone.
async fn forget_revisions(way: &WayIn, revisions: &[DeliverableRevision]) -> (usize, usize) {
    let attachments: Vec<pill_proto::AttachmentId> = revisions
        .iter()
        .filter_map(|r| match &r.content_ref {
            RevisionContentRef::Attachment { attachment } => Some(attachment.clone()),
            _ => None,
        })
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let stores = crate::deliverables::stores_of(way);
    let mut snapshots = 0;
    for attachment in attachments {
        let alone = crate::deliverables::hold_alone(&attachment).await;
        let uploads = stores.uploads.clone();
        let gone = tokio::task::spawn_blocking(move || {
            let kept = crate::attachments::recall(&uploads, &attachment).is_some();
            if kept {
                crate::attachments::forget(&uploads, &attachment);
            }
            drop(alone);
            kept
        });
        snapshots += usize::from(gone.await.unwrap_or(false));
    }
    // The stream's shared bytes of these revisions go with their tickets'
    // short lives; the derived cache now.
    (snapshots, forget_derived(way, revisions).await)
}

async fn forget_derived(way: &WayIn, revisions: &[DeliverableRevision]) -> usize {
    let Some(cache) = way.derived_assets().cloned() else { return 0 };
    let names: HashSet<String> = revisions.iter().map(|r| r.id.to_string()).collect();
    tokio::task::spawn_blocking(move || cache.forget_revisions(&names)).await.unwrap_or(0)
}

/// Refuses a thread that only reads (or a contact's conversation) a call
/// that changes something; the member and the hub pass.
async fn only_writer(way: &WayIn, actor: &Actor) -> Result<(), ToolError> {
    match actor {
        Actor::Member { .. } | Actor::Hub => Ok(()),
        Actor::Thread { thread } => {
            if crate::deliverables::thread_only_reads(&way.record, thread).await? {
                return Err(ToolError::new("read_only", "this thread only reads: it may look at a cloud document's status, never link, sync or remove one"));
            }
            Ok(())
        }
        _ => Err(ToolError::new("not_allowed", "only the member, the hub or a thread works on deliverables")),
    }
}

/// A transport that reaches nothing: a hub with no TLS client.
struct Unreachable;

impl crate::remote_mcp::Transport for Unreachable {
    async fn send(&self, _: crate::remote_mcp::HttpRequest) -> Result<crate::remote_mcp::HttpResponse, String> {
        Err("this hub has no TLS client to reach Google with".into())
    }
}

/// The member's app's reads (`deliverables.provider_*`): the tools' own
/// answers, as the member.
pub async fn read(way: &WayIn, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    if !matches!(actor, Actor::Member { .. }) {
        return Err(format!("`{name}` is the member's app's"));
    }
    let tool = tool_of_read(name).ok_or_else(|| format!("`{name}` is not a provider read"))?;
    way.deliverable_providers().call(way, actor, tool, args).await.map_err(|err| err.to_json().to_string())
}

/// A thread's call of one of the tools: its answer, or its refusal, as
/// JSON text, and whether that is about its arguments.
pub async fn call_as_thread(way: &WayIn, thread: &ThreadId, tool: &str, args: Value) -> (String, Option<String>, bool) {
    let actor = Actor::Thread { thread: thread.clone() };
    match way.deliverable_providers().call(way, &actor, tool, args).await {
        Ok(mut answer) => {
            crate::deliverables::fit(&mut answer);
            (answer.to_string(), None, false)
        }
        Err(err) => (String::new(), Some(err.to_json().to_string()), err.arguments_wrong()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_https_with_a_host_and_nothing_hidden() {
        assert!(safe_link("https://docs.google.com/document/d/abc/edit").is_some());
        for bad in ["http://docs.google.com/document/d/abc", "javascript:alert(1)", "data:text/html,x", "https://", "https://user@docs.google.com/x", "https://docs.google.com/a b", "https://docs.google.com/\u{0}", "https:\\\\evil", " ftp://x"] {
            assert!(safe_link(bad).is_none(), "{bad}");
        }
        assert_eq!(host_of("https://Docs.Google.com/x"), Some("docs.google.com".into()));
        assert_eq!(host_of("https://docs.google.com:8443/x"), None);
        assert_eq!(path_segments("https://h/a//b/?q=1#f"), vec!["a", "b"]);
        assert!(plain_id("1AbC-_x9", 4, 10) && !plain_id("a/b", 1, 10) && !plain_id("abc", 4, 10));
    }

    /// A provider that parses `https://example.notion.test/<id>` links and
    /// does nothing else: a new provider plugs in by registering alone.
    struct Plain;

    impl DeliverableProvider for Plain {
        fn id(&self) -> &'static str {
            "plain"
        }
        fn display_name(&self) -> &'static str {
            "Plain"
        }
        fn parse_url(&self, url: &str) -> Option<ParsedProviderDoc> {
            let id = path_segments(url).first().copied().filter(|id| host_of(url).as_deref() == Some("plain.example") && plain_id(id, 4, 64))?;
            Some(ParsedProviderDoc {
                provider: "plain",
                provider_name: "Plain",
                external_id: id.to_owned(),
                doc_kind: ProviderDocKind::Page,
                canonical_url: format!("https://plain.example/{id}"),
                embed_url: None,
                preview_url: None,
                media_type: "text/html",
                extension: None,
                syncs: false,
            })
        }
    }

    #[test]
    fn a_registry_takes_a_new_provider_and_replaces_one_by_its_id() {
        let registry = ProviderRegistry::empty();
        registry.register(Arc::new(Plain));
        assert_eq!(registry.parse_url("https://plain.example/abcd1234").map(|p| p.external_id), Some("abcd1234".into()));
        assert!(registry.parse_url("http://plain.example/abcd1234").is_none());
        assert!(registry.get("PLAIN").is_some());
        registry.register(Arc::new(Plain));
        assert_eq!(registry.ids(), vec!["plain"]);
        // Its source is a plain `Provider` one: checked by the record as it is.
        let source = DeliverableSource::Provider { provider: "plain".into(), external_id: "abcd1234".into(), url: Some("https://plain.example/abcd1234".into()) };
        assert!(source.check().is_ok());
    }

    #[tokio::test]
    async fn a_link_only_provider_says_so_and_no_credentials_say_not_connected() {
        let plain = Plain;
        let ctx = ProviderCallCtx::default();
        assert!(matches!(plain.pull_snapshot(&ctx, "abcd").await, Err(ProviderError::Unsupported(_))));
        assert!(matches!(plain.connection(&ctx).await, Err(ProviderError::Unsupported(_))));
        let none = NoCredentials;
        let ctx = ProviderCallCtx::default();
        assert!(matches!(none.token(google_workspace::ID, &ctx).await, Err(ProviderError::NotConnected(_))));
        let memory = MemoryCredentials::new();
        memory.set(google_workspace::ID, None, ProviderToken::new("t", false));
        assert!(memory.token(google_workspace::ID, &ctx).await.is_ok());
        assert_eq!(memory.forget(google_workspace::ID, None).await, 1);
        assert!(!memory.holds(google_workspace::ID));
    }

    /// A purge's snapshot a command on its way names is let go of only once
    /// that command is done.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_purge_waits_for_a_command_that_names_a_snapshot() {
        let _one = crate::deliverables::FILES_HELD_IN_TESTS.lock().await;
        let dir = std::env::temp_dir().join(format!("pill-hub-purge-held-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let (way, me) = (hub.way.clone(), Actor::Member { member: owner });
        let uploads = crate::deliverables::stores_of(&way).uploads;
        let file = crate::deliverables::keep_new(&way, b"# Plan\n", "plan.md", "text/markdown", None).await.unwrap();
        let made = Box::pin(way.send(me.clone(), None, "deliverable.register", json!({ "name": "Plan.md", "media_type": "text/markdown", "source": { "kind": "artifact", "attachment": file } }), Vec::new())).await.unwrap();
        let Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } = made.output else { panic!("{:?}", made.output) };
        let commit = json!({ "deliverable": deliverable, "content_ref": { "kind": "attachment", "attachment": file }, "sha256": pill_proto::sha256_hex(b"# Plan\n"), "byte_size": 7, "summary": "As it was" });
        Box::pin(way.send(me, None, "deliverable.commit_revision", commit, Vec::new())).await.unwrap();
        let revisions = way.record.read(|store| store.all::<DeliverableRevision>()).await.unwrap();
        assert_eq!(revisions.len(), 1);
        let held = crate::deliverables::hold_kept(std::slice::from_ref(&file)).await;
        let purging = tokio::spawn({
            let way = way.clone();
            async move { forget_revisions(&way, &revisions).await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(!purging.is_finished() && crate::attachments::recall(&uploads, &file).is_some(), "it waits for the command");
        drop(held);
        assert_eq!(purging.await.unwrap().0, 1);
        assert!(crate::attachments::recall(&uploads, &file).is_none(), "then lets go");
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn ids(n: Millis) -> (DeliverableId, Vec<DeliverableRevisionId>) {
        let mut idgen = pill_proto::IdGen::new();
        let deliverable: DeliverableId = idgen.id(n * 100);
        (deliverable, (1..=5).map(|i| idgen.id(n * 100 + i)).collect())
    }

    /// A line of revisions, each made on the one before.
    fn line(deliverable: &DeliverableId, revisions: &[DeliverableRevisionId]) -> CopyLine {
        CopyLine {
            deliverable: deliverable.clone(),
            head: revisions.last().cloned(),
            revisions: revisions.iter().enumerate().map(|(i, id)| (id.clone(), i.checked_sub(1).map(|p| revisions[p].clone()))).collect(),
            sha256: revisions.iter().enumerate().map(|(i, id)| (id.clone(), format!("{i:064x}"))).collect(),
        }
    }

    fn synced(kept: &mut Kept, deliverable: &DeliverableId, revision: &DeliverableRevisionId, account: &str) {
        kept.accounts.insert(deliverable.clone(), account.to_owned());
        kept.revision_accounts.entry(deliverable.clone()).or_default().insert(revision.clone(), account.to_owned());
        kept.states.insert(deliverable.clone(), SyncState::new("pull", "ok", 1));
    }

    fn taken<'a>(plan: &'a [PurgeTarget], deliverable: &DeliverableId) -> Option<&'a PurgeTarget> {
        plan.iter().find(|t| &t.deliverable == deliverable)
    }

    /// Two profiles, A and B: a copy synced with A alone, one with B
    /// alone, and one pulled with A (its first revision, then a Pill edit on
    /// it) and later with B (its third, then an edit on that). A's removal
    /// takes A's copy and A's line of the mixed one, never B's; B's the
    /// other way round. Each copy is let go whole only when its head (or
    /// every synced revision) went.
    #[test]
    fn a_profiles_purge_takes_its_own_revisions_never_a_siblings_even_in_one_copy() {
        let (a, b) = ("ipf_a", "ipf_b");
        let (only_a, ra) = ids(1);
        let (only_b, rb) = ids(2);
        let (mixed, rm) = ids(3);
        let mut kept = Kept::default();
        synced(&mut kept, &only_a, &ra[0], a);
        synced(&mut kept, &only_b, &rb[0], b);
        synced(&mut kept, &mixed, &rm[0], a);
        synced(&mut kept, &mixed, &rm[2], b);
        let copies = vec![line(&only_a, &ra[..2]), line(&only_b, &rb[..1]), line(&mixed, &rm[..4])];

        let plan = purge_plan(&kept, &copies, Some(a), false);
        assert_eq!(taken(&plan, &only_a).map(|t| (t.revisions.clone(), t.cleared)), Some((ra[..2].to_vec(), true)), "A's copy, its edit with it");
        assert!(taken(&plan, &only_b).is_none(), "B's copy untouched");
        assert_eq!(taken(&plan, &mixed).map(|t| (t.revisions.clone(), t.cleared)), Some((rm[..2].to_vec(), false)), "A's line of the mixed copy; B's head stays");

        let plan = purge_plan(&kept, &copies, Some(b), false);
        assert!(taken(&plan, &only_a).is_none(), "A's copy untouched");
        assert_eq!(taken(&plan, &only_b).map(|t| (t.revisions.clone(), t.cleared)), Some((rb[..1].to_vec(), true)));
        assert_eq!(taken(&plan, &mixed).map(|t| (t.revisions.clone(), t.cleared)), Some((rm[2..4].to_vec(), true)), "B's line, its head with it: the copy goes; A's revisions stay");

        // The whole integration's: everything.
        let plan = purge_plan(&kept, &copies, None, false);
        assert_eq!(plan.len(), 3);
        assert!(plan.iter().all(|t| t.cleared) && taken(&plan, &mixed).unwrap().revisions == rm[..4]);
    }

    /// A copy synced before revisions' accounts were kept is its last
    /// account's whole; one no account is known for goes only with a
    /// profile's purge that takes the bare calls.
    #[test]
    fn a_copy_with_no_revisions_account_is_its_last_accounts_or_the_bare_ones() {
        let (old, ro) = ids(4);
        let (unknown, ru) = ids(5);
        let mut kept = Kept::default();
        kept.accounts.insert(old.clone(), "ipf_a".into());
        let copies = vec![line(&old, &ro[..2]), line(&unknown, &ru[..1])];
        let plan = purge_plan(&kept, &copies, Some("ipf_a"), false);
        assert_eq!(taken(&plan, &old).map(|t| (t.revisions.clone(), t.cleared)), Some((ro[..2].to_vec(), true)));
        assert!(taken(&plan, &unknown).is_none(), "not a secondary profile's");
        assert!(purge_plan(&kept, &copies, Some("ipf_b"), false).is_empty());
        let plan = purge_plan(&kept, &copies, Some("ipf_b"), true);
        assert_eq!(plan.iter().map(|t| t.deliverable.clone()).collect::<Vec<_>>(), vec![unknown.clone()], "the bare ones: only the copy no account is known for");
    }

    /// What a scoped purge took is let go of in what is kept: the revisions'
    /// accounts, and a copy cleared whole; a copy kept keeps its account and
    /// last sync. An evicted copy's revisions' accounts go with it.
    #[test]
    fn a_scoped_purge_and_an_eviction_let_go_of_the_revisions_accounts() {
        let service = ProviderService::new(ProviderRegistry::empty());
        let (mixed, rm) = ids(6);
        service.settle(&mixed, Some(&rm[0]), SyncState::new("pull", "ok", 1), Some("ipf_a"), false);
        service.settle(&mixed, Some(&rm[1]), SyncState::new("pull", "ok", 2), Some("ipf_b"), false);
        service.settle(&mixed, None, SyncState::new("pull", "unchanged", 3), Some("ipf_b"), false);
        assert_eq!(service.kept().revision_accounts[&mixed].len(), 2);
        let plan = {
            let kept = service.kept();
            purge_plan(&kept, &[line(&mixed, &rm[..2])], Some("ipf_a"), false)
        };
        service.purged_scoped(&plan, 4);
        {
            let kept = service.kept();
            assert_eq!(kept.revision_accounts[&mixed].keys().cloned().collect::<Vec<_>>(), vec![rm[1].clone()]);
            assert_eq!((kept.accounts.get(&mixed).map(String::as_str), kept.states[&mixed].outcome.as_str()), (Some("ipf_b"), "unchanged"), "B's copy kept");
        }
        let plan = {
            let kept = service.kept();
            purge_plan(&kept, &[line(&mixed, &rm[..2])], Some("ipf_b"), false)
        };
        service.purged_scoped(&plan, 5);
        {
            let kept = service.kept();
            assert!(!kept.revision_accounts.contains_key(&mixed) && !kept.accounts.contains_key(&mixed));
            assert_eq!(kept.states[&mixed].outcome, "purged");
        }
        // Evicted past the most kept: its revisions' accounts with it.
        service.settle(&mixed, Some(&rm[2]), SyncState::new("pull", "ok", 0), Some("ipf_a"), false);
        service.change(|kept| {
            for i in 0..SYNC_STATES_MOST as Millis {
                kept.states.insert(pill_proto::IdGen::new().id(1_000_000 + i), SyncState::new("pull", "ok", 10 + i));
            }
        });
        assert!(!service.kept().revision_accounts.contains_key(&mixed), "evicted, oldest first");
        // Kept across a restart, and read by one kept before it was.
        let old: Kept = serde_json::from_value(json!({ "states": {}, "accounts": {} })).unwrap();
        assert!(old.revision_accounts.is_empty());
    }

    /// A hub stopped once a sync's revision was committed, before its
    /// account was kept (`itm_01MACXARGXH7THYBHXBFM2J4QQ`): the revision is
    /// its sync's intent's (made on the same revision, of the same bytes),
    /// never the account beneath it, a sibling's. Without the intent it
    /// would have been. An intent of other bytes, or made on another
    /// revision, names nothing; one is let go once its account is kept, and
    /// with its copy; at most [`INTENTS_MOST`] are kept.
    #[tokio::test]
    async fn a_revision_committed_before_its_account_was_kept_is_its_intents() {
        let service = ProviderService::new(ProviderRegistry::empty());
        let (mixed, rm) = ids(7);
        let copy = line(&mixed, &rm[..2]);
        service.settle(&mixed, Some(&rm[0]), SyncState::new("pull", "ok", 1), Some("ipf_a"), false);
        // Pulled with B on A's revision: its intent kept, its revision
        // committed, and the hub stopped before its account was.
        let sha = copy.sha256[&rm[1]].clone();
        service.intend(&mixed, Some(&rm[0]), &sha, Some("ipf_b")).await;
        service.intend(&mixed, Some(&rm[0]), "f".repeat(64).as_str(), Some("ipf_c")).await;
        service.intend(&mixed, None, &sha, Some("ipf_c")).await;
        service.intend(&mixed, Some(&rm[0]), &sha, None).await;

        let kept = service.kept().clone();
        let plan = purge_plan(&kept, std::slice::from_ref(&copy), Some("ipf_a"), false);
        assert_eq!(taken(&plan, &mixed).map(|t| (t.revisions.clone(), t.cleared)), Some((rm[..1].to_vec(), false)), "A's removal takes A's revision alone; B's head stays");
        let plan = purge_plan(&kept, std::slice::from_ref(&copy), Some("ipf_b"), false);
        assert_eq!(taken(&plan, &mixed).map(|t| (t.revisions.clone(), t.cleared)), Some((rm[1..2].to_vec(), true)), "B's takes its own, its head with it");
        assert!(purge_plan(&kept, std::slice::from_ref(&copy), Some("ipf_c"), false).is_empty(), "an intent of other bytes, or on another revision, names nothing");
        let mut forgotten = kept.clone();
        forgotten.intents.clear();
        let plan = purge_plan(&forgotten, std::slice::from_ref(&copy), Some("ipf_a"), false);
        assert_eq!(taken(&plan, &mixed).map(|t| t.revisions.clone()), Some(rm[..2].to_vec()), "with no intent it was taken for the account beneath it");

        // Its account kept at last: its intent goes, the others stay.
        service.settle(&mixed, Some(&rm[1]), SyncState::new("pull", "ok", 2), Some("ipf_b"), false);
        service.let_go_intent(&mixed, Some(&rm[0]), &sha);
        assert_eq!(service.kept().intents[&mixed].len(), 2);
        for n in 0..(INTENTS_MOST as u64 + 3) {
            service.intend(&mixed, Some(&rm[1]), &format!("{n:064x}"), Some("ipf_b")).await;
        }
        let newest = service.kept().intents[&mixed].clone();
        assert_eq!(newest.len(), INTENTS_MOST, "the newest alone");
        assert_eq!(newest.last().map(|intent| intent.sha256.clone()), Some(format!("{:064x}", INTENTS_MOST as u64 + 2)));
        // Let go with its copy.
        service.purged_scoped(&[PurgeTarget { deliverable: mixed.clone(), revisions: rm[..2].to_vec(), cleared: true }], 3);
        assert!(!service.kept().intents.contains_key(&mixed));
        // Read by one kept before intents were.
        let old: Kept = serde_json::from_value(json!({ "states": {}, "accounts": {} })).unwrap();
        assert!(old.intents.is_empty());
    }

    #[test]
    fn a_token_never_shows_in_debug() {
        let token = ProviderToken::new("ya29.secret", true);
        assert!(!format!("{token:?}").contains("ya29"));
    }

    #[test]
    fn a_sync_marker_names_the_version_and_the_bytes_and_nothing_else_reads_as_one() {
        let sha = "a".repeat(64);
        let marker = sync_marker("\"v3\"", &sha);
        assert_eq!(read_marker(&marker), Some(("\"v3\"", sha.as_str())));
        assert_eq!(read_marker("v@x@y"), None);
        assert_eq!(read_marker(&format!("@{sha}")), None);
        assert_eq!(read_marker("\"v3\""), None);
        // A version with an @ of its own keeps it: the sha is after the last.
        assert_eq!(read_marker(&format!("a@b@{sha}")), Some(("a@b", sha.as_str())));
        assert!(marker.chars().count() <= pill_proto::DELIVERABLE_VERSION_MOST);
    }

    #[test]
    fn only_the_sync_writes_its_summaries_and_link_only_providers_say_open() {
        assert!(reserved_summary("Pulled from Google Docs") && reserved_summary("  Pushed to Google") && !reserved_summary("Revenue pulled from Q3"));
        assert!(no_copy_hint(google_workspace::ID).starts_with("Pull a copy from Google"));
        assert_eq!(no_copy_hint(stub_providers::NOTION), "Open it in Notion: Pill links to it");
        assert_eq!(no_copy_hint(stub_providers::FIGMA), "Open it in Figma: Pill links to it");
        // Nothing but a safe link is sliced.
        assert_eq!(host_of("ab"), None);
        assert!(path_segments("é").is_empty());
    }

    #[test]
    fn google_workspace_is_named_by_its_catalog_id_or_its_manifests() {
        assert_eq!(provider_of_integration("google-workspace"), Some(google_workspace::ID));
        assert_eq!(provider_of_integration("dev.pill.google-workspace"), Some(google_workspace::ID));
        assert_eq!(provider_of_integration("better-stack"), None);
        // The catalog's id is the one the record and the key store name.
        assert_eq!(crate::integrations::catalog_id(hub_credentials::GOOGLE_WORKSPACE_MANIFEST, "google-workspace"), hub_credentials::GOOGLE_WORKSPACE_INTEGRATION);
        assert!(crate::integrations::catalog().get(hub_credentials::GOOGLE_WORKSPACE_INTEGRATION).is_some(), "a built-in");
    }

    #[test]
    fn the_apps_provider_reads_are_the_hubs() {
        assert_eq!(pill_proto::reads::PROVIDER_READS, READS);
        assert!(READS.iter().all(|r| pill_proto::reads::APP_ONLY_READS.contains(r)));
    }

    #[test]
    fn reads_stand_for_their_tools() {
        for (read, tool) in READS.iter().zip(TOOLS) {
            assert_eq!(tool_of_read(read), Some(tool));
        }
        assert_eq!(tool_of_read("deliverables.get"), None);
        assert!(WRITES.iter().all(|w| TOOLS.contains(w)) && !WRITES.contains(&STATUS));
    }

    /// Arguments refused say where in them, and what was sent cut and made
    /// plain.
    #[test]
    fn arguments_refused_are_said_short_and_plain() {
        for sent in ["x".repeat(100_000), "`\n\u{1b}\u{2028}".repeat(1_000)] {
            for (args, begins) in [
                (json!({ "deliverable": sent }), "the arguments of `deliverable_provider_status`: deliverable: expected an id starting with `del_`, got `"),
                (json!({ (sent.as_str()): 1 }), "the arguments of `deliverable_provider_status`: "),
            ] {
                let err = parse::<StatusArgs>(STATUS, args).err().unwrap();
                assert_eq!(err.code, "invalid_arguments");
                assert!(err.message.starts_with(begins), "{}", err.message);
                assert!(err.message.chars().count() < 400 && !err.message.contains(['\n', '\u{1b}', '\u{2028}']), "{}", err.message);
            }
        }
        let none = parse::<StatusArgs>(STATUS, Value::Null).err().unwrap();
        assert_eq!(none.message, "the arguments of `deliverable_provider_status`: missing field `deliverable`");
    }
}
