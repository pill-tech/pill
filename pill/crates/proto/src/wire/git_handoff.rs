//! Git handoffs: bundles, bridges, checkpoint branches, and the checks on names and commits.

use super::*;

// ---------------------------------------------------------------------------
// Git branch handoffs (`branch_publish`, `branch_fetch`, `branch_push`)
// ---------------------------------------------------------------------------

/// `git_handoff`: the node bundles a thread's committed branch for the hub
/// ([`HubFrame::GitBundleExport`], read back in pieces with
/// [`HubFrame::GitBundleReadPiece`]), says whether its repository holds a
/// handoff's base ([`HubFrame::GitBundleCheckBase`]), and fetches a
/// verified handoff into it ([`HubFrame::GitBundleStagePiece`],
/// [`HubFrame::GitBundleApply`]). A node without it is never sent one: the
/// hub says to update that machine.
pub const GIT_HANDOFF_FEATURE: &str = "git_handoff";

/// `git_fetch_refs`: the node lands a fetch from origin (`git_fetch`) on
/// `refs/remotes/origin/<branch>` (moved as origin moves it) or
/// `refs/tags/<tag>` (never moved once held) as well as under
/// `refs/pill/handoffs/` and `refs/heads/` ([`check_handoff_target_ref`]).
/// A node without it takes neither: the hub lands an origin branch on
/// `refs/pill/handoffs/origin/<branch>` for it, and says to update it for a
/// tag.
pub const GIT_FETCH_REFS_FEATURE: &str = "git_fetch_refs";

/// `git_checkpoint_branches`: the node lists every local branch and
/// detached worktree of a thread's repository with commits its origin
/// lacks ([`HubFrame::GitCheckpointBranches`]), and bundles a commit no
/// branch names ([`GitBundleExport::commit`]). A node without it is sent
/// neither: a cloud sandbox's checkpoint there keeps the checked-out branch
/// alone, as it sleeps.
pub const GIT_CHECKPOINT_BRANCHES_FEATURE: &str = "git_checkpoint_branches";
/// The most branches one checkpoint of a repository lists.
pub const GIT_CHECKPOINT_BRANCHES_MOST: usize = 16;
/// The most further branches it names as left out
/// ([`GitCheckpointBranchesResult::omitted`]).
pub const GIT_CHECKPOINT_OMITTED_MOST: usize = 256;

/// `git_bridge_multipack`: the node takes a bridge of several packs
/// ([`GitBridge::extra_packs`]), each staged file of kind
/// [`GitStageKind::BridgePack`] up to [`GIT_HANDOFF_BRIDGE_SINGLE_MOST`]. A
/// node without it is sent one pack of at most [`GIT_HANDOFF_BRIDGE_MOST`]
/// alone, and the hub says to update it for more. The hub reads from it, too,
/// what the one commit of a `git_fetch` may take: up to
/// [`GIT_HANDOFF_BUNDLE_MOST`] to a node with it (staged as
/// [`GitStageKind::Bundle`] past [`GIT_HANDOFF_BRIDGE_SINGLE_MOST`]), else
/// [`GIT_HANDOFF_BRIDGE_MOST`]. A node may have it and still be from before
/// bundles that large: it refuses one with [`GIT_STAGED_MOST_REFUSAL`].
pub const GIT_BRIDGE_MULTIPACK_FEATURE: &str = "git_bridge_multipack";

/// `git_bundle_discard`: the node removes what was staged on it for a fetch
/// the hub gave up on ([`HubFrame::GitBundleDiscard`]). One without it is
/// sent none, and keeps that until it has waited too long.
pub const GIT_BUNDLE_DISCARD_FEATURE: &str = "git_bundle_discard";

/// `git_order_replay`: the node does a handoff's order (`GitBundle*`,
/// [`HubFrame::GitCheckpointBranches`]) once by its id, and answers one it
/// hears again with what it answered before. So the hub sends those not yet
/// answered again as the node is back on a new connection: the order, or its
/// answer, may have been lost with the line before. A node without it is sent
/// again only those that change nothing there.
pub const GIT_ORDER_REPLAY_FEATURE: &str = "git_order_replay";

/// The largest handoff bundle: 1 GiB (1024 MiB), so a commit of large
/// binaries that no pack makes smaller is still carried. It moves in pieces
/// of at most [`ATTACHMENT_PIECE_MOST`], as a small one does; a node from
/// before holds itself to the 32 MiB it was built with, and says so
/// ([`GIT_STAGED_MOST_REFUSAL`]).
pub const GIT_HANDOFF_BUNDLE_MOST: u64 = 1024 << 20;
/// The largest file a node from before [`GIT_HANDOFF_BUNDLE_MOST`] was
/// raised takes staged as [`GitStageKind::Bundle`]: 32 MiB. It takes a
/// larger one as [`GitStageKind::BridgePack`], and opens either the same.
pub const GIT_HANDOFF_LEGACY_BUNDLE_MOST: u64 = 32 << 20;
/// How a node's refusal of a staged file past what it takes of its
/// [`GitStageKind`] begins, the most it takes (`<n> MiB`) after it: by this
/// the hub knows the refusal, and adds what to do about it. Nodes already out
/// there say these very words, so they never change.
pub const GIT_STAGED_MOST_REFUSAL: &str = "a staged file holds at most ";
/// The largest bridge the hub sends in one pack: 128 MiB. Past it, a node
/// with [`GIT_BRIDGE_MULTIPACK_FEATURE`] is sent several, split at this size.
pub const GIT_HANDOFF_BRIDGE_MOST: u64 = 128 << 20;
/// The largest staged [`GitStageKind::BridgePack`] file a node with
/// [`GIT_BRIDGE_MULTIPACK_FEATURE`] takes: 512 MiB. A pack passes
/// [`GIT_HANDOFF_BRIDGE_MOST`] only when one object in it does.
pub const GIT_HANDOFF_BRIDGE_SINGLE_MOST: u64 = 512 << 20;
/// The most bytes all the packs of one [`GitBridge`] take: 1 GiB.
pub const GIT_HANDOFF_BRIDGE_TOTAL_MOST: u64 = 1024 << 20;
/// The most packs in one [`GitBridge`], its first counted.
pub const GIT_HANDOFF_BRIDGE_PACKS_MOST: usize = 32;
/// A bundle (or pack) this small rides inline in its order or answer;
/// larger ones go in pieces of at most [`ATTACHMENT_PIECE_MOST`].
pub const GIT_HANDOFF_INLINE_MOST: u64 = 512 << 10;
/// The most subjects an export lists.
pub const GIT_HANDOFF_SUBJECTS_MOST: usize = 20;
/// The most changed files an export lists.
pub const GIT_HANDOFF_FILES_MOST: usize = 200;
/// The most shallow roots a base check reports.
pub const GIT_HANDOFF_SHALLOW_ROOTS_MOST: usize = 64;
/// The most commits a full checkout reports it shares with origin.
pub const GIT_HANDOFF_KNOWN_COMMITS_MOST: usize = 32;
/// The most prerequisite commits (`-<sha>` lines of a bundle's header) a
/// base check names, and the most a receiver reports missing.
pub const GIT_HANDOFF_PREREQUISITES_MOST: usize = 64;
/// Where handoffs land by default: `refs/pill/handoffs/<branch>`.
pub const GIT_HANDOFF_REF_PREFIX: &str = "refs/pill/handoffs/";

/// Bundle a thread's committed branch: `<base_commit>..refs/heads/<branch>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitBundleExport {
    pub id: String,
    pub thread: ThreadId,
    /// A folder inside the thread's own; none: the thread's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The branch; none: the one checked out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Bundle this commit (40 hex) as `branch`, a name no ref there need
    /// have: a detached worktree's HEAD. Only to a node that says
    /// [`GIT_CHECKPOINT_BRANCHES_FEATURE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// What the branch is measured from (a branch, tag or commit); none:
    /// `origin/HEAD`, `origin/main`, `origin/master`, `main`, `master`,
    /// else the shallow root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The largest bundle the hub takes ([`GIT_HANDOFF_BUNDLE_MOST`]).
    #[serde(default = "git_handoff_bundle_most")]
    pub max_bytes: u64,
    /// Whether the working tree has changes is known already (a branch a
    /// checkpoint's list named): not looked at, and
    /// [`GitExportInfo::dirty`] says nothing. A node from before it looks
    /// all the same.
    #[serde(default, skip_serializing_if = "is_false")]
    pub skip_dirty: bool,
}

fn git_handoff_bundle_most() -> u64 {
    GIT_HANDOFF_BUNDLE_MOST
}

/// What a bundle of a branch holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitExportInfo {
    pub branch: String,
    /// The branch's head, 40 hex.
    pub commit: String,
    /// The commit the bundle needs on the receiver, 40 hex.
    pub base_commit: String,
    /// What the base was found from (`origin/main`, `shallow`, as given).
    pub base_ref: String,
    /// `origin`'s address, with no user or key in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_url: Option<String>,
    pub commit_count: u64,
    #[serde(default)]
    pub subjects: Vec<String>,
    #[serde(default)]
    pub files_changed: Vec<String>,
    /// Changes not committed (left out of the bundle).
    #[serde(default)]
    pub dirty: bool,
    #[serde(default)]
    pub is_shallow: bool,
    pub bundle_bytes: u64,
    pub bundle_sha256: String,
}

/// The answer to [`GitBundleExport`]: what it holds and either its bytes
/// (base64, when at most [`GIT_HANDOFF_INLINE_MOST`]) or a token to read it
/// by in pieces; or why not.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitBundleExported {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info: Option<GitExportInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Read `length` bytes (at most [`ATTACHMENT_PIECE_MOST`]) from `offset` of
/// a bundle the node staged under `token`. `release`: the staged bundle is
/// removed once this is answered (or, with `length` 0, now).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitBundleReadPiece {
    pub id: String,
    pub token: String,
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub length: u64,
    #[serde(default)]
    pub release: bool,
}

/// A piece of a staged bundle, or why not.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitBundlePiece {
    pub id: String,
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Whether a thread's repository holds `base_commit`, and which of the
/// bundle's other `prerequisites` it lacks (each as a connected commit).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitBundleCheckBase {
    pub id: String,
    pub thread: ThreadId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub base_commit: String,
    /// Every `-<sha>` prerequisite commit the bundle header requires, at most
    /// [`GIT_HANDOFF_PREREQUISITES_MOST`]. Older nodes ignore this field and check
    /// only `base_commit`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prerequisites: Vec<String>,
}

/// The answer to [`GitBundleCheckBase`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitBundleBaseChecked {
    pub id: String,
    #[serde(default)]
    pub has_base: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_commit: Option<String>,
    #[serde(default)]
    pub is_shallow: bool,
    /// The repository's shallow boundary (`.git/shallow`), at most
    /// [`GIT_HANDOFF_SHALLOW_ROOTS_MOST`].
    #[serde(default)]
    pub shallow_roots: Vec<String>,
    /// Commits it holds with all their history (a shallow checkout, all down
    /// to `shallow_roots`) that origin has too (its `refs/remotes/origin/*`
    /// tips, where its HEAD meets origin's), at most
    /// [`GIT_HANDOFF_KNOWN_COMMITS_MOST`]. A bridge for a full one is thinned
    /// against them, never made shallow; one for a shallow one leaves out
    /// what they reach above its boundary. None from a shallow one that
    /// leaves a boundary commit unsaid or lacks a commit between them and its
    /// boundary, or whose node is from before it said them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known_commits: Vec<String>,
    /// Commits from `GitBundleCheckBase::prerequisites` not held as connected
    /// commits by the receiver, at most [`GIT_HANDOFF_PREREQUISITES_MOST`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_prerequisites: Vec<String>,
    /// True when the node inspected `GitBundleCheckBase::prerequisites` (so an
    /// empty `missing_prerequisites` proves every prerequisite is present).
    /// False when an older node answered only `has_base`.
    #[serde(default)]
    pub prerequisites_checked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_url: Option<String>,
    #[serde(default)]
    pub root_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Which file a staged piece belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitStageKind {
    #[default]
    Bundle,
    BridgePack,
}

/// One piece of a bundle or bridge pack staged on the node for
/// [`GitBundleApply`]: the first with no `token`, each next at the offset
/// the last left off. Answered by [`GitBundleStaged`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitBundleStagePiece {
    pub id: String,
    pub thread: ThreadId,
    #[serde(default)]
    pub kind: GitStageKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default)]
    pub offset: u64,
    pub base64: String,
}

/// The answer to [`GitBundleStagePiece`]: the token it is staged under and
/// how many bytes it holds now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitBundleStaged {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default)]
    pub received: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Remove what is staged on the node and will never be used: a fetch given
/// up before its [`GitBundleApply`] was sent, or a publish's or checkpoint's
/// bundle the hub will read no more of. A token the node holds nothing under
/// is passed over.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitBundleDiscard {
    /// Each as [`GitBundleStaged::token`] or [`GitBundleExported::token`]
    /// said it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tokens: Vec<String>,
    /// Everything staged before this came, either way (bundles the hub was
    /// to read too): said once to each node by a hub that just started, as
    /// whatever the one before it was sending or reading ended with it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all: bool,
}

/// A file sent with [`GitBundleApply`]: inline (base64) or staged before
/// under a token; with its SHA-256, checked before it is used.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    pub sha256: String,
}

/// What a receiver lacking a handoff's base is sent first: a pack of the
/// missing history and how its shallow boundary moves.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitBridge {
    /// The pack that holds every commit of the bridge.
    pub pack: GitPayload,
    /// The packs of what those commits name that `pack` has no room for,
    /// at most [`GIT_HANDOFF_BRIDGE_PACKS_MOST`] with it: all installed
    /// before `pack`, the last first, so an install that ends midway leaves
    /// no commit without its files. Sent only to a node with
    /// [`GIT_BRIDGE_MULTIPACK_FEATURE`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_packs: Vec<GitPayload>,
    #[serde(default)]
    pub new_shallow_roots: Vec<String>,
    #[serde(default)]
    pub drop_shallow_roots: Vec<String>,
}

/// Fetch a verified handoff bundle into a thread's repository:
/// `+refs/heads/<branch>:<target_ref>`, then check it is `expected_commit`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitBundleApply {
    pub id: String,
    pub thread: ThreadId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub branch: String,
    pub bundle: GitPayload,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge: Option<GitBridge>,
    /// Under `refs/pill/handoffs/` or `refs/heads/`.
    pub target_ref: String,
    pub expected_commit: String,
    /// Check the handoff out too: refused to a thread that only reads, and
    /// on a working tree with changes.
    #[serde(default)]
    pub checkout: bool,
}

/// The answer to [`GitBundleApply`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitBundleApplied {
    pub id: String,
    #[serde(default)]
    pub target_ref: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub checked_out: bool,
    #[serde(default)]
    pub bridged: bool,
    #[serde(default)]
    pub root_dir: String,
    /// Whether a shallow boundary is left once applied (`.git/shallow`
    /// names a root), as the repository holds it after the bridge and the
    /// fetch: the hub's plan alone can be wrong, as the machine leaves out
    /// a bridge's new roots its refs already reach. None from a node from
    /// before, or one that could not read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shallow: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// List what a checkpoint of a thread's repository keeps: each local branch
/// and detached worktree HEAD with commits its origin lacks. Read only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitCheckpointBranches {
    pub id: String,
    pub thread: ThreadId,
    /// A folder inside the thread's own; none: the thread's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// One branch (or detached HEAD) a checkpoint keeps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCheckpointBranch {
    /// Its name; for a detached HEAD one made of its commit, which no
    /// branch there has: `detached-<first 12 hex>`, or where one has that,
    /// `detached-<40 hex>`, then `detached-<40 hex>-2`, `-3` and so on.
    pub branch: String,
    /// Its head, 40 hex.
    pub commit: String,
    /// What a bundle of it is measured from, 40 hex.
    pub base_commit: String,
    /// A detached HEAD: bundled by [`GitBundleExport::commit`].
    #[serde(default)]
    pub detached: bool,
    /// The worktree it is checked out in has changes not committed. False
    /// for one checked out nowhere, or outside the thread's own folder
    /// (never looked in).
    #[serde(default)]
    pub dirty: bool,
}

/// The answer to [`GitCheckpointBranches`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GitCheckpointBranchesResult {
    pub id: String,
    /// At most [`GIT_CHECKPOINT_BRANCHES_MOST`]: those checked out first,
    /// then the newest.
    #[serde(default)]
    pub branches: Vec<GitCheckpointBranch>,
    /// Names of others with commits origin lacks, not listed (past the
    /// most, measured from nothing, or damaged): an earlier checkpoint of one still
    /// stands. At most [`GIT_CHECKPOINT_OMITTED_MOST`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub omitted: Vec<String>,
    /// More were left out than `omitted` names: a branch in neither list
    /// may still hold commits origin lacks.
    #[serde(default)]
    pub partial: bool,
    /// `origin`'s address, with no user or key in it, as an export says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Whether `target` is a ref a handoff (or a fetch from origin) may land
/// on: a safe ref name under `refs/pill/handoffs/`, `refs/heads/`,
/// `refs/remotes/origin/` or `refs/tags/` (the last two
/// [`GIT_FETCH_REFS_FEATURE`]'s), with a name after it.
pub fn check_handoff_target_ref(target: &str) -> Result<(), String> {
    check_git_ref_name(target)?;
    let rest = [GIT_HANDOFF_REF_PREFIX, "refs/heads/", "refs/remotes/origin/", "refs/tags/"].iter().find_map(|prefix| target.strip_prefix(prefix));
    match rest {
        Some(rest) if !rest.is_empty() => Ok(()),
        _ => Err(format!("`{target}` is not a ref a handoff lands on: give one under `refs/pill/handoffs/`, `refs/heads/`, `refs/remotes/origin/` or `refs/tags/`")),
    }
}

/// Whether `target` is a ref only a node with [`GIT_FETCH_REFS_FEATURE`]
/// lands a fetch on: under `refs/remotes/origin/` or `refs/tags/`.
pub fn needs_git_fetch_refs(target: &str) -> bool {
    target.starts_with("refs/remotes/") || target.starts_with("refs/tags/")
}

/// Whether `sha` is a full commit id: 40 lowercase hex.
pub fn check_commit_sha(sha: &str) -> Result<(), String> {
    if sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        Ok(())
    } else {
        Err(format!("`{}` is not a full commit id (40 lowercase hex)", sha.chars().take(64).collect::<String>()))
    }
}

/// Whether `sha` is a SHA-256 digest: 64 lowercase hex.
pub fn check_sha256_hex(sha: &str) -> Result<(), String> {
    if sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        Ok(())
    } else {
        Err("a digest is 64 lowercase hex".into())
    }
}

/// A Git remote's address with any user or key taken out
/// (`https://user:key@host/x` → `https://host/x`).
///
/// One address, whole (never free text: no space or quote ends it). Its
/// user or key may hold an unencoded `/`, `?`, `#`, a quote, a backtick or
/// another `://` (`https://u:pa/ss@host/x`), so all after `://` up to its
/// last `@` goes, never cut short at the first `/`. A token written before
/// the scheme (`ghp_KEY@https://host/x`) goes too. An `@` in a path
/// (`https://host/o/r@v1`) is read as the end of a key all the same: a
/// forge's repository path holds none, and saying too little is safe where
/// saying a key is not. An SCP-like `git@host:o/r` keeps its user name, no
/// secret; `user:key@host:o/r` loses its user and key.
///
/// A path on this machine is left whole, whatever `@` is in it, for it is
/// opened, not only said: `/…`, `./…`, `~/…`, a `file://` address with no
/// host or `localhost`, and a Windows one ([`is_windows_path`]), which holds
/// no `:` but its drive's (`u:/key@host:o/r` is none).
pub fn git_url_without_credentials(url: &str) -> String {
    let url = url.trim();
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let scheme = scheme.rsplit_once('@').map_or(scheme, |(_, scheme)| scheme);
            let host = rest.split('/').next().unwrap_or_default();
            if scheme.eq_ignore_ascii_case("file") && (host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
                return format!("{scheme}://{rest}");
            }
            let rest = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
            format!("{scheme}://{rest}")
        }
        None if url.starts_with(['/', '.', '~']) || is_windows_path(url) => url.to_owned(),
        None => match url.rsplit_once('@') {
            Some((user, host)) if user.contains(':') || user.contains("%3A") || user.contains("%3a") => host.to_owned(),
            _ => url.to_owned(),
        },
    }
}

/// Whether `url` is a path as Windows writes one: a drive's (`C:\…`), its
/// verbatim or device form (`\\?\C:\…`, `\\.\C:\…`), a share's
/// (`\\server\share\…`, `\\?\UNC\…`) or one from the drive's root (`\…`).
/// Past a drive's own, none holds a `:`, so an address with a key in it is
/// never read as one for its first `\` alone (`\u:KEY@host:o/r`).
fn is_windows_path(url: &str) -> bool {
    let bare = url.strip_prefix(r"\\?\").or_else(|| url.strip_prefix(r"\\.\")).unwrap_or(url);
    is_drive_path(bare) || (url.starts_with('\\') && !url.contains(':'))
}

/// Whether `url` is a path on a Windows drive (`C:\…`, `C:/…`): a letter,
/// its `:`, a slash, and no other `:`, which no Windows path holds.
fn is_drive_path(url: &str) -> bool {
    let mut chars = url.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.next() == Some(':') && matches!(chars.next(), Some('/' | '\\')) && !chars.as_str().contains(':')
}
