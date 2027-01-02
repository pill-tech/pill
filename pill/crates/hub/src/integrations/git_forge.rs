//! Git forges' pull requests as deliverables (`NI-W2`): a GitHub pull
//! request, a GitLab merge request or a Forgejo pull request kept as a live
//! card (`application/vnd.pill.pull-request+json`), fetched again when asked,
//! and approved, sent back with changes asked for or merged by the member
//! from Inbox or the card.
//!
//! - **What the forge says, never what a thread writes.** The card is a
//!   [`PullRequestSnapshotV1`] the hub writes from the forge's own REST API
//!   (GitHub v3, GitLab v4, Forgejo v1), bounded and secret-free, kept as a
//!   [`DeliverableSource::Provider`] deliverable (`<host>/<repo>#<number>`).
//!   A new revision is committed only when what it says changed; no one
//!   commits, patches or proposes one by hand
//!   (`crate::deliverables::published_only`).
//! - **The profile, never a route.** Which forge profile reads it is the
//!   one named (`profile_id`, `profile`), else the one the project's
//!   repository link names, else the only one given to the caller's place
//!   for that forge. Several and none named: refused, naming them. No
//!   default repository or forge is ever kept anywhere.
//! - **Its token stays in the hub.** An app sign-in's kept secret, else the
//!   profile's own token or CLI sign-in asked of its machine for this call
//!   alone ([`crate::git::Forges::profile_token`],
//!   [`crate::git::Forges::cli_token`]): never kept, logged or said back,
//!   and every forge's words scrubbed ([`crate::git::scrub_forge_tokens`]).
//!   Every call goes to the profile's own forge over `https://`, never
//!   following a redirect.
//! - **Acting is the member's.** `integration.pr_action` is his alone, from
//!   his screen: refused for a profile his place holds read-only, checked
//!   against the ask that pins the card before the forge is asked, and the
//!   forge's live pull request checked again (its state, its head) before a
//!   write. The ask is settled as his answer once the forge did it.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use pill_proto::integrations::forge_host_of;
use pill_proto::wire::ToolSpec;
use pill_proto::{Actor, Applied, Ask, AskId, AskState, AttachmentId, CapabilityTier, Deliverable, DeliverableId, DeliverableRevisionId, DeliverableSource, IntegrationPlace, IntegrationProfileRow, MemberId, Millis, NodeId, OutwardActionId, Output, PartSpec, ProjectId, Rejected, RepoLink, Revision, Thread, ThreadId};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{text_arg, Granted, Unavailable};
use crate::way_in::WayIn;

/// What a pull request's card is kept as.
pub const MEDIA_TYPE: &str = "application/vnd.pill.pull-request+json";
/// Keeps a pull request as a card deliverable, or fetches it again.
pub const SNAPSHOT_TOOL: &str = "integration_pr_snapshot";
/// Fetches a card's pull request again, by its deliverable.
pub const REFRESH_TOOL: &str = "integration_pr_refresh";
/// The forge tools a thread is offered.
pub const TOOLS: [&str; 2] = [SNAPSHOT_TOOL, REFRESH_TOOL];
/// The part of the app these are (`pill_proto::features`): a hub that does
/// not say it offers it offers neither tool
/// ([`crate::Config::withheld_tools`]).
pub const FEATURE: &str = "git_forges_pr_card";

/// What the member is told when the pull request moved on since he read it.
pub const HEAD_MOVED: &str = "Pull request has new commits — refresh first";
/// What a GitLab rebase is refused with.
pub const GITLAB_NO_REBASE: &str = "GitLab merges with squash or merge, not rebase";
/// What an action through a read-only profile is refused with.
pub const READ_ONLY: &str = "This forge profile is read-only here";
/// What a request for changes with no words is refused with.
pub const WRITE_WHAT: &str = "Write what should change";

/// The most changed files a card lists.
const FILES_MOST: usize = 100;
/// The most checks a card lists.
const CHECKS_MOST: usize = 60;
/// The most reviewers a card lists.
const REVIEWS_MOST: usize = 30;
/// The longest title a card says, in characters.
const TITLE_MOST: usize = 240;
/// The longest name a card's deliverable goes by, in characters.
const NAME_MOST: usize = 120;
/// The longest request for changes, in characters.
const COMMENT_MOST: usize = 4000;
/// The longest author, branch or check name a card says.
const WORD_MOST: usize = 200;
/// The longest changed file's path a card says.
const PATH_MOST: usize = 1024;
/// The longest check summary a card says.
const SUMMARY_MOST: usize = 300;
/// The longest link a card keeps.
const URL_MOST: usize = 2048;
/// The most of the forge's own words said back in a refusal.
const DETAIL_MOST: usize = 300;
/// The longest repository path taken.
const REPO_MOST: usize = 512;

type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

// ------------------------------------------------------------------ forges

/// One of the forges a card is read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForgeKind {
    Github,
    Gitlab,
    Forgejo,
}

impl ForgeKind {
    /// Its catalog id, as a deliverable's provider names it.
    pub fn id(self) -> &'static str {
        match self {
            ForgeKind::Github => "github",
            ForgeKind::Gitlab => "gitlab",
            ForgeKind::Forgejo => "forgejo",
        }
    }

    /// It in words.
    pub fn name(self) -> &'static str {
        match self {
            ForgeKind::Github => "GitHub",
            ForgeKind::Gitlab => "GitLab",
            ForgeKind::Forgejo => "Forgejo",
        }
    }

    /// The forge a provider's id is, exactly as a deliverable names it.
    pub fn of_provider(provider: &str) -> Option<ForgeKind> {
        match provider {
            "github" => Some(ForgeKind::Github),
            "gitlab" => Some(ForgeKind::Gitlab),
            "forgejo" => Some(ForgeKind::Forgejo),
            _ => None,
        }
    }

    /// The forge a caller names, any case (Gitea's API is Forgejo's).
    fn of_word(word: &str) -> Option<ForgeKind> {
        match word.trim().to_ascii_lowercase().as_str() {
            "github" => Some(ForgeKind::Github),
            "gitlab" => Some(ForgeKind::Gitlab),
            "forgejo" | "gitea" | "codeberg" => Some(ForgeKind::Forgejo),
            _ => None,
        }
    }
}

/// Whether a deliverable is a pull request's card: a forge's provider
/// document of [`MEDIA_TYPE`] (its parameters aside).
pub fn is_pr_snapshot(provider: &str, media_type: &str) -> bool {
    ForgeKind::of_provider(provider).is_some() && media_essence(media_type) == MEDIA_TYPE
}

fn media_essence(media_type: &str) -> String {
    media_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
}

/// One pull request on one forge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrRef {
    pub forge: ForgeKind,
    /// Lowercase, no scheme.
    pub host: String,
    /// `owner/name`; GitLab's may be nested (`group/sub/name`).
    pub repo: String,
    /// GitLab's: the merge request's `iid`.
    pub number: u64,
}

impl PrRef {
    /// The id its card goes by at its provider: `<host>/<repo>#<number>`,
    /// the repository in lowercase (each forge finds it in any case).
    pub fn external_id(&self) -> String {
        format!("{}/{}#{}", self.host, self.repo.to_ascii_lowercase(), self.number)
    }

    /// What its lock is held by: one server's however its host is written.
    fn key(&self) -> (String, String, u64) {
        (forge_host_of(&self.host), self.repo.to_ascii_lowercase(), self.number)
    }

    /// The repository as GitLab's API names a project: every `/` encoded.
    pub fn slug_encoded(&self) -> String {
        self.repo.replace('/', "%2F")
    }

    /// Its page on its forge, under `base_url` when the profile names an
    /// `https://` one, else at its host.
    pub fn web_url(&self, base_url: Option<&str>) -> String {
        let base = base_url.map(|b| b.trim().trim_end_matches('/')).filter(|b| b.starts_with("https://") && url_host(b).is_some_and(|at| same_server(&at, &self.host))).map(str::to_owned).unwrap_or_else(|| format!("https://{}", self.host));
        match self.forge {
            ForgeKind::Github => format!("{base}/{}/pull/{}", self.repo, self.number),
            ForgeKind::Gitlab => format!("{base}/{}/-/merge_requests/{}", self.repo, self.number),
            ForgeKind::Forgejo => format!("{base}/{}/pulls/{}", self.repo, self.number),
        }
    }

    /// Its card's name: `<repo>#<number> <title>` (the repository as its
    /// forge spells it), at most [`NAME_MOST`].
    fn deliverable_name(snapshot: &PullRequestSnapshotV1) -> String {
        one_line(&format!("{}#{} {}", snapshot.repo, snapshot.number, snapshot.title), NAME_MOST)
    }
}

/// A repository's path as a forge takes it: two parts (GitHub, Forgejo) or
/// two or more (GitLab), each of letters, digits, `-`, `_` and `.`, never
/// `.` or `..`.
fn repo_ok(forge: ForgeKind, repo: &str) -> bool {
    let parts: Vec<&str> = repo.split('/').collect();
    let count_ok = match forge {
        ForgeKind::Gitlab => (2..=20).contains(&parts.len()),
        _ => parts.len() == 2,
    };
    count_ok && repo.len() <= REPO_MOST && parts.iter().all(|p| !p.is_empty() && *p != "." && *p != ".." && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
}

/// A host as a link names it: lowercase, letters, digits, `-`, `.` and a
/// port.
fn host_ok(host: &str) -> bool {
    !host.is_empty() && host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':')) && !host.starts_with(['.', '-', ':'])
}

/// The host of an `https://` link, lowercase; none for one that names a
/// user or key, or is no `https://` link.
fn url_host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    (!authority.contains('@') && host_ok(&authority.to_ascii_lowercase())).then(|| authority.to_ascii_lowercase())
}

/// Whether two hosts are one server's, however each is written
/// ([`forge_host_of`]): a profile's own is kept that way, a link's or a card's
/// as it was written ([`url_host`]).
fn same_server(a: &str, b: &str) -> bool {
    forge_host_of(a) == forge_host_of(b)
}

/// A pull request's link read: GitHub's `/<owner>/<repo>/pull/<n>`,
/// GitLab's `/<group>/<sub>/<repo>/-/merge_requests/<n>` (and the older
/// `/merge_requests/<n>`), Forgejo's and Gitea's `/<owner>/<repo>/pulls/<n>`;
/// anything after the number (`/files`, a query) left aside.
pub fn parse_pr_url(url: &str) -> Result<PrRef, String> {
    let url = url.trim();
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) || url.len() > URL_MOST {
        return Err("a pull request's link is one `https://` address".into());
    }
    let host = url_host(url).ok_or("a pull request's link is an `https://` address on its forge")?;
    let rest = &url["https://".len()..];
    let path = rest.split_once('/').map_or("", |(_, path)| path);
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let number = |at: usize| parts.get(at).and_then(|n| n.parse::<u64>().ok()).filter(|n| *n > 0);
    // GitLab: everything before the last `merge_requests` (and its `-`) is
    // the project's path, nested or not, a group or project of that very
    // name among it.
    if let Some(at) = parts.iter().rposition(|p| *p == "merge_requests") {
        let n = number(at + 1).ok_or("the merge request's number is missing from the link")?;
        let end = if at > 0 && parts[at - 1] == "-" { at - 1 } else { at };
        let repo = parts[..end].join("/");
        if !repo_ok(ForgeKind::Gitlab, &repo) {
            return Err("the link names no GitLab project".into());
        }
        return Ok(PrRef { forge: ForgeKind::Gitlab, host, repo, number: n });
    }
    for (word, forge) in [("pull", ForgeKind::Github), ("pulls", ForgeKind::Forgejo)] {
        if let Some(at) = parts.iter().rposition(|p| *p == word).filter(|at| *at >= 2) {
            let n = number(at + 1).ok_or("the pull request's number is missing from the link")?;
            let repo = format!("{}/{}", parts[at - 2], parts[at - 1]);
            if !repo_ok(forge, &repo) {
                return Err("the link names no repository".into());
            }
            return Ok(PrRef { forge, host, repo, number: n });
        }
    }
    Err("that is not a pull request's link: GitHub's `/<owner>/<repo>/pull/<n>`, GitLab's `/<group>/<repo>/-/merge_requests/<n>` or Forgejo's `/<owner>/<repo>/pulls/<n>`".into())
}

/// A GitLab project's path as a link under a relative URL root says it
/// (`https://host/gitlab/g/r/-/merge_requests/5` read as `gitlab/g/r`),
/// the root's own segments left off when the profile's `base_url` is under
/// that root (`https://host/gitlab`); none when it is not, or what is left
/// names no project.
pub fn under_root(repo: &str, base_url: Option<&str>) -> Option<String> {
    let base = base_url?.trim().strip_prefix("https://")?;
    let root: Vec<&str> = base.split(['?', '#']).next().unwrap_or_default().split('/').skip(1).filter(|p| !p.is_empty()).collect();
    if root.is_empty() {
        return None;
    }
    let parts: Vec<&str> = repo.split('/').collect();
    let rooted = parts.len() > root.len() && parts.iter().zip(&root).all(|(part, own)| part.eq_ignore_ascii_case(own));
    let rest = parts[root.len().min(parts.len())..].join("/");
    (rooted && repo_ok(ForgeKind::Gitlab, &rest)).then_some(rest)
}

/// A pull request a call names, its host still to be found from the
/// profile when it named no link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrAsk {
    pub forge: ForgeKind,
    pub host: Option<String>,
    pub repo: String,
    pub number: u64,
}

impl PrAsk {
    fn on(&self, host: &str) -> PrRef {
        PrRef { forge: self.forge, host: host.to_owned(), repo: self.repo.clone(), number: self.number }
    }
}

/// The pull request an `integration_pr_snapshot` call names: its `url`, or
/// its `forge`, `repo` and `number`.
pub fn pr_of_args(args: &Value) -> Result<PrAsk, String> {
    let forge = match text_arg(args, "forge") {
        Some(word) => Some(ForgeKind::of_word(word).ok_or("`forge` is `github`, `gitlab` or `forgejo`")?),
        None => None,
    };
    if let Some(url) = text_arg(args, "url") {
        let pr = parse_pr_url(url)?;
        if forge.is_some_and(|f| f != pr.forge) {
            return Err(format!("the link is a {} pull request's, not {}'s", pr.forge.name(), forge.map_or("", |f| f.name())));
        }
        return Ok(PrAsk { forge: pr.forge, host: Some(pr.host), repo: pr.repo, number: pr.number });
    }
    let forge = forge.ok_or("name the pull request's `url`, or its `forge`, `repo` and `number`")?;
    let repo = text_arg(args, "repo").ok_or("name the `repo` (`owner/name`), or the pull request's `url`")?.trim_matches('/').trim_end_matches(".git").to_owned();
    if !repo_ok(forge, &repo) {
        return Err(format!("`repo` is a {} repository's path (`owner/name`{})", forge.name(), if forge == ForgeKind::Gitlab { ", or `group/sub/name`" } else { "" }));
    }
    let number = match args.get("number") {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => s.trim().trim_start_matches('#').parse::<u64>().ok(),
        _ => None,
    }
    .filter(|n| *n > 0)
    .ok_or("`number` is the pull request's number")?;
    Ok(PrAsk { forge, host: None, repo, number })
}

/// The pull request a card's source names: its forge, and its
/// `<host>/<repo>#<number>`.
pub fn pr_of_source(source: &DeliverableSource) -> Option<PrRef> {
    let DeliverableSource::Provider { provider, external_id, .. } = source else { return None };
    let forge = ForgeKind::of_provider(provider)?;
    let (host, rest) = external_id.split_once('/')?;
    let (repo, number) = rest.rsplit_once('#')?;
    let number = number.parse::<u64>().ok().filter(|n| *n > 0)?;
    (host_ok(host) && repo_ok(forge, repo)).then(|| PrRef { forge, host: host.to_owned(), repo: repo.to_owned(), number })
}

// ---------------------------------------------------------------- snapshot

/// Where a pull request stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrStateWord {
    #[default]
    Open,
    Draft,
    Merged,
    Closed,
}

impl PrStateWord {
    fn as_str(self) -> &'static str {
        match self {
            PrStateWord::Open => "open",
            PrStateWord::Draft => "draft",
            PrStateWord::Merged => "merged",
            PrStateWord::Closed => "closed",
        }
    }
}

/// Whether it merges, in one word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MergeLabel {
    Clean,
    Conflicts,
    Blocked,
    Behind,
}

/// What became of a changed file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Added,
    Modified,
    Removed,
    Renamed,
}

/// Where a check stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckWord {
    Passed,
    Failed,
    Running,
    Queued,
    Skipped,
    Cancelled,
}

/// What a reviewer said last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approved,
    ChangesRequested,
    Commented,
}

/// One changed file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrFileSnapshot {
    pub path: String,
    pub status: FileStatus,
    pub additions: u64,
    pub deletions: u64,
}

/// One check, its newest run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrCheckSnapshot {
    pub name: String,
    pub state: CheckWord,
    pub url: Option<String>,
    pub summary: Option<String>,
}

/// One reviewer's latest verdict.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrReviewSnapshot {
    pub author: String,
    pub verdict: Verdict,
    pub at: Option<Millis>,
}

/// A pull request as its forge said it, as a card keeps it: bounded,
/// secret-free, every key always said (`null` where not known).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PullRequestSnapshotV1 {
    pub schema: u32,
    pub kind: String,
    pub forge: ForgeKind,
    pub forge_name: String,
    pub host: String,
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: PrStateWord,
    pub author: String,
    pub head_branch: String,
    pub head_sha: Option<String>,
    pub base_branch: String,
    pub is_fork: bool,
    pub mergeable: Option<bool>,
    pub mergeable_label: Option<MergeLabel>,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    pub commits: Option<u64>,
    pub files: Vec<PrFileSnapshot>,
    pub files_truncated: bool,
    pub checks: Vec<PrCheckSnapshot>,
    pub reviews: Vec<PrReviewSnapshot>,
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub revision: u64,
    pub fetched_at: Millis,
}

impl PullRequestSnapshotV1 {
    /// What it says, aside from when it was fetched and the revision it is:
    /// `pr-` and the SHA-256 of that, its deliverable's external version. The
    /// same pull request fetched again unchanged says the same.
    pub fn content_key(&self) -> String {
        let mut bare = self.clone();
        bare.revision = 0;
        bare.fetched_at = 0;
        let bytes = serde_json::to_vec(&bare).unwrap_or_default();
        format!("pr-{}", pill_proto::sha256_hex(&bytes))
    }

    /// A revision's summary: where it stands and its head, in words.
    fn summary(&self) -> String {
        let state = match self.state {
            PrStateWord::Open => "Open",
            PrStateWord::Draft => "Draft",
            PrStateWord::Merged => "Merged",
            PrStateWord::Closed => "Closed",
        };
        let head = self.head_sha.as_deref().map(|sha| format!(" at {}", &sha[..sha.len().min(7)])).unwrap_or_default();
        let failed = self.checks.iter().filter(|c| c.state == CheckWord::Failed).count();
        let checks = if failed > 0 { format!(", {failed} failing") } else { String::new() };
        one_line(&format!("{state}{head}, +{} -{} in {} files{checks}", self.additions, self.deletions, self.changed_files), pill_proto::REVISION_SUMMARY_MOST)
    }
}

/// `text` held to one line of at most `most` characters, cut with `…`.
fn one_line(text: &str, most: usize) -> String {
    let line: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > most {
        line.chars().take(most.saturating_sub(1)).collect::<String>() + "…"
    } else {
        line
    }
}

/// A field at a dotted path (`head.repo.id`).
fn at<'a>(value: &'a Value, path: &str) -> &'a Value {
    path.split('.').fold(value, |v, key| v.get(key).unwrap_or(&Value::Null))
}

fn text_at(value: &Value, path: &str) -> Option<String> {
    at(value, path).as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn u64_at(value: &Value, path: &str) -> Option<u64> {
    match at(value, path) {
        Value::Number(n) => n.as_u64(),
        // GitLab says some counts as text (`"1000+"`).
        Value::String(s) => s.trim().trim_end_matches('+').parse().ok(),
        _ => None,
    }
}

/// An RFC 3339 time, in ms.
fn ms_of(text: Option<String>) -> Option<Millis> {
    chrono::DateTime::parse_from_rfc3339(text?.trim()).ok().map(|t| t.timestamp_millis())
}

/// A link a card may carry: `https://`, one line, no user or key.
fn https_link(text: Option<String>) -> Option<String> {
    let text = text?;
    (text.len() <= URL_MOST && !text.chars().any(|c| c.is_whitespace() || c.is_control()) && url_host(&text).is_some()).then_some(text)
}

/// A commit's hash as a forge says it: 7 to 64 hex characters, lowercase.
fn sha_ok(sha: &str) -> bool {
    (7..=64).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

/// One check as read, before the newest of each name is kept.
#[derive(Clone, Debug)]
struct RawCheck {
    check: PrCheckSnapshot,
    at: Option<Millis>,
    /// Its order as read: later is newer where no time says.
    seq: u64,
}

/// One review as read.
#[derive(Clone, Debug)]
struct RawReview {
    author: String,
    verdict: Verdict,
    at: Option<Millis>,
    seq: u64,
}

/// A pull request as one forge's answers said it, before it is bounded.
#[derive(Clone, Debug, Default)]
struct RawPr {
    repo: Option<String>,
    title: String,
    url: Option<String>,
    state: PrStateWord,
    author: String,
    head_branch: String,
    head_sha: Option<String>,
    base_branch: String,
    is_fork: bool,
    mergeable: Option<bool>,
    label: Option<MergeLabel>,
    additions: u64,
    deletions: u64,
    changed_files: Option<u64>,
    commits: Option<u64>,
    files: Vec<PrFileSnapshot>,
    /// The files could not all be read.
    files_short: bool,
    checks: Vec<RawCheck>,
    reviews: Vec<RawReview>,
}

/// Who read it, as a card says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadAs {
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub base_url: Option<String>,
}

/// A card from what the forge said: every list bounded (files to
/// [`FILES_MOST`], checks to the newest of each name up to [`CHECKS_MOST`],
/// reviews to each reviewer's latest verdict up to [`REVIEWS_MOST`]), every
/// word to one line, every link `https://` (the pull request's own on its
/// host, else made from its path).
fn finish(raw: RawPr, pr: &PrRef, read_as: &ReadAs, fetched_at: Millis) -> PullRequestSnapshotV1 {
    let repo = raw.repo.filter(|r| r.eq_ignore_ascii_case(&pr.repo) && repo_ok(pr.forge, r)).unwrap_or_else(|| pr.repo.clone());
    let url = https_link(raw.url).filter(|u| url_host(u).is_some_and(|at| same_server(&at, &pr.host))).unwrap_or_else(|| pr.web_url(read_as.base_url.as_deref()));
    // Checks: newest first (by time, then as read), the newest of each name.
    let mut checks = raw.checks;
    checks.sort_by(|a, b| b.at.cmp(&a.at).then(b.seq.cmp(&a.seq)));
    let mut seen = std::collections::HashSet::new();
    let checks: Vec<PrCheckSnapshot> = checks
        .into_iter()
        .filter(|c| !c.check.name.is_empty() && seen.insert(c.check.name.clone()))
        .take(CHECKS_MOST)
        .map(|c| PrCheckSnapshot { name: one_line(&c.check.name, WORD_MOST), state: c.check.state, url: https_link(c.check.url), summary: c.check.summary.map(|s| one_line(&s, SUMMARY_MOST)).filter(|s| !s.is_empty()) })
        .collect();
    // Reviews: each reviewer's latest approval or request for changes (a
    // comment after one leaves it standing), else their latest comment.
    let mut latest: Vec<RawReview> = Vec::new();
    let mut reviews = raw.reviews;
    reviews.sort_by(|a, b| a.at.cmp(&b.at).then(a.seq.cmp(&b.seq)));
    for review in reviews {
        if review.author.is_empty() {
            continue;
        }
        match latest.iter_mut().find(|r| r.author.eq_ignore_ascii_case(&review.author)) {
            Some(kept) if review.verdict == Verdict::Commented && kept.verdict != Verdict::Commented => {}
            Some(kept) => *kept = review,
            None => latest.push(review),
        }
    }
    latest.sort_by(|a, b| b.at.cmp(&a.at).then(b.seq.cmp(&a.seq)));
    let reviews: Vec<PrReviewSnapshot> = latest.into_iter().take(REVIEWS_MOST).map(|r| PrReviewSnapshot { author: one_line(&r.author, WORD_MOST), verdict: r.verdict, at: r.at }).collect();
    let listed = raw.files.len() as u64;
    let changed_files = raw.changed_files.unwrap_or(listed).max(listed);
    let files: Vec<PrFileSnapshot> = raw.files.into_iter().take(FILES_MOST).map(|f| PrFileSnapshot { path: one_line(&f.path, PATH_MOST), ..f }).collect();
    let files_truncated = raw.files_short || (files.len() as u64) < changed_files;
    PullRequestSnapshotV1 {
        schema: 1,
        kind: "pull_request".into(),
        forge: pr.forge,
        forge_name: pr.forge.name().into(),
        host: pr.host.clone(),
        repo,
        number: pr.number,
        title: one_line(&raw.title, TITLE_MOST),
        url,
        state: raw.state,
        author: one_line(&raw.author, WORD_MOST),
        head_branch: one_line(&raw.head_branch, WORD_MOST),
        head_sha: raw.head_sha.map(|s| s.to_ascii_lowercase()).filter(|s| sha_ok(s)),
        base_branch: one_line(&raw.base_branch, WORD_MOST),
        is_fork: raw.is_fork,
        mergeable: raw.mergeable,
        mergeable_label: raw.label,
        additions: raw.additions,
        deletions: raw.deletions,
        changed_files,
        commits: raw.commits,
        files,
        files_truncated,
        checks,
        reviews,
        profile_id: read_as.profile_id.clone(),
        profile_name: read_as.profile_name.as_deref().map(|n| one_line(n, WORD_MOST)),
        revision: 0,
        fetched_at,
    }
}

// --------------------------------------------------------------- forge API

/// How a call goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verb {
    Get,
    Post,
    Put,
}

/// A forge's answer: its status and its body read as JSON (null when empty).
#[derive(Clone, Debug)]
pub(crate) struct Answer {
    pub status: u16,
    pub body: Value,
}

/// A forge's API, at one profile's base, signed as it: the hub's own client
/// ([`ApiHttp`]), or a test's stand-in.
pub(crate) trait ForgeHttp: Sync {
    /// One call, `path` under the API's base (`/repos/...`).
    fn call(&self, verb: Verb, path: String, body: Option<Value>) -> BoxFuture<'_, Result<Answer, String>>;
}

/// The hub's own client to a profile's forge: its base, and the header its
/// token goes in. Never printed: it holds the token.
struct ApiHttp {
    forges: Arc<crate::git::Forges>,
    base: String,
    header: String,
    value: String,
    token: String,
}

impl ApiHttp {
    /// `text` with the token, and any token a forge might echo, hidden.
    fn hide(&self, text: &str) -> String {
        let text = if self.token.is_empty() { text.to_owned() } else { text.replace(&self.token, "[redacted]") };
        crate::git::scrub_forge_tokens(&text)
    }
}

impl ForgeHttp for ApiHttp {
    fn call(&self, verb: Verb, path: String, body: Option<Value>) -> BoxFuture<'_, Result<Answer, String>> {
        Box::pin(async move {
            let method = match verb {
                Verb::Get => hyper::Method::GET,
                Verb::Post => hyper::Method::POST,
                Verb::Put => hyper::Method::PUT,
            };
            let url = format!("{}{path}", self.base);
            let (status, body) = self.forges.send_json(method, &url, &self.header, &self.value, body.as_ref()).await.map_err(|why| self.hide(&why))?;
            // A refusal's words, as the forge said them, never carry the token.
            let body = if (200..300).contains(&status) { body } else { serde_json::from_str(&self.hide(&body.to_string())).unwrap_or(Value::Null) };
            Ok(Answer { status, body })
        })
    }
}

/// Why a forge's answer is not one a card is read from: its status, and
/// its own words cut short, never a token.
fn failure(answer: &Answer, what: &str) -> String {
    let said = match answer.body.get("message").or_else(|| answer.body.get("error")) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; "),
        Some(other @ Value::Object(_)) => other.to_string(),
        _ => String::new(),
    };
    let said = one_line(&crate::git::scrub_forge_tokens(&said), DETAIL_MOST);
    let why = match answer.status {
        401 => " (the profile's sign-in was refused: sign it in again in Settings)",
        403 => " (the profile may not do this)",
        404 => " (not found, or not visible to this profile)",
        300..=399 => " (a redirect, never followed)",
        _ => "",
    };
    if said.is_empty() {
        format!("{what}: the forge answered HTTP {}{why}", answer.status)
    } else {
        format!("{what}: the forge answered HTTP {}{why}: {said}", answer.status)
    }
}

fn ok(answer: &Answer) -> bool {
    (200..300).contains(&answer.status)
}

/// A read that must succeed.
async fn get(http: &dyn ForgeHttp, path: String, what: &str) -> Result<Value, String> {
    let answer = http.call(Verb::Get, path, None).await?;
    if !ok(&answer) {
        return Err(failure(&answer, what));
    }
    Ok(answer.body)
}

/// A read a card does without when it fails.
async fn get_maybe(http: &dyn ForgeHttp, path: String) -> Option<Value> {
    match http.call(Verb::Get, path, None).await {
        Ok(answer) if ok(&answer) => Some(answer.body),
        _ => None,
    }
}

/// A pull request read whole from its forge: itself, its files (when
/// `include_files`), its checks and its reviews.
async fn fetch(http: &dyn ForgeHttp, pr: &PrRef, include_files: bool) -> Result<RawPr, String> {
    match pr.forge {
        ForgeKind::Github => github_read(http, pr, include_files).await,
        ForgeKind::Gitlab => gitlab_read(http, pr, include_files).await,
        ForgeKind::Forgejo => forgejo_read(http, pr, include_files).await,
    }
}

/// A pull request alone, as it stands now: what an action is checked
/// against.
async fn read_live(http: &dyn ForgeHttp, pr: &PrRef) -> Result<RawPr, String> {
    let what = "Reading the pull request";
    Ok(match pr.forge {
        ForgeKind::Github => github_pull(&get(http, format!("/repos/{}/pulls/{}", pr.repo, pr.number), what).await?),
        ForgeKind::Gitlab => gitlab_mr(&get(http, format!("/projects/{}/merge_requests/{}", pr.slug_encoded(), pr.number), what).await?),
        ForgeKind::Forgejo => forgejo_pull(&get(http, format!("/repos/{}/pulls/{}", pr.repo, pr.number), what).await?),
    })
}

// ---------------------------------------------------------------- GitHub v3

async fn github_read(http: &dyn ForgeHttp, pr: &PrRef, include_files: bool) -> Result<RawPr, String> {
    let base = format!("/repos/{}/pulls/{}", pr.repo, pr.number);
    let mut raw = github_pull(&get(http, base.clone(), "Reading the pull request").await?);
    if include_files {
        match get_maybe(http, format!("{base}/files?per_page=100")).await {
            Some(files) => raw.files = github_files(&files),
            None => raw.files_short = true,
        }
    } else {
        raw.files_short = true;
    }
    if let Some(reviews) = get_maybe(http, format!("{base}/reviews?per_page=100")).await {
        raw.reviews = github_reviews(&reviews);
    }
    if let Some(sha) = raw.head_sha.clone().filter(|s| sha_ok(s)) {
        let runs = get_maybe(http, format!("/repos/{}/commits/{sha}/check-runs?per_page=100", pr.repo)).await.unwrap_or(Value::Null);
        let status = get_maybe(http, format!("/repos/{}/commits/{sha}/status?per_page=100", pr.repo)).await.unwrap_or(Value::Null);
        raw.checks = github_checks(&runs, &status);
    }
    Ok(raw)
}

fn github_pull(v: &Value) -> RawPr {
    let state = if at(v, "merged").as_bool() == Some(true) || !at(v, "merged_at").is_null() {
        PrStateWord::Merged
    } else if text_at(v, "state").as_deref() == Some("closed") {
        PrStateWord::Closed
    } else if at(v, "draft").as_bool() == Some(true) {
        PrStateWord::Draft
    } else {
        PrStateWord::Open
    };
    let label = match text_at(v, "mergeable_state").as_deref() {
        Some("clean") => Some(MergeLabel::Clean),
        Some("dirty") => Some(MergeLabel::Conflicts),
        Some("blocked") => Some(MergeLabel::Blocked),
        Some("behind") => Some(MergeLabel::Behind),
        _ => None,
    };
    let head_repo = at(v, "head.repo.id");
    RawPr {
        repo: text_at(v, "base.repo.full_name"),
        title: text_at(v, "title").unwrap_or_default(),
        url: text_at(v, "html_url"),
        state,
        author: text_at(v, "user.login").unwrap_or_default(),
        head_branch: text_at(v, "head.ref").unwrap_or_default(),
        head_sha: text_at(v, "head.sha"),
        base_branch: text_at(v, "base.ref").unwrap_or_default(),
        // A head whose repository is gone is a fork's.
        is_fork: head_repo.is_null() || head_repo != at(v, "base.repo.id"),
        mergeable: at(v, "mergeable").as_bool(),
        label,
        additions: u64_at(v, "additions").unwrap_or(0),
        deletions: u64_at(v, "deletions").unwrap_or(0),
        changed_files: u64_at(v, "changed_files"),
        commits: u64_at(v, "commits"),
        ..RawPr::default()
    }
}

fn github_files(v: &Value) -> Vec<PrFileSnapshot> {
    v.as_array()
        .map(|files| {
            files
                .iter()
                .filter_map(|f| {
                    let path = text_at(f, "filename")?;
                    let status = match text_at(f, "status").as_deref() {
                        Some("added" | "copied") => FileStatus::Added,
                        Some("removed") => FileStatus::Removed,
                        Some("renamed") => FileStatus::Renamed,
                        _ => FileStatus::Modified,
                    };
                    Some(PrFileSnapshot { path, status, additions: u64_at(f, "additions").unwrap_or(0), deletions: u64_at(f, "deletions").unwrap_or(0) })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn github_reviews(v: &Value) -> Vec<RawReview> {
    let Some(items) = v.as_array() else { return Vec::new() };
    items
        .iter()
        .enumerate()
        .filter_map(|(n, r)| {
            let verdict = match text_at(r, "state").as_deref() {
                Some("APPROVED") => Verdict::Approved,
                Some("CHANGES_REQUESTED") => Verdict::ChangesRequested,
                Some("COMMENTED") => Verdict::Commented,
                // Dismissed or still pending: no verdict.
                _ => return None,
            };
            Some(RawReview { author: text_at(r, "user.login")?, verdict, at: ms_of(text_at(r, "submitted_at")), seq: n as u64 })
        })
        .collect()
}

fn github_checks(runs: &Value, status: &Value) -> Vec<RawCheck> {
    let mut out = Vec::new();
    for (n, run) in at(runs, "check_runs").as_array().into_iter().flatten().enumerate() {
        let Some(name) = text_at(run, "name") else { continue };
        let state = match (text_at(run, "status").as_deref(), text_at(run, "conclusion").as_deref()) {
            (Some("completed"), Some("success")) => CheckWord::Passed,
            (Some("completed"), Some("failure" | "timed_out" | "action_required" | "startup_failure")) => CheckWord::Failed,
            (Some("completed"), Some("cancelled")) => CheckWord::Cancelled,
            (Some("completed"), _) => CheckWord::Skipped,
            (Some("in_progress"), _) => CheckWord::Running,
            _ => CheckWord::Queued,
        };
        let when = ms_of(text_at(run, "completed_at")).or_else(|| ms_of(text_at(run, "started_at")));
        out.push(RawCheck { check: PrCheckSnapshot { name, state, url: text_at(run, "html_url").or_else(|| text_at(run, "details_url")), summary: text_at(run, "output.title") }, at: when, seq: n as u64 });
    }
    for (n, s) in at(status, "statuses").as_array().into_iter().flatten().enumerate() {
        let Some(name) = text_at(s, "context") else { continue };
        let state = match text_at(s, "state").as_deref() {
            Some("success") => CheckWord::Passed,
            Some("failure" | "error") => CheckWord::Failed,
            _ => CheckWord::Running,
        };
        let when = ms_of(text_at(s, "updated_at")).or_else(|| ms_of(text_at(s, "created_at")));
        // Statuses come newest first: an earlier one is newer.
        out.push(RawCheck { check: PrCheckSnapshot { name, state, url: text_at(s, "target_url"), summary: text_at(s, "description") }, at: when, seq: u64::MAX / 2 - n as u64 });
    }
    out
}

// ---------------------------------------------------------------- GitLab v4

async fn gitlab_read(http: &dyn ForgeHttp, pr: &PrRef, include_files: bool) -> Result<RawPr, String> {
    let project = pr.slug_encoded();
    let base = format!("/projects/{project}/merge_requests/{}", pr.number);
    let mr = get(http, base.clone(), "Reading the merge request").await?;
    let mut raw = gitlab_mr(&mr);
    // Its diff stats are counted from its diffs: read whether or not its
    // files are listed, page by page up to [`GITLAB_DIFF_PAGES`].
    let (diffs, complete) = gitlab_diff_pages(http, &base).await;
    match diffs {
        Some(diffs) => {
            let (files, additions, deletions) = gitlab_diffs(&diffs);
            // Counted from what was read: short of the whole, said so
            // (`files_truncated`), never as if it were all.
            raw.additions = additions;
            raw.deletions = deletions;
            raw.files_short = !complete;
            if include_files {
                raw.files = files;
            } else {
                raw.files_short = true;
            }
        }
        // None read: the merge request's own counts where it says any, and
        // the card said to be short.
        None => raw.files_short = true,
    }
    let approvals = get_maybe(http, format!("{base}/approvals")).await.unwrap_or(Value::Null);
    let reviewers = get_maybe(http, format!("{base}/reviewers")).await.unwrap_or(Value::Null);
    raw.reviews = gitlab_reviews(&approvals, &reviewers);
    if let Some(pipeline) = u64_at(&mr, "head_pipeline.id") {
        // A fork's pipeline runs in its own project.
        let runs_in = u64_at(&mr, "head_pipeline.project_id").map(|id| id.to_string()).unwrap_or(project);
        if let Some(jobs) = get_maybe(http, format!("/projects/{runs_in}/pipelines/{pipeline}/jobs?per_page=100")).await {
            raw.checks = gitlab_jobs(&jobs);
        }
    }
    Ok(raw)
}

/// The most pages of a merge request's diffs read (100 files each).
const GITLAB_DIFF_PAGES: u32 = 5;
/// A page of GitLab's diffs, full.
const GITLAB_DIFF_PAGE: usize = 100;

/// A merge request's diffs, read page by page (`page=1..`, as GitLab's
/// `x-next-page` would lead) until a page that is not full, at most
/// [`GITLAB_DIFF_PAGES`]; before GitLab 15.7, its `changes` at once. With
/// whether that is all of them: none read, `(None, false)`.
async fn gitlab_diff_pages(http: &dyn ForgeHttp, base: &str) -> (Option<Value>, bool) {
    let mut read: Vec<Value> = Vec::new();
    for page in 1..=GITLAB_DIFF_PAGES {
        let Some(items) = get_maybe(http, format!("{base}/diffs?per_page={GITLAB_DIFF_PAGE}&page={page}")).await.and_then(|v| v.as_array().cloned()) else {
            if page == 1 {
                break;
            }
            // A later page refused: what was read stands, said short.
            return (Some(Value::Array(read)), false);
        };
        let full = items.len() >= GITLAB_DIFF_PAGE;
        read.extend(items);
        if !full {
            return (Some(Value::Array(read)), true);
        }
        if page == GITLAB_DIFF_PAGES {
            return (Some(Value::Array(read)), false);
        }
    }
    match get_maybe(http, format!("{base}/changes")).await {
        Some(changes) if at(&changes, "changes").is_array() => {
            let overflow = at(&changes, "overflow").as_bool() == Some(true);
            (Some(at(&changes, "changes").clone()), !overflow)
        }
        _ => (None, false),
    }
}

fn gitlab_mr(v: &Value) -> RawPr {
    let draft = at(v, "draft").as_bool() == Some(true) || at(v, "work_in_progress").as_bool() == Some(true);
    let state = match text_at(v, "state").as_deref() {
        Some("merged") => PrStateWord::Merged,
        Some("closed") => PrStateWord::Closed,
        _ if draft => PrStateWord::Draft,
        _ => PrStateWord::Open,
    };
    let detailed = text_at(v, "detailed_merge_status");
    let label = match detailed.as_deref() {
        Some("mergeable") => Some(MergeLabel::Clean),
        Some("conflict" | "broken_status") => Some(MergeLabel::Conflicts),
        Some("need_rebase") => Some(MergeLabel::Behind),
        Some("not_approved" | "discussions_not_resolved" | "ci_must_pass" | "ci_still_running" | "requested_changes" | "blocked_status" | "external_status_checks" | "jira_association_missing" | "draft_status" | "merge_request_blocked" | "status_checks_must_pass" | "security_policy_violations" | "locked_paths" | "locked_lfs_files" | "title_regex") => Some(MergeLabel::Blocked),
        _ if at(v, "has_conflicts").as_bool() == Some(true) => Some(MergeLabel::Conflicts),
        _ => None,
    };
    let mergeable = match (detailed.as_deref(), text_at(v, "merge_status").as_deref()) {
        (Some("mergeable"), _) => Some(true),
        (Some("checking" | "unchecked" | "approvals_syncing" | "preparing"), _) => None,
        (Some(_), _) => Some(false),
        (None, Some("can_be_merged")) => Some(true),
        (None, Some("cannot_be_merged" | "cannot_be_merged_recheck")) => Some(false),
        _ => None,
    };
    // `group/sub/repo!12`: its project's path.
    let repo = text_at(v, "references.full").and_then(|full| full.rsplit_once('!').map(|(path, _)| path.to_owned()));
    let source = at(v, "source_project_id");
    RawPr {
        repo,
        title: text_at(v, "title").unwrap_or_default(),
        url: text_at(v, "web_url"),
        state,
        author: text_at(v, "author.username").unwrap_or_default(),
        head_branch: text_at(v, "source_branch").unwrap_or_default(),
        head_sha: text_at(v, "sha").or_else(|| text_at(v, "diff_refs.head_sha")),
        base_branch: text_at(v, "target_branch").unwrap_or_default(),
        is_fork: !source.is_null() && source != at(v, "target_project_id"),
        mergeable,
        label,
        // Not said by GitLab today: counted from its diffs instead.
        additions: u64_at(v, "additions").unwrap_or(0),
        deletions: u64_at(v, "deletions").unwrap_or(0),
        changed_files: u64_at(v, "changes_count"),
        commits: None,
        ..RawPr::default()
    }
}

/// A unified diff's added and removed lines: each `+` or `-` line after
/// its first hunk (`@@`), never a file header.
pub fn diff_lines(diff: &str) -> (u64, u64) {
    let (mut added, mut removed, mut in_hunk) = (0u64, 0u64, false);
    for line in diff.lines() {
        if line.starts_with("@@") {
            in_hunk = true;
            continue;
        }
        if !in_hunk {
            continue;
        }
        if line.starts_with('+') {
            added += 1;
        } else if line.starts_with('-') {
            removed += 1;
        }
    }
    (added, removed)
}

fn gitlab_diffs(v: &Value) -> (Vec<PrFileSnapshot>, u64, u64) {
    let (mut files, mut additions, mut deletions) = (Vec::new(), 0u64, 0u64);
    for d in v.as_array().into_iter().flatten() {
        let (added, removed) = diff_lines(at(d, "diff").as_str().unwrap_or_default());
        additions += added;
        deletions += removed;
        let status = if at(d, "new_file").as_bool() == Some(true) {
            FileStatus::Added
        } else if at(d, "deleted_file").as_bool() == Some(true) {
            FileStatus::Removed
        } else if at(d, "renamed_file").as_bool() == Some(true) {
            FileStatus::Renamed
        } else {
            FileStatus::Modified
        };
        let path = if status == FileStatus::Removed { text_at(d, "old_path") } else { text_at(d, "new_path").or_else(|| text_at(d, "old_path")) };
        if let Some(path) = path {
            files.push(PrFileSnapshot { path, status, additions: added, deletions: removed });
        }
    }
    (files, additions, deletions)
}

fn gitlab_reviews(approvals: &Value, reviewers: &Value) -> Vec<RawReview> {
    let mut out = Vec::new();
    for (n, r) in reviewers.as_array().into_iter().flatten().enumerate() {
        let verdict = match text_at(r, "state").as_deref() {
            Some("requested_changes") => Verdict::ChangesRequested,
            Some("approved") => Verdict::Approved,
            Some("reviewed") => Verdict::Commented,
            _ => continue,
        };
        if let Some(author) = text_at(r, "user.username") {
            out.push(RawReview { author, verdict, at: ms_of(text_at(r, "created_at")), seq: n as u64 });
        }
    }
    // Who approved it stands, whatever its reviewers' list says.
    for (n, a) in at(approvals, "approved_by").as_array().into_iter().flatten().enumerate() {
        if let Some(author) = text_at(a, "user.username") {
            out.retain(|r| !r.author.eq_ignore_ascii_case(&author));
            out.push(RawReview { author, verdict: Verdict::Approved, at: ms_of(text_at(a, "approved_at")), seq: 1_000_000 + n as u64 });
        }
    }
    out
}

fn gitlab_jobs(v: &Value) -> Vec<RawCheck> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|job| {
            let name = text_at(job, "name")?;
            let state = match text_at(job, "status").as_deref() {
                Some("success") => CheckWord::Passed,
                Some("failed") => CheckWord::Failed,
                Some("running") => CheckWord::Running,
                Some("canceled" | "canceling") => CheckWord::Cancelled,
                Some("skipped" | "manual") => CheckWord::Skipped,
                _ => CheckWord::Queued,
            };
            let when = ms_of(text_at(job, "finished_at")).or_else(|| ms_of(text_at(job, "started_at"))).or_else(|| ms_of(text_at(job, "created_at")));
            let summary = if state == CheckWord::Failed { text_at(job, "failure_reason").map(|r| r.replace('_', " ")) } else { None };
            Some(RawCheck { check: PrCheckSnapshot { name, state, url: text_at(job, "web_url"), summary }, at: when, seq: u64_at(job, "id").unwrap_or(0) })
        })
        .collect()
}

// --------------------------------------------------------------- Forgejo v1

async fn forgejo_read(http: &dyn ForgeHttp, pr: &PrRef, include_files: bool) -> Result<RawPr, String> {
    let base = format!("/repos/{}/pulls/{}", pr.repo, pr.number);
    let mut raw = forgejo_pull(&get(http, base.clone(), "Reading the pull request").await?);
    if include_files {
        match get_maybe(http, format!("{base}/files?limit=100")).await {
            Some(files) => raw.files = forgejo_files(&files),
            None => raw.files_short = true,
        }
    } else {
        raw.files_short = true;
    }
    if let Some(reviews) = get_maybe(http, format!("{base}/reviews?limit=100")).await {
        raw.reviews = forgejo_reviews(&reviews);
    }
    if let Some(sha) = raw.head_sha.clone().filter(|s| sha_ok(s)) {
        if let Some(status) = get_maybe(http, format!("/repos/{}/commits/{sha}/status", pr.repo)).await {
            raw.checks = forgejo_statuses(&status);
        }
    }
    Ok(raw)
}

fn forgejo_pull(v: &Value) -> RawPr {
    let title = text_at(v, "title").unwrap_or_default();
    let draft = at(v, "draft").as_bool() == Some(true) || ["WIP:", "[WIP]"].iter().any(|p| title.to_ascii_uppercase().starts_with(p));
    let state = if at(v, "merged").as_bool() == Some(true) {
        PrStateWord::Merged
    } else if text_at(v, "state").as_deref() == Some("closed") {
        PrStateWord::Closed
    } else if draft {
        PrStateWord::Draft
    } else {
        PrStateWord::Open
    };
    let mergeable = if state == PrStateWord::Open || state == PrStateWord::Draft { at(v, "mergeable").as_bool() } else { None };
    let head_repo = at(v, "head.repo_id");
    RawPr {
        repo: text_at(v, "base.repo.full_name"),
        title,
        url: text_at(v, "html_url"),
        state,
        author: text_at(v, "user.login").unwrap_or_default(),
        head_branch: text_at(v, "head.ref").unwrap_or_default(),
        head_sha: text_at(v, "head.sha"),
        base_branch: text_at(v, "base.ref").unwrap_or_default(),
        is_fork: !head_repo.is_null() && head_repo != at(v, "base.repo_id"),
        mergeable,
        label: mergeable.map(|yes| if yes { MergeLabel::Clean } else { MergeLabel::Conflicts }),
        additions: u64_at(v, "additions").unwrap_or(0),
        deletions: u64_at(v, "deletions").unwrap_or(0),
        changed_files: u64_at(v, "changed_files"),
        commits: u64_at(v, "commits"),
        ..RawPr::default()
    }
}

fn forgejo_files(v: &Value) -> Vec<PrFileSnapshot> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let path = text_at(f, "filename")?;
            let status = match text_at(f, "status").as_deref() {
                Some("added" | "copied") => FileStatus::Added,
                Some("deleted" | "removed") => FileStatus::Removed,
                Some("renamed") => FileStatus::Renamed,
                _ => FileStatus::Modified,
            };
            Some(PrFileSnapshot { path, status, additions: u64_at(f, "additions").unwrap_or(0), deletions: u64_at(f, "deletions").unwrap_or(0) })
        })
        .collect()
}

fn forgejo_reviews(v: &Value) -> Vec<RawReview> {
    v.as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(n, r)| {
            if at(r, "dismissed").as_bool() == Some(true) {
                return None;
            }
            let verdict = match text_at(r, "state").as_deref() {
                Some("APPROVED") => Verdict::Approved,
                Some("REQUEST_CHANGES") => Verdict::ChangesRequested,
                Some("COMMENT") => Verdict::Commented,
                _ => return None,
            };
            Some(RawReview { author: text_at(r, "user.login")?, verdict, at: ms_of(text_at(r, "submitted_at")), seq: n as u64 })
        })
        .collect()
}

fn forgejo_statuses(v: &Value) -> Vec<RawCheck> {
    at(v, "statuses")
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(n, s)| {
            let name = text_at(s, "context")?;
            let state = match text_at(s, "status").or_else(|| text_at(s, "state")).as_deref() {
                Some("success" | "warning") => CheckWord::Passed,
                Some("failure" | "error") => CheckWord::Failed,
                _ => CheckWord::Running,
            };
            let when = ms_of(text_at(s, "updated_at")).or_else(|| ms_of(text_at(s, "created_at")));
            Some(RawCheck { check: PrCheckSnapshot { name, state, url: text_at(s, "target_url"), summary: text_at(s, "description") }, at: when, seq: u64_at(s, "id").unwrap_or(n as u64) })
        })
        .collect()
}

// ----------------------------------------------------------------- actions

/// What the member does to a pull request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrAction {
    Approve,
    RequestChanges,
    Merge,
}

impl PrAction {
    pub fn as_str(self) -> &'static str {
        match self {
            PrAction::Approve => "approve",
            PrAction::RequestChanges => "request_changes",
            PrAction::Merge => "merge",
        }
    }

    /// The outward action it is recorded as.
    fn outward_kind(self) -> &'static str {
        match self {
            PrAction::Approve => "pr_approve",
            PrAction::RequestChanges => "pr_request_changes",
            PrAction::Merge => "pr_merge",
        }
    }
}

/// How a pull request is merged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MergeMethod {
    Squash,
    #[default]
    Merge,
    Rebase,
}

impl MergeMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            MergeMethod::Squash => "squash",
            MergeMethod::Merge => "merge",
            MergeMethod::Rebase => "rebase",
        }
    }
}

/// An action as asked: what, its words, how it merges, and the head the
/// member saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionAsk {
    pub action: PrAction,
    pub comment: Option<String>,
    pub method: MergeMethod,
    pub head_sha: Option<String>,
}

/// A request for changes' words, or an approval's: trimmed, not empty, at
/// most [`COMMENT_MOST`] characters, no control character but a new line
/// or a tab.
pub fn comment_ok(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(WRITE_WHAT.into());
    }
    if text.chars().count() > COMMENT_MOST {
        return Err(format!("{WRITE_WHAT} in at most {COMMENT_MOST} characters"));
    }
    if text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err(format!("{WRITE_WHAT} in plain text"));
    }
    Ok(text.to_owned())
}

/// The action a `integration.pr_action` names, checked before anything is
/// read: its words for a request for changes (and an approval that has
/// some), its merge method (never a rebase on GitLab, `forge` when known),
/// and the head the member saw.
pub fn action_of(args: &Value, forge: Option<ForgeKind>) -> Result<ActionAsk, Rejected> {
    let action = match text_arg(args, "action") {
        Some("approve") => PrAction::Approve,
        Some("request_changes") => PrAction::RequestChanges,
        Some("merge") => PrAction::Merge,
        _ => return Err(Rejected::invalid("`action` is `approve`, `request_changes` or `merge`")),
    };
    let said = match args.get("comment") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => return Err(Rejected::invalid("`comment` is text")),
    };
    let comment = match (action, said) {
        (PrAction::RequestChanges, said) => Some(comment_ok(said.unwrap_or_default()).map_err(Rejected::invalid)?),
        (PrAction::Approve, Some(said)) if !said.trim().is_empty() => Some(comment_ok(said).map_err(Rejected::invalid)?),
        _ => None,
    };
    let method = match text_arg(args, "merge_method") {
        None => MergeMethod::default(),
        Some("squash") => MergeMethod::Squash,
        Some("merge") => MergeMethod::Merge,
        Some("rebase") => MergeMethod::Rebase,
        Some(_) => return Err(Rejected::invalid("`merge_method` is `squash`, `merge` or `rebase`")),
    };
    if action == PrAction::Merge && method == MergeMethod::Rebase && forge == Some(ForgeKind::Gitlab) {
        return Err(Rejected::invalid(GITLAB_NO_REBASE));
    }
    let head_sha = match text_arg(args, "head_sha") {
        Some(sha) if sha_ok(sha) => Some(sha.to_ascii_lowercase()),
        Some(_) => return Err(Rejected::invalid("`head_sha` is the head commit's hash the card shows")),
        None => None,
    };
    Ok(ActionAsk { action, comment, method, head_sha })
}

/// Whether the live pull request takes the action: a merge only of one
/// open and not a draft, a review only of one not closed or merged, and
/// either only while its head is the one the member saw.
pub fn check_live(ask: &ActionAsk, state: PrStateWord, live_head: Option<&str>) -> Result<(), Rejected> {
    let refused = match ask.action {
        PrAction::Merge => matches!(state, PrStateWord::Draft | PrStateWord::Closed | PrStateWord::Merged),
        _ => matches!(state, PrStateWord::Closed | PrStateWord::Merged),
    };
    if refused {
        return Err(Rejected::invalid(format!("Pull request is {}", state.as_str())));
    }
    if let Some(seen) = &ask.head_sha {
        let moved = match live_head {
            Some(live) => !live.to_ascii_lowercase().starts_with(seen.as_str()),
            None => true,
        };
        if moved {
            return Err(Rejected::conflict(HEAD_MOVED));
        }
    }
    Ok(())
}

/// A write's refusal: a head that moved under it said as such, else the
/// forge's words.
fn write_failure(answer: &Answer, what: &str) -> Rejected {
    if answer.status == 409 {
        return Rejected::conflict(HEAD_MOVED);
    }
    Rejected::invalid(failure(answer, what))
}

/// The action done at the forge, against the head checked (`live_head`):
/// a merge's commit, where the forge says one.
async fn write(http: &dyn ForgeHttp, pr: &PrRef, ask: &ActionAsk, live_head: Option<&str>) -> Result<Option<String>, Rejected> {
    let send = |verb: Verb, path: String, body: Value| async move { http.call(verb, path, Some(body)).await.map_err(Rejected::invalid) };
    let comment = ask.comment.clone();
    match (pr.forge, ask.action) {
        (ForgeKind::Github, PrAction::Approve | PrAction::RequestChanges) => {
            let event = if ask.action == PrAction::Approve { "APPROVE" } else { "REQUEST_CHANGES" };
            let mut body = json!({ "event": event });
            if let Some(comment) = &comment {
                body["body"] = json!(comment);
            }
            if let Some(head) = live_head {
                body["commit_id"] = json!(head);
            }
            let answer = send(Verb::Post, format!("/repos/{}/pulls/{}/reviews", pr.repo, pr.number), body).await?;
            if !ok(&answer) {
                return Err(write_failure(&answer, "Reviewing the pull request"));
            }
            Ok(None)
        }
        (ForgeKind::Github, PrAction::Merge) => {
            let mut body = json!({ "merge_method": ask.method.as_str() });
            if let Some(head) = live_head {
                body["sha"] = json!(head);
            }
            let answer = send(Verb::Put, format!("/repos/{}/pulls/{}/merge", pr.repo, pr.number), body).await?;
            if !ok(&answer) {
                return Err(write_failure(&answer, "Merging the pull request"));
            }
            Ok(text_at(&answer.body, "sha").filter(|s| sha_ok(s)))
        }
        (ForgeKind::Gitlab, action) => {
            let base = format!("/projects/{}/merge_requests/{}", pr.slug_encoded(), pr.number);
            match action {
                PrAction::Approve => {
                    let mut body = json!({});
                    if let Some(head) = live_head {
                        body["sha"] = json!(head);
                    }
                    let answer = send(Verb::Post, format!("{base}/approve"), body).await?;
                    if !ok(&answer) {
                        return Err(write_failure(&answer, "Approving the merge request"));
                    }
                    if let Some(comment) = &comment {
                        // Approved either way: the note is best-effort.
                        let _ = send(Verb::Post, format!("{base}/notes"), json!({ "body": comment })).await;
                    }
                    Ok(None)
                }
                PrAction::RequestChanges => {
                    let answer = send(Verb::Post, format!("{base}/discussions"), json!({ "body": comment.unwrap_or_default() })).await?;
                    if !ok(&answer) {
                        return Err(write_failure(&answer, "Asking for changes on the merge request"));
                    }
                    // An approval the member gave before is taken back,
                    // where there is one; none is no refusal.
                    let _ = send(Verb::Post, format!("{base}/unapprove"), json!({})).await;
                    Ok(None)
                }
                PrAction::Merge => {
                    if ask.method == MergeMethod::Rebase {
                        return Err(Rejected::invalid(GITLAB_NO_REBASE));
                    }
                    let mut body = json!({ "squash": ask.method == MergeMethod::Squash });
                    if let Some(head) = live_head {
                        body["sha"] = json!(head);
                    }
                    let answer = send(Verb::Put, format!("{base}/merge"), body).await?;
                    if !ok(&answer) {
                        return Err(write_failure(&answer, "Merging the merge request"));
                    }
                    Ok(text_at(&answer.body, "merge_commit_sha").or_else(|| text_at(&answer.body, "squash_commit_sha")).filter(|s| sha_ok(s)))
                }
            }
        }
        (ForgeKind::Forgejo, PrAction::Approve | PrAction::RequestChanges) => {
            let event = if ask.action == PrAction::Approve { "APPROVED" } else { "REQUEST_CHANGES" };
            let mut body = json!({ "event": event, "body": comment.unwrap_or_default() });
            if let Some(head) = live_head {
                body["commit_id"] = json!(head);
            }
            let answer = send(Verb::Post, format!("/repos/{}/pulls/{}/reviews", pr.repo, pr.number), body).await?;
            if !ok(&answer) {
                return Err(write_failure(&answer, "Reviewing the pull request"));
            }
            Ok(None)
        }
        (ForgeKind::Forgejo, PrAction::Merge) => {
            let mut body = json!({ "Do": ask.method.as_str() });
            if let Some(head) = live_head {
                body["head_commit_id"] = json!(head);
            }
            let answer = send(Verb::Post, format!("/repos/{}/pulls/{}/merge", pr.repo, pr.number), body).await?;
            if !ok(&answer) {
                return Err(write_failure(&answer, "Merging the pull request"));
            }
            Ok(None)
        }
    }
}

/// What an action did at the forge, in words the asker cannot mistake: an
/// approval said to be a review and no merge (its words after), a merge
/// with its commit (7 characters, where the forge said one) and how, a
/// request for changes as such.
pub fn forge_note(ask: &ActionAsk, forge: ForgeKind, merge_sha: Option<&str>) -> String {
    let on = forge.name();
    match ask.action {
        PrAction::Approve => match ask.comment.as_deref() {
            Some(said) => format!("Approved as a review on {on}; not merged. Review comment: {said}"),
            None => format!("Approved as a review on {on}; not merged"),
        },
        PrAction::Merge => match merge_sha {
            Some(sha) => format!("Merged on {on} ({}) via {}", &sha[..sha.len().min(7)], ask.method.as_str()),
            None => format!("Merged on {on} via {}", ask.method.as_str()),
        },
        PrAction::RequestChanges => format!("Changes requested on {on}"),
    }
}

/// How the ask that pins a card is settled once its action is done: its
/// answer's value, the way it came in (`through`, the action's own kind)
/// and its note, which always says what was done at the forge
/// ([`forge_note`]). An approval is a yes only on a part that asked for
/// one (`part_kind`, [`PartSpec::outward_kind_on_yes`], says `pr_approve`):
/// on one that asked for a merge, or never said what its yes records, it is
/// the note's words, so an asker that reads the answer alone never takes a
/// review for the go-ahead to merge. A merge is a yes unless the part's yes
/// records something else, so the record never stamps an action that was
/// not done. A request for changes is the words asked for.
pub fn settlement(ask: &ActionAsk, forge: ForgeKind, merge_sha: Option<&str>, part_kind: Option<&str>) -> (Value, &'static str, String) {
    let note = forge_note(ask, forge, merge_sha);
    let through = ask.action.outward_kind();
    let value = match ask.action {
        PrAction::RequestChanges => json!({ "kind": "text", "text": format!("Changes requested: {}", ask.comment.as_deref().unwrap_or_default()) }),
        PrAction::Approve if part_kind != Some(through) => json!({ "kind": "text", "text": note }),
        PrAction::Merge if part_kind.is_some_and(|kind| kind != through) => json!({ "kind": "text", "text": note }),
        _ => json!({ "kind": "yes" }),
    };
    (value, through, note)
}

/// The part of an ask an action settles, checked as the record will check
/// the answer: the ask not withdrawn and the member's (not Hive's, not
/// another member's), the part there, active, unanswered, a pre-flight
/// approval, and not rewritten since the member read it (`expect_rev`). An
/// ask answered already still takes an optional part of it left open.
pub fn open_part<'a>(ask: &'a Ask, part: &str, expect_rev: Option<Revision>, member: &MemberId) -> Result<&'a pill_proto::Part, Rejected> {
    if ask.state == AskState::Withdrawn {
        return Err(Rejected::conflict("the ask was withdrawn"));
    }
    if ask.for_hive.is_some() {
        return Err(Rejected::not_allowed("this ask is for Hive"));
    }
    if ask.to.as_ref().is_some_and(|to| to != member) {
        return Err(Rejected::not_allowed("this ask is for another member"));
    }
    let Some(found) = ask.parts.iter().find(|p| p.id == part) else {
        return Err(Rejected::invalid(format!("the ask has no part `{part}`")));
    };
    if !ask.part_is_active(part) {
        return Err(Rejected::conflict(format!("that part (`{part}`) is not active under the current answers")));
    }
    if found.answer.is_some() {
        return Err(Rejected::conflict("that part is answered already"));
    }
    if !matches!(found.spec, PartSpec::PreflightApproval { .. }) {
        return Err(Rejected::invalid("that part is no pre-flight approval"));
    }
    if expect_rev.is_some_and(|seen| found.changed_rev() > seen) {
        return Err(Rejected::conflict("this part was updated while you were answering: review the new wording and answer again"));
    }
    Ok(found)
}

// ---------------------------------------------------------------- profiles

/// A forge profile the caller's place may use, with what it may do there.
#[derive(Clone, Debug)]
pub(crate) struct Usable {
    pub profile: IntegrationProfileRow,
    /// Its forge's host ([`IntegrationProfileRow::forge_site`]).
    pub host: String,
    pub base_url: Option<String>,
    /// The lower of the place's grant and the profile's own.
    pub tier: CapabilityTier,
    /// The machine that keeps it: its own, else its connection's.
    pub node: Option<NodeId>,
}

impl Usable {
    /// Whether `named` names its profile (by id, slug or name, any case).
    fn goes_by(&self, named: &str) -> bool {
        self.profile.id.as_str() == named || self.profile.slug.eq_ignore_ascii_case(named) || self.profile.name.trim().eq_ignore_ascii_case(named.trim())
    }

    /// Whether it is for `host` (none: any).
    fn on_host(&self, host: Option<&str>) -> bool {
        host.is_none_or(|h| same_server(&self.host, h))
    }

    /// Why it does not read a pull request on `host`, another's.
    fn elsewhere(&self, forge: ForgeKind, host: Option<&str>) -> String {
        format!("{} profile {} is for {}, not {}", forge.name(), self.profile.name.trim(), self.host, host.unwrap_or_default())
    }

    fn read_as(&self) -> ReadAs {
        ReadAs { profile_id: Some(self.profile.id.to_string()), profile_name: Some(self.profile.name.trim().to_owned()), base_url: self.base_url.clone() }
    }
}

/// The host a project's repository link names, where its address names one.
fn link_host(repo: &str) -> Option<String> {
    let repo = repo.trim().to_ascii_lowercase();
    if let Some((_, rest)) = repo.split_once("://") {
        let authority = rest.split('/').next().unwrap_or_default();
        return Some(authority.rsplit_once('@').map_or(authority, |(_, h)| h).to_owned());
    }
    let rest = repo.rsplit_once('@').map(|(_, rest)| rest)?;
    rest.split_once(':').map(|(host, _)| host.to_owned())
}

/// The profile that reads `repo`, never guessed: the one named (by id, slug
/// or name, any case), else the one the project's repository link names,
/// else the only one on the pull request's host; refused when none is, or
/// when several are and none was named, naming those there are.
pub(crate) fn choose<'a>(forge: ForgeKind, host: Option<&str>, repo: &str, named: Option<&str>, usable: &'a [Usable], links: &[RepoLink]) -> Result<&'a Usable, String> {
    let on_host = |u: &&Usable| u.on_host(host);
    if let Some(named) = named {
        let found = usable
            .iter()
            .find(|u| u.goes_by(named))
            .ok_or_else(|| format!("{} has no profile {named:?} given here (not found, or not given to this place): `integration_catalog` lists those there are", forge.name()))?;
        if !on_host(&found) {
            return Err(found.elsewhere(forge, host));
        }
        return Ok(found);
    }
    let here: Vec<&Usable> = usable.iter().filter(on_host).collect();
    let wanted = crate::sandbox_git::repo_key(repo);
    for link in links {
        if crate::sandbox_git::repo_key(&link.repo) != wanted {
            continue;
        }
        if link_host(&link.repo).is_some_and(|h| host.is_some_and(|host| !same_server(&h, host))) {
            continue;
        }
        if let Some(found) = link.profile.as_ref().and_then(|id| here.iter().find(|u| &u.profile.id == id).copied()) {
            return Ok(found);
        }
    }
    match here.as_slice() {
        [one] => Ok(*one),
        [] => Err(format!(
            "no {} profile{} is given to this place: connect {} in Settings, Integrations, or ask the owner for one (`integration_request_access`)",
            forge.name(),
            host.map(|h| format!(" on {h}")).unwrap_or_default(),
            forge.name()
        )),
        several => {
            let names: Vec<String> = several.iter().map(|u| u.profile.name.trim().to_owned()).collect();
            Err(format!("several {} profiles may read {repo} here ({}): name one with `profile`", forge.name(), names.join(", ")))
        }
    }
}

/// The profile a call reads a pull request as ([`choose`]), with the
/// repository's path as that profile's forge knows it: a GitLab link under
/// a relative URL root (`https://host/gitlab/g/r/-/merge_requests/5`)
/// without that root ([`under_root`]), the chosen profile's own, never
/// another's on the same host.
pub(crate) fn choose_rooted<'a>(asked: &PrAsk, named: Option<&str>, usable: &'a [Usable], links: &[RepoLink]) -> Result<(&'a Usable, String), String> {
    let host = asked.host.as_deref();
    let rooted = |u: &Usable| (asked.forge == ForgeKind::Gitlab && host.is_some()).then(|| under_root(&asked.repo, u.base_url.as_deref())).flatten();
    let refused = match choose(asked.forge, host, &asked.repo, named, usable, links) {
        Ok(chosen) => return Ok((chosen, rooted(chosen).unwrap_or_else(|| asked.repo.clone()))),
        Err(refused) => refused,
    };
    // Several there: the project's repository link may name one, by the
    // path without that one's own root.
    for repo in usable.iter().filter(|u| host.is_some() && u.on_host(host)).filter_map(rooted) {
        if let Ok(chosen) = choose(asked.forge, host, &repo, named, usable, links) {
            if rooted(chosen).as_deref() == Some(repo.as_str()) {
                return Ok((chosen, repo));
            }
        }
    }
    Err(refused)
}

/// The profile among `usable` a hint names (an ask's, a card's last), when
/// it still may be used (and `fits`): never an error, the ordinary choice
/// goes on.
fn hinted<'a>(usable: &'a [Usable], host: &str, hints: &[Option<String>], fits: impl Fn(&Usable) -> bool) -> Option<&'a Usable> {
    hints.iter().flatten().map(String::as_str).find_map(|hint| usable.iter().find(|u| u.on_host(Some(host)) && (u.profile.id.as_str() == hint || u.profile.slug.eq_ignore_ascii_case(hint)) && fits(u)))
}

/// The profile an ask's part names ([`part_pins`]): its id, else its
/// `profile`; none when it names neither.
fn asked_profile(hints: &[Option<String>]) -> Option<&str> {
    hints.iter().flatten().map(|hint| hint.trim()).find(|hint| !hint.is_empty())
}

/// The profile an action writes as: the one named (by the member, else by
/// the ask it settles: [`asked_profile`]), refused when it is read-only
/// here or not given here, never another in its place; else a hint's (the
/// profile the card was last read as) that may write (Standard or above),
/// a read-only hint passed over; else [`choose`]n among those that may
/// write, refused as read-only ([`READ_ONLY`]) when only read-only ones
/// are there.
pub(crate) fn writer(pr: &PrRef, named: Option<&str>, hints: &[Option<String>], usable: &[Usable], links: &[RepoLink]) -> Result<Usable, Rejected> {
    let writes = |u: &Usable| u.tier >= CapabilityTier::Standard;
    if named.is_some() {
        let found = choose(pr.forge, Some(&pr.host), &pr.repo, named, usable, links).map_err(Rejected::invalid)?;
        return if writes(found) { Ok(found.clone()) } else { Err(Rejected::invalid(READ_ONLY)) };
    }
    if let Some(found) = hinted(usable, &pr.host, hints, writes) {
        return Ok(found.clone());
    }
    let writers: Vec<Usable> = usable.iter().filter(|&u| writes(u)).cloned().collect();
    match choose(pr.forge, Some(&pr.host), &pr.repo, None, &writers, links) {
        Ok(found) => Ok(found.clone()),
        // None on its host may write, but some read: said as read-only.
        Err(why) => {
            let on_host = |u: &Usable| u.on_host(Some(&pr.host));
            let reads_only = !writers.iter().any(on_host) && usable.iter().any(on_host);
            Err(Rejected::invalid(if reads_only { READ_ONLY.to_owned() } else { why }))
        }
    }
}

/// What a caller's place holds for one forge: the profiles it may use, its
/// project's repository links, and its project.
struct Reach {
    usable: Vec<Usable>,
    /// Those a thread is given that cannot run now (signed out, locked):
    /// [`refused`] says so. None for a place's.
    unavailable: Vec<(Usable, Unavailable)>,
    links: Vec<RepoLink>,
    project: Option<ProjectId>,
}

fn usable_of(profile: IntegrationProfileRow, grant: CapabilityTier, node: Option<NodeId>) -> Option<Usable> {
    let site = profile.forge_site()?;
    let tier = grant.min(profile.capability_tier);
    Some(Usable { host: site.host, base_url: site.base_url, tier, node, profile })
}

fn links_of(store: &pill_record::SqliteStore, project: Option<&ProjectId>) -> Result<Vec<RepoLink>, pill_record::StoreError> {
    Ok(match project {
        Some(id) => store.find::<pill_proto::Project>(id.as_str())?.map(|p| p.settings.repos).unwrap_or_default(),
        None => Vec::new(),
    })
}

/// What a thread may use of a forge, where it runs.
async fn reach_of_thread(way: &WayIn, thread: &ThreadId, forge: ForgeKind) -> Result<Reach, String> {
    let (id, now) = (thread.clone(), way.clock.now());
    way.record
        .read(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(Err(format!("there is no thread {id}"))) };
            if row.contact_conversation() {
                return Ok(Err("this conversation does not use the forges".to_owned()));
            }
            let Some(runtime) = crate::access_policy::runtime_of(store, &row)? else { return Ok(Err(super::RUNTIME_UNKNOWN.to_owned())) };
            let profiles = store.integration_profiles_of(forge.id())?;
            let Granted { usable, unavailable } = super::granted(store, &id, forge.id(), &profiles, Some(&runtime), now)?;
            let usable = usable.into_iter().filter_map(|(profile, access)| usable_of(profile?, access.capability_tier, access.node_id)).collect();
            let unavailable = unavailable.into_iter().filter_map(|one| Some((usable_of(one.0.clone()?, one.1.capability_tier, one.1.node_id.clone())?, one))).collect();
            let links = links_of(store, row.project.as_ref())?;
            Ok(Ok(Reach { usable, unavailable, links, project: row.project.clone() }))
        })
        .await
        .map_err(|err| err.to_string())?
}

/// What a place (a card's project, else Personal & Home) may use of a
/// forge, as Settings gives it.
async fn reach_of_place(way: &WayIn, project: Option<ProjectId>, forge: ForgeKind) -> Result<Reach, String> {
    let now = way.clock.now();
    way.record
        .read(move |store| {
            let place = match &project {
                Some(project) => IntegrationPlace::Project { project: project.clone() },
                None => IntegrationPlace::Home,
            };
            let mut usable = Vec::new();
            for profile in store.integration_profiles_of(forge.id())? {
                if let Some(access) = pill_record::resolve_integration_access_for_place(store, &place, forge.id(), Some(&profile.id), now)? {
                    usable.extend(usable_of(profile, access.capability_tier, access.node_id.clone()));
                }
            }
            let links = links_of(store, project.as_ref())?;
            Ok(Reach { usable, unavailable: Vec::new(), links, project })
        })
        .await
        .map_err(|err| err.to_string())
}

/// Why no profile was chosen ([`choose`] said `why`): where what the call
/// asked for (the profile `named`, else any on `host`) is given to the
/// thread but signed out or locked, that; else `why`, as it stands, which
/// tells no profile the thread is not given apart.
async fn refused(way: &WayIn, reach: &Reach, forge: ForgeKind, host: Option<&str>, named: Option<&str>, why: String) -> String {
    let asked = |u: &Usable| named.map_or_else(|| u.on_host(host), |named| u.goes_by(named));
    if reach.usable.iter().any(asked) {
        return why;
    }
    let held: Vec<&(Usable, Unavailable)> = reach.unavailable.iter().filter(|(u, _)| asked(u)).collect();
    // Signed in, it still would not read there.
    if let Some((other, _)) = held.iter().find(|(u, _)| !u.on_host(host)) {
        return other.elsewhere(forge, host);
    }
    if held.is_empty() {
        return why;
    }
    let held: Vec<Unavailable> = held.into_iter().map(|(_, one)| one.clone()).collect();
    // The hub itself reads a forge, so it is reached from anywhere.
    let said = way.record.read(move |store| Ok(super::unavailable_said(store, forge.id(), &held.iter().map(|one| (one, None)).collect::<Vec<_>>()))).await;
    said.unwrap_or(why)
}

/// The profile's token for its forge's API, for this call alone: its app
/// sign-in's kept secret, else its own token or its CLI's sign-in asked of
/// its machine. Never kept; a reason names no token.
async fn token_of(way: &WayIn, forges: &crate::git::Forges, usable: &Usable, account: &pill_proto::GitAccount) -> Result<String, String> {
    let profile = &usable.profile;
    let named = format!("{} profile {}", profile.integration_id, profile.name.trim());
    let mut why: Vec<String> = Vec::new();
    let sign_in = profile.git_config.as_ref().and_then(|g| g.sign_in.clone());
    if let Some(pill_proto::GitSignIn::App { secret_ref, .. }) = &sign_in {
        if !secret_ref.trim().is_empty() {
            match way.keys.secret(secret_ref).map(|(value, _)| value.trim().to_owned()) {
                Some(value) if !value.is_empty() && !value.chars().any(|c| c.is_control() || c.is_whitespace()) => return Ok(value),
                _ => why.push(format!("no token is kept for {named}; sign it in again in Settings")),
            }
        }
    }
    let name_of = |node: &NodeId| way.keys.nodes().into_iter().find(|p| p.id == *node).map(|p| p.name.trim().to_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| node.to_string());
    let forge_kept = pill_proto::integrations_exec::GIT_TOKEN_SECRETS.iter().any(|(id, _)| *id == profile.integration_id);
    if let Some(node) = usable.node.as_ref().filter(|_| forge_kept) {
        match forges.profile_token(node, &name_of(node), &profile.id, &profile.integration_id, &profile.slug, &usable.host, crate::git::TOKEN_WAIT).await {
            Ok(token) => return Ok(token),
            Err(reason) => why.push(reason),
        }
    }
    if let Some(pill_proto::GitSignIn::Cli { node, .. }) = &sign_in {
        match forges.cli_token(account, &name_of(node), crate::git::TOKEN_WAIT).await {
            Ok(token) => return Ok(token),
            Err(reason) => why.push(reason),
        }
    }
    let said = if why.is_empty() { format!("{named} keeps no sign-in Pill can use for its forge's API: sign it in in Settings, Integrations") } else { why.join("; ") };
    Err(crate::git::scrub_forge_tokens(&said))
}

/// Whether a profile's API base is on its own forge over `https://`: its
/// host, or the API host its forge's shape names for it (`api.github.com`).
fn api_on_own_forge(base: &str, host: &str, api: &pill_proto::wire::ForgeApi) -> bool {
    let Some(at) = url_host(base) else { return false };
    same_server(&at, host) || api.hosts.get(&forge_host_of(host)).and_then(|own| url_host(own)).is_some_and(|own| same_server(&own, &at))
}

/// The hub's client to a profile's forge, signed as it.
async fn client_for(way: &WayIn, usable: &Usable) -> Result<ApiHttp, String> {
    let forges = way.forges.get().cloned().ok_or("the hub is still starting: retry in a moment")?;
    let name = usable.profile.name.trim().to_owned();
    let account = crate::sandbox_git::account_of_profile(&usable.profile).ok_or_else(|| format!("forge profile {name} names no forge site"))?;
    let api = crate::git::forge_of(forges.clis(), &account).and_then(|f| f.api.clone()).ok_or_else(|| format!("Pill has no API shape for {}", account.forge.as_str()))?;
    let base = crate::git::Forges::base(&api, &account);
    if !api_on_own_forge(&base, &usable.host, &api) {
        return Err(format!("forge profile {name}'s API is not on {} over https://", usable.host));
    }
    let token = token_of(way, &forges, usable, &account).await?;
    let value = api.auth.replace("{token}", &token);
    Ok(ApiHttp { forges, base, header: api.header.clone(), value, token })
}

// -------------------------------------------------------------------- book

/// Where a card is kept and an ask settled: the record, as the caller
/// ([`WayBook`]), or a test's.
pub(crate) trait PrBook: Sync {
    /// A command, as the caller.
    fn send(&self, name: &'static str, args: Value) -> BoxFuture<'_, Result<Output, Rejected>>;
    fn deliverable(&self, id: DeliverableId) -> BoxFuture<'_, Result<Option<Deliverable>, String>>;
    fn ask(&self, id: AskId) -> BoxFuture<'_, Result<Option<Ask>, String>>;
    /// Bytes kept as a file, in `project` when there is one.
    fn keep(&self, bytes: Vec<u8>, name: String, project: Option<ProjectId>) -> BoxFuture<'_, Result<AttachmentId, String>>;
    /// A kept file let go of: a revision refused.
    fn forget(&self, attachment: AttachmentId) -> BoxFuture<'_, ()>;
    /// A deliverable's head revision's bytes, where they are read.
    fn head(&self, deliverable: Deliverable) -> BoxFuture<'_, Option<Vec<u8>>>;
    /// The time now: when a card is fetched again after a write.
    fn now(&self) -> Millis;
}

/// The record, as a thread or the member.
struct WayBook<'a> {
    way: &'a WayIn,
    actor: Actor,
}

impl PrBook for WayBook<'_> {
    fn send(&self, name: &'static str, args: Value) -> BoxFuture<'_, Result<Output, Rejected>> {
        Box::pin(async move { Box::pin(self.way.send(self.actor.clone(), None, name, args, Vec::new())).await.map(|applied| applied.output) })
    }

    fn deliverable(&self, id: DeliverableId) -> BoxFuture<'_, Result<Option<Deliverable>, String>> {
        Box::pin(async move { self.way.record.read_fast(move |store| store.find::<Deliverable>(id.as_str())).await.map_err(|err| err.to_string()) })
    }

    fn ask(&self, id: AskId) -> BoxFuture<'_, Result<Option<Ask>, String>> {
        Box::pin(async move { self.way.record.read_fast(move |store| store.find::<Ask>(id.as_str())).await.map_err(|err| err.to_string()) })
    }

    fn keep(&self, bytes: Vec<u8>, name: String, project: Option<ProjectId>) -> BoxFuture<'_, Result<AttachmentId, String>> {
        Box::pin(async move { crate::deliverables::keep_new(self.way, &bytes, &name, MEDIA_TYPE, project.as_ref()).await.map_err(|err| err.to_string()) })
    }

    fn forget(&self, attachment: AttachmentId) -> BoxFuture<'_, ()> {
        Box::pin(async move { crate::deliverables::forget_kept(self.way, &attachment).await })
    }

    fn head(&self, deliverable: Deliverable) -> BoxFuture<'_, Option<Vec<u8>>> {
        Box::pin(async move {
            let head = deliverable.head_revision.clone()?;
            let revision = self.way.record.read_fast(move |store| store.find::<pill_proto::DeliverableRevision>(head.as_str())).await.ok()??;
            crate::deliverables::materialized(self.way, &self.way.record, &deliverable, revision).await.ok()
        })
    }

    fn now(&self) -> Millis {
        self.way.clock.now()
    }
}

/// One lock per pull request (`(host, repo, number)`): two keeps of one
/// card at once never both register it nor race its revisions, and an
/// action is checked and done with nothing else at its card meanwhile.
fn pr_lock(pr: &PrRef) -> Arc<tokio::sync::Mutex<()>> {
    type PrLockMap = std::collections::HashMap<(String, String, u64), Arc<tokio::sync::Mutex<()>>>;
    static LOCKS: std::sync::LazyLock<std::sync::Mutex<PrLockMap>> = std::sync::LazyLock::new(Default::default);
    let mut locks = LOCKS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // Those no one holds or waits on are let go.
    locks.retain(|_, lock| Arc::strong_count(lock) > 1);
    locks.entry(pr.key()).or_default().clone()
}

/// A card kept: its deliverable, the revision that holds it, and whether
/// that revision is new.
#[derive(Clone, Debug)]
pub(crate) struct Kept {
    pub deliverable: DeliverableId,
    pub revision: DeliverableRevisionId,
    pub revision_number: u64,
    pub changed: bool,
    pub snapshot: PullRequestSnapshotV1,
}

impl Kept {
    fn json(&self) -> Value {
        json!({ "deliverable": self.deliverable, "revision": self.revision, "revision_number": self.revision_number, "changed": self.changed, "snapshot": self.snapshot })
    }

    fn output(&self) -> Output {
        Output::IntegrationPrSnapshot { deliverable: self.deliverable.clone(), revision: self.revision.clone(), revision_number: self.revision_number, changed: self.changed, snapshot: serde_json::to_value(&self.snapshot).unwrap_or(Value::Null) }
    }
}

/// `snapshot` kept as its pull request's card, the caller holding its
/// [`pr_lock`]: registered once per pull request (`existing` none: as the
/// caller, in its project; the same found again), brought back if
/// archived, and committed as its next revision over the head only when
/// what it says changed (its [`PullRequestSnapshotV1::content_key`], the
/// head's external version). A head that moved meanwhile is read again
/// and the commit tried once more over it.
pub(crate) async fn keep_snapshot(book: &dyn PrBook, existing: Option<DeliverableId>, pr: &PrRef, mut snapshot: PullRequestSnapshotV1) -> Result<Kept, String> {
    let external_id = pr.external_id();
    let id = match existing {
        Some(id) => id,
        None => {
            let args = json!({
                "name": PrRef::deliverable_name(&snapshot),
                "media_type": MEDIA_TYPE,
                "source": { "kind": "provider", "provider": pr.forge.id(), "external_id": external_id, "url": snapshot.url },
            });
            match book.send("deliverable.register", args).await.map_err(|refused| refused.to_string())? {
                Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable,
                _ => return Err("the record answered the registration with something else".into()),
            }
        }
    };
    let mut row = book.deliverable(id.clone()).await?.ok_or_else(|| format!("there is no deliverable {id}"))?;
    if media_essence(&row.media_type) != MEDIA_TYPE {
        return Err(format!("{id} already holds this pull request as {}", row.media_type));
    }
    if pr_of_source(&row.source).is_none_or(|of| of.external_id() != external_id) {
        return Err(format!("{id} is not this pull request's card"));
    }
    if row.archived {
        book.send("deliverable.archive", json!({ "deliverable": id, "archived": false })).await.map_err(|refused| refused.to_string())?;
    }
    let key = snapshot.content_key();
    for attempt in 0..2 {
        if let (Some(head), true) = (&row.head_revision, row.external_version.as_deref() == Some(key.as_str())) {
            snapshot.revision = row.revision_count;
            return Ok(Kept { deliverable: id, revision: head.clone(), revision_number: row.revision_count, changed: false, snapshot });
        }
        snapshot.revision = row.revision_count + 1;
        let bytes = serde_json::to_vec_pretty(&snapshot).map_err(|_| "the card could not be written".to_owned())?;
        let sha256 = pill_proto::sha256_hex(&bytes);
        let attachment = book.keep(bytes.clone(), format!("pr-{}-{}-rev-{}.json", pr.forge.id(), pr.number, snapshot.revision), row.project.clone()).await?;
        let mut commit = json!({
            "deliverable": id,
            "state": "committed",
            "content_ref": { "kind": "attachment", "attachment": attachment },
            "sha256": sha256,
            "byte_size": bytes.len(),
            "summary": snapshot.summary(),
            "external_version": key,
        });
        if let Some(head) = &row.head_revision {
            commit["expect_head"] = json!(head);
            commit["parents"] = json!([head]);
        }
        match book.send("deliverable.commit_revision", commit).await {
            Ok(Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, seq, .. } }) => {
                return Ok(Kept { deliverable: id, revision, revision_number: seq, changed: true, snapshot });
            }
            // The head moved under it: read once more and build on the
            // head as it is now (which may already say the same).
            Err(Rejected::Conflict { .. }) if attempt == 0 => {
                book.forget(attachment).await;
                row = book.deliverable(id.clone()).await?.ok_or_else(|| format!("there is no deliverable {id}"))?;
            }
            Ok(_) => {
                book.forget(attachment).await;
                return Err("the record answered the revision with something else".into());
            }
            Err(refused) => {
                book.forget(attachment).await;
                return Err(refused.to_string());
            }
        }
    }
    Err("the card's head kept moving: try again".into())
}

/// The profile a card was last read as, from its head's snapshot.
async fn last_profile(book: &dyn PrBook, row: &Deliverable) -> Option<String> {
    let bytes = book.head(row.clone()).await?;
    serde_json::from_slice::<Value>(&bytes).ok()?.get("profile_id")?.as_str().map(str::to_owned)
}

// -------------------------------------------------------------- the tools

/// The forge tools, found with `tool_find` as the other integration tools
/// are.
pub fn specs() -> Vec<ToolSpec> {
    let text = |description: &str| json!({ "type": "string", "description": description });
    vec![
        ToolSpec {
            name: SNAPSHOT_TOOL.to_owned(),
            description: "Keep a GitHub, GitLab or Forgejo pull request as a live deliverable (state, diff, checks, reviews), revised on change. Approving or merging is the member's: raise a `preflight_approval` ask (category `pull_request`) pinning it (media_type application/vnd.pill.pull-request+json).".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": {
                    "url": text("The pull request's link."),
                    "forge": { "type": "string", "enum": ["github", "gitlab", "forgejo"], "description": "With `repo` and `number`, instead of `url`." },
                    "repo": text("`owner/name` (GitLab: `group/sub/name`)."),
                    "number": { "type": "integer", "description": "Its number (GitLab: the merge request's iid)." },
                    "profile_id": text("The forge profile to read it as, by id."),
                    "profile": text("Or by slug or name; left out: the project's repository link, else the only one."),
                    "include_files": { "type": "boolean", "description": "List its changed files (default true)." },
                },
            })),
            label: Some("Kept a pull request card".to_owned()),
            reads: false,
        },
        ToolSpec {
            name: REFRESH_TOOL.to_owned(),
            description: "Fetch a pull request card's pull request from its forge again, adding a revision when it changed.".to_owned(),
            input: crate::tools::compact_schema(json!({
                "type": "object",
                "properties": { "deliverable": text("The card's deliverable id.") },
                "required": ["deliverable"],
            })),
            label: Some("Refreshed a pull request card".to_owned()),
            reads: false,
        },
    ]
}

/// One call of a forge tool by `thread`.
pub async fn call(way: &WayIn, thread: &ThreadId, tool: &str, args: &Value) -> Result<Value, String> {
    match tool {
        SNAPSHOT_TOOL => snapshot_tool(way, thread, args).await,
        REFRESH_TOOL => refresh_tool(way, thread, args).await,
        other => Err(format!("`{other}` is not a forge tool")),
    }
}

/// A `bool` argument, `default` when absent.
fn flag(args: &Value, name: &str, default: bool) -> Result<bool, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("`{name}` is true or false")),
    }
}

/// `integration_pr_snapshot`.
async fn snapshot_tool(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let mut asked = pr_of_args(args)?;
    let include_files = flag(args, "include_files", true)?;
    let named = text_arg(args, "profile_id").or_else(|| text_arg(args, "profile"));
    let reach = reach_of_thread(way, thread, asked.forge).await?;
    let (chosen, repo) = match choose_rooted(&asked, named, &reach.usable, &reach.links) {
        Ok((chosen, repo)) => (chosen.clone(), repo),
        Err(why) => return Err(refused(way, &reach, asked.forge, asked.host.as_deref(), named, why).await),
    };
    asked.repo = repo;
    let pr = asked.on(asked.host.as_deref().unwrap_or(&chosen.host));
    let http = client_for(way, &chosen).await?;
    let book = WayBook { way, actor: Actor::Thread { thread: thread.clone() } };
    let lock = pr_lock(&pr);
    let _held = lock.lock().await;
    let raw = fetch(&http, &pr, include_files).await?;
    let snapshot = finish(raw, &pr, &chosen.read_as(), way.clock.now());
    // Found again by its source when it is kept already.
    Ok(keep_snapshot(&book, None, &pr, snapshot).await?.json())
}

/// A card's deliverable and its pull request, or why it is none.
fn card_of(row: &Deliverable) -> Result<PrRef, String> {
    let DeliverableSource::Provider { provider, .. } = &row.source else { return Err(format!("{} is not a pull request's card", row.id)) };
    if !is_pr_snapshot(provider, &row.media_type) {
        return Err(format!("{} is not a pull request's card", row.id));
    }
    pr_of_source(&row.source).ok_or_else(|| format!("{} names no pull request Pill reads", row.id))
}

/// A card fetched again and kept, its lock held: as the profile named, the
/// hints say (an ask's, the card's last), its repository link names or the
/// only one there is.
async fn refresh_card(way: &WayIn, book: &dyn PrBook, row: &Deliverable, reach: &Reach, named: Option<&str>, hints: &[Option<String>]) -> Result<Kept, String> {
    let pr = card_of(row)?;
    let mut hints = hints.to_vec();
    hints.push(last_profile(book, row).await);
    let chosen = match named {
        Some(_) => choose(pr.forge, Some(&pr.host), &pr.repo, named, &reach.usable, &reach.links),
        None => match hinted(&reach.usable, &pr.host, &hints, |_| true) {
            Some(found) => Ok(found),
            None => choose(pr.forge, Some(&pr.host), &pr.repo, None, &reach.usable, &reach.links),
        },
    };
    let chosen = match chosen {
        Ok(chosen) => chosen.clone(),
        Err(why) => return Err(refused(way, reach, pr.forge, Some(&pr.host), named, why).await),
    };
    let http = client_for(way, &chosen).await?;
    let lock = pr_lock(&pr);
    let _held = lock.lock().await;
    let raw = fetch(&http, &pr, true).await?;
    let snapshot = finish(raw, &pr, &chosen.read_as(), way.clock.now());
    keep_snapshot(book, Some(row.id.clone()), &pr, snapshot).await
}

/// `integration_pr_refresh`.
async fn refresh_tool(way: &WayIn, thread: &ThreadId, args: &Value) -> Result<Value, String> {
    let id: DeliverableId = text_arg(args, "deliverable").and_then(|d| d.parse().ok()).ok_or("`deliverable` is the card's deliverable id")?;
    let book = WayBook { way, actor: Actor::Thread { thread: thread.clone() } };
    let row = book.deliverable(id.clone()).await?.ok_or_else(|| format!("there is no deliverable {id} here"))?;
    let pr = card_of(&row)?;
    let reach = reach_of_thread(way, thread, pr.forge).await?;
    // Its own project's cards alone.
    if row.project != reach.project {
        return Err(format!("there is no deliverable {id} here"));
    }
    Ok(refresh_card(way, &book, &row, &reach, None, &[]).await?.json())
}

// ----------------------------------------------------- the member's commands

/// `integration.pr_refresh` or `integration.pr_action`, the member's alone.
pub async fn command(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Option<Result<Applied, Rejected>> {
    use pill_proto::integrations_exec::{PR_ACTION_COMMAND, PR_REFRESH_COMMAND};
    if name != PR_REFRESH_COMMAND && name != PR_ACTION_COMMAND {
        return None;
    }
    let Actor::Member { member } = actor else { return Some(Err(Rejected::MembersOnly { command: name.to_owned() })) };
    Some(if name == PR_REFRESH_COMMAND { pr_refresh(way, member, args).await } else { pr_action(way, member, args).await })
}

fn applied(way: &WayIn, output: Output) -> Applied {
    Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false }
}

/// An ask and its part a command names, with the revision its card was
/// read at.
#[derive(Clone, Debug)]
pub(crate) struct AskAt {
    pub ask: AskId,
    pub part: String,
    pub expect_rev: Option<Revision>,
}

fn ask_at(args: &Value) -> Result<Option<AskAt>, Rejected> {
    match (text_arg(args, "ask"), text_arg(args, "part")) {
        (None, None) => Ok(None),
        (Some(ask), Some(part)) => {
            let ask: AskId = ask.parse().map_err(|_| Rejected::invalid("`ask` is an ask's id"))?;
            let expect_rev = match args.get("expect_rev") {
                None | Some(Value::Null) => None,
                Some(rev) => Some(serde_json::from_value::<Revision>(rev.clone()).map_err(|_| Rejected::invalid("`expect_rev` is the ask's revision as it was read"))?),
            };
            Ok(Some(AskAt { ask, part: part.to_owned(), expect_rev }))
        }
        _ => Err(Rejected::invalid("name the `ask` and its `part` together")),
    }
}

/// What a pre-flight part pins, in its order (each with whether its pin
/// says it is a pull request), and the profile it names.
fn part_pins(spec: &PartSpec) -> (Vec<(DeliverableId, bool)>, Vec<Option<String>>) {
    let PartSpec::PreflightApproval { deliverables, profile_id, profile, .. } = spec else { return (Vec::new(), Vec::new()) };
    let pins = deliverables.iter().map(|pinned| (pinned.deliverable.clone(), pinned.media_type.as_deref().is_some_and(|m| media_essence(m) == MEDIA_TYPE))).collect();
    (pins, vec![profile_id.as_ref().map(|p| p.to_string()), profile.clone()])
}

/// The card a member's command names, with the profile hints the ask's
/// part gives: `deliverable` (pinned on that part, when one is named), else
/// the part's first pin that says it is a pull request or is a pull
/// request's card, and that one alone. Either is a forge's own card (a
/// GitHub, GitLab or Forgejo provider document of [`MEDIA_TYPE`]) or
/// refused: a pin that only says it is a pull request (a thread's file,
/// drawn as the card) is never passed over for a later pin, so what is
/// acted on is the card the member was shown.
async fn card_named(book: &dyn PrBook, args: &Value, at: Option<&AskAt>) -> Result<(Deliverable, Vec<Option<String>>), Rejected> {
    let named: Option<DeliverableId> = match text_arg(args, "deliverable") {
        Some(d) => Some(d.parse().map_err(|_| Rejected::invalid("`deliverable` is the card's deliverable id"))?),
        None => None,
    };
    let (pinned, hints) = match at {
        Some(at) => {
            let ask = book.ask(at.ask.clone()).await.map_err(Rejected::invalid)?.ok_or_else(|| Rejected::invalid(format!("there is no ask {}", at.ask)))?;
            let part = ask.parts.iter().find(|p| p.id == at.part).ok_or_else(|| Rejected::invalid(format!("the ask has no part `{}`", at.part)))?;
            if !matches!(part.spec, PartSpec::PreflightApproval { .. }) {
                return Err(Rejected::invalid("that part is no pre-flight approval"));
            }
            let (pinned, hints) = part_pins(&part.spec);
            (Some(pinned), hints)
        }
        None => (None, Vec::new()),
    };
    let id: DeliverableId = match (named, &pinned) {
        (Some(id), Some(pins)) if !pins.iter().any(|(pin, _)| *pin == id) => return Err(Rejected::invalid("that deliverable is not pinned on this ask's part")),
        (Some(id), _) => id,
        (None, Some(pins)) => {
            let mut said = None;
            for (pin, says_pr) in pins {
                if *says_pr {
                    said = Some(pin.clone());
                    break;
                }
                if let Some(row) = book.deliverable(pin.clone()).await.map_err(Rejected::invalid)? {
                    if card_of(&row).is_ok() {
                        return Ok((row, hints));
                    }
                }
            }
            said.ok_or_else(|| Rejected::invalid("no pull request card is pinned on that part"))?
        }
        (None, None) => return Err(Rejected::invalid("name the card's `deliverable`, or the `ask` and `part` that pin it")),
    };
    let row = book.deliverable(id.clone()).await.map_err(Rejected::invalid)?.ok_or_else(|| Rejected::invalid(format!("there is no deliverable {id}")))?;
    if card_of(&row).is_err() {
        return Err(Rejected::invalid(format!("{} is not a pull request's card", row.id)));
    }
    Ok((row, hints))
}

/// The member's `integration.pr_refresh`.
async fn pr_refresh(way: &WayIn, member: &MemberId, args: &Value) -> Result<Applied, Rejected> {
    let at = ask_at(args)?;
    let book = WayBook { way, actor: Actor::Member { member: member.clone() } };
    let (row, hints) = card_named(&book, args, at.as_ref()).await?;
    let pr = card_of(&row).map_err(Rejected::invalid)?;
    let reach = reach_of_place(way, row.project.clone(), pr.forge).await.map_err(Rejected::invalid)?;
    let named = text_arg(args, "profile_id").or_else(|| text_arg(args, "profile"));
    let kept = refresh_card(way, &book, &row, &reach, named, &hints).await.map_err(Rejected::invalid)?;
    Ok(applied(way, kept.output()))
}

/// An action as planned: the member, the card and its pull request, the
/// ask it settles, and who reads the forge.
#[derive(Clone, Debug)]
pub(crate) struct ActPlan {
    pub member: MemberId,
    pub pr: PrRef,
    pub deliverable: DeliverableId,
    pub project: Option<ProjectId>,
    pub ask: Option<AskAt>,
    pub action: ActionAsk,
    pub read_as: ReadAs,
}

/// An action done.
#[derive(Clone, Debug)]
pub(crate) struct ActDone {
    pub kept: Option<Kept>,
    pub outward: Option<OutwardActionId>,
    pub settled: bool,
    pub merge_sha: Option<String>,
}

/// The outward action that records an action done at the forge, settled
/// at once (nothing more is waited on).
async fn record_outward(book: &dyn PrBook, plan: &ActPlan) -> Option<OutwardActionId> {
    let pr = &plan.pr;
    let at = format!("{}#{}", pr.repo, pr.number);
    let summary = match plan.action.action {
        PrAction::Approve => format!("Approved {at} on {}", pr.forge.name()),
        PrAction::RequestChanges => format!("Asked for changes on {at} on {}", pr.forge.name()),
        PrAction::Merge => format!("Merged {at} on {} ({})", pr.forge.name(), plan.action.method.as_str()),
    };
    let mut references: Vec<String> = vec![pr.external_id(), plan.deliverable.to_string(), pr.forge.id().to_owned()];
    if let Some(ask) = &plan.ask {
        references.push(ask.ask.to_string());
        references.push(format!("part:{}", ask.part));
    }
    references.retain(|r| r.chars().count() <= pill_proto::outward::OUTWARD_REFERENCE_MOST);
    let mut args = json!({
        "kind": plan.action.action.outward_kind(),
        "counterparty": one_line(&at, pill_proto::outward::OUTWARD_COUNTERPARTY_MOST),
        "summary": one_line(&summary, pill_proto::outward::OUTWARD_SUMMARY_MOST),
        "references": references,
        "status": "resolved",
    });
    if let Some(project) = &plan.project {
        args["project"] = json!(project);
    }
    match book.send("outward.record", args).await {
        Ok(Output::OutwardAction { id, .. }) => Some(id),
        Ok(_) => None,
        Err(refused) => {
            eprintln!("pill-hub: a pull request's {} at {} was done but its outward action was not kept: {refused}", plan.action.action.as_str(), pr.forge.id());
            None
        }
    }
}

/// An action done, its card's lock held throughout: the ask's part checked
/// again ([`open_part`]), the live pull
/// request checked (its state, its head), the action done at the forge;
/// then its card fetched again (best-effort), its outward action recorded
/// (unless the part's own yes records one) and the ask settled as the
/// member's answer. Once the forge did it, nothing after refuses it: what
/// could not be done is said in the answer (`settled`, no revision).
pub(crate) async fn act(book: &dyn PrBook, http: &dyn ForgeHttp, plan: &ActPlan) -> Result<ActDone, Rejected> {
    let lock = pr_lock(&plan.pr);
    let _held = lock.lock().await;
    let spec = match &plan.ask {
        Some(at) => {
            let ask = book.ask(at.ask.clone()).await.map_err(Rejected::invalid)?.ok_or_else(|| Rejected::invalid(format!("there is no ask {}", at.ask)))?;
            Some(open_part(&ask, &at.part, at.expect_rev, &plan.member)?.spec.clone())
        }
        None => None,
    };
    let live = read_live(http, &plan.pr).await.map_err(Rejected::invalid)?;
    check_live(&plan.action, live.state, live.head_sha.as_deref())?;
    let live_head = live.head_sha.as_deref().filter(|s| sha_ok(s)).map(str::to_ascii_lowercase);
    let merge_sha = write(http, &plan.pr, &plan.action, live_head.as_deref()).await?;
    // Fetched after the write: its time is now, not the plan's.
    let kept = match fetch(http, &plan.pr, true).await {
        Ok(raw) => match keep_snapshot(book, Some(plan.deliverable.clone()), &plan.pr, finish(raw, &plan.pr, &plan.read_as, book.now())).await {
            Ok(kept) => Some(kept),
            Err(why) => {
                eprintln!("pill-hub: pull request card {} was not kept again after its {}: {why}", plan.deliverable, plan.action.action.as_str());
                None
            }
        },
        Err(_) => None,
    };
    // A yes to a part that names an outward kind records that action, in
    // the answer's step. It is a yes only when that kind is the one done
    // (`settlement`), so the part's yes records it then; otherwise (no
    // kind, another kind, a request for changes) the hub records the
    // action done under its own kind. Never twice, never another kind.
    let part_kind = spec.as_ref().and_then(PartSpec::outward_kind_on_yes);
    let records_own = plan.action.action != PrAction::RequestChanges && part_kind.as_deref() == Some(plan.action.action.outward_kind());
    let mut outward = if records_own { None } else { record_outward(book, plan).await };
    let mut settled = false;
    if let Some(at) = &plan.ask {
        let (value, through, note) = settlement(&plan.action, plan.pr.forge, merge_sha.as_deref(), part_kind.as_deref());
        let mut args = json!({ "ask": at.ask, "part": at.part, "value": value, "through": through, "note": note });
        if let Some(rev) = at.expect_rev {
            args["expect_rev"] = json!(rev);
        }
        match book.send("ask.answer", args).await {
            Ok(_) => settled = true,
            Err(refused) => eprintln!("pill-hub: ask {} was not settled after its pull request's {}: {refused}", at.ask, plan.action.action.as_str()),
        }
        if records_own {
            outward = if settled {
                book.ask(at.ask.clone()).await.ok().flatten().and_then(|ask| {
                    ask.parts.into_iter().find(|p| p.id == at.part).and_then(|p| match p.spec {
                        PartSpec::PreflightApproval { outward_action_id, .. } => outward_action_id,
                        _ => None,
                    })
                })
            } else {
                // Not settled: the action is still recorded.
                record_outward(book, plan).await
            };
        }
    }
    Ok(ActDone { kept, outward, settled, merge_sha })
}

/// The member's `integration.pr_action`.
async fn pr_action(way: &WayIn, member: &MemberId, args: &Value) -> Result<Applied, Rejected> {
    // The words and method first: refused before anything is read.
    action_of(args, None)?;
    let at = ask_at(args)?;
    let book = WayBook { way, actor: Actor::Member { member: member.clone() } };
    if let Some(at) = &at {
        let ask = book.ask(at.ask.clone()).await.map_err(Rejected::invalid)?.ok_or_else(|| Rejected::invalid(format!("there is no ask {}", at.ask)))?;
        open_part(&ask, &at.part, at.expect_rev, member)?;
    }
    let (row, hints) = card_named(&book, args, at.as_ref()).await?;
    let pr = card_of(&row).map_err(Rejected::invalid)?;
    let action = action_of(args, Some(pr.forge))?;
    let reach = reach_of_place(way, row.project.clone(), pr.forge).await.map_err(Rejected::invalid)?;
    let named = text_arg(args, "profile_id").or_else(|| text_arg(args, "profile"));
    // The profile the ask names is the one the member was asked about: it
    // acts, or nothing does. The one the card was last read as is a hint
    // alone: read-only, it gives way to one that may write.
    let chosen = writer(&pr, named.or(asked_profile(&hints)), &[last_profile(&book, &row).await], &reach.usable, &reach.links)?;
    let http = client_for(way, &chosen).await.map_err(Rejected::invalid)?;
    let plan = ActPlan { member: member.clone(), pr, deliverable: row.id.clone(), project: row.project.clone(), ask: at, action: action.clone(), read_as: chosen.read_as() };
    let done = act(&book, &http, &plan).await?;
    Ok(applied(
        way,
        Output::IntegrationPrAction {
            action: action.action.as_str().to_owned(),
            ok: true,
            deliverable: row.id,
            revision: done.kept.as_ref().map(|k| k.revision.clone()),
            revision_number: done.kept.as_ref().map(|k| k.revision_number),
            outward_action: done.outward,
            settled: done.settled,
            merge_sha: done.merge_sha,
            snapshot: done.kept.as_ref().and_then(|k| serde_json::to_value(&k.snapshot).ok()),
        },
    ))
}

#[cfg(test)]
mod tests;
