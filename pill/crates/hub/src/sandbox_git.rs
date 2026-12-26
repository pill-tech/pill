//! A thread's fresh sandbox seeded with its project's repositories (Wave
//! S3, `auto_clone_repo`).
//!
//! - **Only the owner's project work.** A thread of a project with
//!   repositories gets them in its sandbox's workspace. A contact's
//!   conversation, a thread outside any project, or a project with none:
//!   an empty workspace.
//! - **No key ever leaves the hub.** Each repository is cloned on the hub,
//!   shallow and bare, into a folder only the hub's user reads, removed
//!   once it is sent ([`Cloned`]). Its packed clone (never its key) is also
//!   kept beside that folder, in `<work>-cache` (only the hub's user's), by
//!   its address and the key it was cloned with (or none), so it is never
//!   sent for another key or none: sent again while its forge's `HEAD` is
//!   the same, and for up to a day while the forge fails for a while (never
//!   once it refuses, which drops it, nor because the hub ran out of time
//!   to clone it); none kept past 7 days unused, nor past 4 GiB in all.
//!   Its forge is asked, and it is cloned, by one task for all that seed it
//!   at once ([`join_refresh`]), with a clone's whole time of its own: a
//!   seeding out of its own time stops waiting, and never the task.
//!   Its account's key reaches Git there alone: through a one-shot `GIT_ASKPASS` that reads it from a file in
//!   that folder, answers only the forge's own address, and with redirects
//!   off. Never on a command line. The sandbox is sent the clone (a
//!   tarball of the bare repository, in pieces over `exec`'s stdin) and
//!   makes its checkout from it: no key is in what it is sent, what it
//!   runs, or what it keeps, so none is ever in a snapshot either.
//! - **A key for its own forge alone.** An account's key goes with a
//!   repository only when the repository's address is on the account's
//!   forge: the same scheme, host, port and path under its base address
//!   ([`same_origin`]). Any other is cloned with no key.
//! - **One place.** The workspace is `/workspace` (the hub's
//!   `sandbox_workspace`), or the sandbox user's `~/workspace` where it may
//!   not make that. One repository goes into it; several each into a
//!   folder of their own, named for the repository.
//! - **Once, never in the way.** Only a sandbox made fresh is seeded, a
//!   repository already there is left as it is, and seeding keeps to a
//!   time and a size ([`SeedLimits`]). A repository the thread does not
//!   need that the hub or its forge fails (gone, refused, too large), or
//!   whose folder is taken, is said (its key hidden) and left out, and the
//!   thread starts in its workspace anyway. One the sandbox or the way to
//!   it fails, or the seeding's own time ends before, is never left out:
//!   the seeding fails, to be made afresh.

use std::path::{Path, PathBuf};
use std::time::Duration;

use pill_proto::{
    CapabilityTier, EffectiveIntegrationAccess, EffectiveRuntime, Forge, GitAccount, GitAccountId, GitSignIn, IntegrationConnectionRow, IntegrationPlace, IntegrationProfileId, IntegrationProfileRow, NodeId, Project, ProjectId,
    SandboxProvider, SandboxProviderId, ThreadId, WORKSPACE_KEY,
};
use pill_record::{SqliteStore, StoreError};

use crate::keys::Keys;
use crate::sandbox_bin::{exec_failed, plugin_error};
use crate::sandboxes::{redact_token, Sandboxes};

/// One repository to clone.
#[derive(Clone, PartialEq)]
pub struct Seed {
    /// Its address, with no key and no user in it.
    pub url: String,
    /// The folder under the workspace it goes into; `.` for the workspace.
    pub dir: String,
    /// Who the forge is told the key is for.
    pub user: String,
    /// The account's key, where it reaches the project and the address is
    /// on its forge ([`same_origin`]): kept by the hub for an app sign-in,
    /// or asked of its CLI on its node for this seeding alone
    /// ([`resolve_cli_tokens`]). Used on the hub alone, never kept.
    pub token: Option<String>,
    /// A CLI account whose tool is still to be asked for its key: set only
    /// where it reaches the project and the address is on its forge, and
    /// cleared once asked.
    pub cli_account: Option<GitAccount>,
    /// A forge profile whose machine is still to be asked for its own Git
    /// token ([`ProfileAsk`]), ahead of its Git settings' sign-in: set only
    /// where the project may use it and the address is on its forge, and
    /// cleared once asked.
    pub profile_ask: Option<ProfileAsk>,
    /// Why no key goes with it, where one might have: said with its clone's
    /// failure. Names no key.
    pub token_note: Option<String>,
    /// The project's `no_ai_attribution` for it ([`pill_proto::RepoLink`]):
    /// what `branch_push` holds commits to it to.
    pub no_ai_attribution: bool,
    /// The person's git identity its checkout is given where the sandbox
    /// has none ([`identity_of`] its account; [`CHECKOUT`]).
    pub identity: Option<GitIdentity>,
    /// The repository the thread's work is in ([`seeds_of_for`]): its
    /// claimed item's, else the project's first. Seeded before any other,
    /// and a sandbox it cannot be seeded into is never one the thread
    /// starts in ([`seed`]).
    pub required: bool,
}

/// A person's git identity: a commit's author and committer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitIdentity {
    pub name: String,
    pub email: String,
}

/// The identity a repository's checkout commits as where none is set: its
/// Git account's login at its forge's no-reply address
/// (`<login>@users.noreply.<host>`, GitHub's own form), never an AI tool's
/// (`pill_git_handoff::wip::ai_identity`), so a sandbox's commits go up to a
/// repository with `no_ai_attribution` as they are. None for a login or host
/// that is not plainly one. In the sandbox, [`CHECKOUT`] takes the checkout's
/// `HEAD` author instead where it is the same account's no-reply address in
/// another form (GitHub's `<id>+<login>@`, GitLab's `<id>-<login>@`).
pub fn identity_of(account: &GitAccount) -> Option<GitIdentity> {
    let login = account.login.trim();
    let host = account.host.trim().to_ascii_lowercase();
    let plain = |text: &str, also: &[char]| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || also.contains(&c));
    if !plain(login, &['-', '_', '.']) || !plain(&host, &['-', '.']) || host.starts_with(['.', '-']) || !host.contains('.') {
        return None;
    }
    let identity = GitIdentity { name: login.to_owned(), email: format!("{login}@users.noreply.{host}") };
    (!pill_git_handoff::wip::ai_identity(&identity.name, &identity.email)).then_some(identity)
}

impl std::fmt::Debug for Seed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Seed")
            .field("url", &self.url)
            .field("dir", &self.dir)
            .field("user", &self.user)
            .field("token", &self.token.as_ref().map(|_| "[redacted]"))
            .field("cli_account", &self.cli_account.as_ref().map(|account| account.id.as_str()))
            .field("profile_ask", &self.profile_ask.as_ref().map(|ask| ask.profile.as_str()))
            .field("token_note", &self.token_note)
            .field("no_ai_attribution", &self.no_ai_attribution)
            .field("identity", &self.identity)
            .field("required", &self.required)
            .finish()
    }
}

/// A forge profile's machine, to be asked for the profile's own Git token
/// ([`crate::git::Forges::profile_token`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileAsk {
    pub profile: IntegrationProfileId,
    /// `github`, `gitlab`, `forgejo`.
    pub integration_id: String,
    /// Its folder on its machine.
    pub slug: String,
    /// The machine that keeps it: its own, else its connection's.
    pub node: NodeId,
    /// Its forge's host, as its CLI names it.
    pub host: String,
}

/// How long and how large seeding may be. By default a repository of up to
/// 1 GiB packed (as a branch handoff may be), with time to clone and send it.
#[derive(Clone, Debug)]
pub struct SeedLimits {
    /// For every repository together.
    pub total: Duration,
    /// For one clone on the hub.
    pub clone: Duration,
    /// The most one repository's clone may be, packed.
    pub most_bytes: u64,
    /// The `git` the hub runs.
    pub git: String,
    /// Where the hub clones, each in a folder of its own; emptied when the
    /// hub starts ([`sweep`]). None: the system's temporary folder.
    pub work: Option<PathBuf>,
}

impl Default for SeedLimits {
    fn default() -> SeedLimits {
        SeedLimits { total: Duration::from_secs(300), clone: Duration::from_secs(180), most_bytes: 1024 * 1024 * 1024, git: "git".into(), work: None }
    }
}

/// How many repositories one seeding clones and sends at once.
pub const SEED_CONCURRENCY: usize = 4;

/// The most times one Git call is run when the forge fails it for a while
/// ([`is_transient_git_error`]): the first and up to two more.
const MAX_GIT_ATTEMPTS: usize = 3;

/// The waits between a Git call's attempts, in production.
const GIT_BACKOFFS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];

/// The time that must be left past a wait for another attempt to be worth
/// it (only where there is a wait).
const MIN_RETRY_HEADROOM: Duration = Duration::from_secs(2);

/// The most one `git ls-remote` of a cached repository's `HEAD` may take.
const LS_REMOTE_CAP: Duration = Duration::from_secs(10);

/// The most all of a cached repository's `ls-remote`s may take where a
/// recent cached copy could be sent instead: a forge that hangs gives way
/// to it well within a seeding's time for one clone.
const LS_REMOTE_STALE_BUDGET: Duration = Duration::from_secs(20);

/// How old a cached clone may be and still be sent when the forge fails
/// for a while.
const CACHE_STALE_MAX: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a cached clone unused is kept.
const CACHE_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The most the hub's cache of clones holds.
const CACHE_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// How long before a seeding came a read of the forge may have begun and
/// still answer it.
const VERIFIED_COALESCE_WINDOW: Duration = Duration::from_secs(2);

/// How a Git call is retried: its waits, by attempt; and how fresh a
/// check another made must be for one that waited to take it.
#[derive(Clone, Copy)]
struct Retry {
    backoffs: &'static [Duration],
    verified_window: Duration,
}

impl Retry {
    const PROD: Retry = Retry { backoffs: &GIT_BACKOFFS, verified_window: VERIFIED_COALESCE_WINDOW };
}

/// Whether Git's failure is the forge or the network failing for a while
/// (a 5xx, a 429, a dropped or refused connection, a timeout): worth
/// another attempt, or a cached clone. A refusal (401, 403, 404, a key
/// refused, no such repository, a redirect) never is: it is never retried
/// and never answered from the cache.
pub fn is_transient_git_error(said: &str) -> bool {
    // One line of words, ending in a space (so `curl 6 ` is never `curl
    // 60`'s start), with no address in it: a repository or host named
    // `url-redirector` or `503-demo` never reads as what went wrong.
    let words: Vec<&str> = said.split_whitespace().filter(|word| !word.contains("://")).collect();
    let said = format!("{} ", words.join(" ").to_ascii_lowercase());
    const PERMANENT: &[&str] = &[
        "returned error: 401",
        "returned error: 403",
        "returned error: 404",
        "authentication failed",
        "invalid username or token",
        "invalid username or password",
        "repository not found",
        "permission denied",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "not a git repository",
        "does not appear to be a git repository",
        "unable to update url base from redirection",
        "redirects followed",
        "http.followredirects",
        // A certificate that does not verify is never waited out.
        "ssl certificate problem",
        "certificate verify failed",
        "unable to get local issuer certificate",
        "self-signed certificate",
        "self signed certificate",
    ];
    const TRANSIENT: &[&str] = &[
        "returned error: 500",
        "returned error: 502",
        "returned error: 503",
        "returned error: 504",
        "returned error: 52",
        "returned error: 429",
        "service unavailable",
        "bad gateway",
        "gateway timeout",
        "internal server error",
        "temporarily unavailable",
        "too many requests",
        "secondary rate limit",
        "api rate limit exceeded",
        "rpc failed",
        "early eof",
        "the remote end hung up unexpectedly",
        "remote end hung up",
        "unexpected disconnect",
        "connection reset",
        "connection refused",
        "connection timed out",
        "operation timed out",
        "timed out",
        "failed to connect",
        "couldn't connect",
        "could not resolve host",
        "recv failure",
        "ssl_error_syscall",
        "http/2 stream",
        "curl 6 ",
        "curl 7 ",
        "curl 28 ",
        "curl 35 ",
        "curl 52 ",
        "curl 56 ",
        "took longer than",
        // What curl says when `info/refs` fails, with no `curl NN`.
        "empty reply from server",
        "gnutls recv error",
        "gnutls_handshake() failed",
        "openssl ssl_read",
        "openssl ssl_connect",
        "tls connect error",
        "unexpected eof while reading",
        "ssl connection timeout",
        "send failure: broken pipe",
        "error in the http2 framing layer",
        "transfer closed with outstanding read data remaining",
        "failure when receiving data from the peer",
        "server aborted the ssl handshake",
        "connection died",
    ];
    // `could not read from remote repository` is neither: a refusal unless
    // the transport said it failed.
    !PERMANENT.iter().any(|p| said.contains(p)) && TRANSIENT.iter().any(|t| said.contains(t))
}

/// One piece of a clone sent to the sandbox: 2 MiB, under 3 MiB in base64,
/// well within what a plugin takes on stdin.
pub const PIECE: usize = 2 * 1024 * 1024;

/// How many pieces of one clone are on their way to the sandbox at once: no
/// more of it than that is ever in the hub's memory. Each is a process of
/// the provider's plugin too, so with [`SEED_CONCURRENCY`] one sandbox's
/// seeding runs 16 at most.
pub const SEND_CONCURRENCY: usize = 4;

/// Makes the workspace (`$1`), or the user's own where that cannot be
/// made, and says where it is.
pub const PREPARE: &str = r#"set -eu
w="$1"
if ! mkdir -p "$w" 2>/dev/null || ! [ -w "$w" ]; then
  w="$HOME/workspace"
  mkdir -p "$w"
fi
cd "$w"
pwd -P
"#;

/// Writes what is on stdin (base64) as `$1`, in a folder only the sandbox
/// user reads: a whole clone, or one piece of it (`<clone>.p000000` and on,
/// [`send`]). Written over, never added to, so one run twice is the same.
pub const RECEIVE: &str = r#"set -eu
umask 077
d="${PILL_SANDBOX_HOME:-$HOME/.pill}/seed"
mkdir -p "$d"
base64 -d > "$d/$1"
"#;

/// Makes the checkout of `$3` in `$2` under the workspace `$1` from the
/// clone received as `$4` (a tarball of a bare repository, gzipped where it
/// is named `.tgz`), whole or in pieces (`$4.p000000` and on, in order,
/// never joined on disk): unpacked as the sandbox user's own whoever packed
/// it, its remote the plain address, its branch tracking the remote's. What was received is removed on any
/// exit, and a checkout that fails leaves nothing of itself. A checkout
/// already there is left as it is; one still being made (by an earlier try
/// whose `exec` was cut, marked `.git/.pill-seeding` until it is whole)
/// fails, never taken for one made. Where Git has no `user.name` or
/// `user.email` for it, each missing one is set in the repository alone to
/// the person's identity `$5`/`$6` ([`identity_of`]); the email to its
/// `HEAD`'s author's instead where that is the same no-reply address, or it
/// in the forge's `<id>+` form (GitHub, GitLab) or `<id>-` form (GitLab
/// alone), digits alone before the login. `HEAD`'s author's name is never
/// taken: only `$5` was checked to be no AI tool's. Never one set already,
/// none at all without `$5` and `$6`, and best effort: the checkout is made
/// before, and a failure to set it never undoes it.
pub const CHECKOUT: &str = r#"set -eu
w="$1"; dir="$2"; url="$3"; name="$4"; gname="${5:-}"; gmail="${6:-}"
b="${PILL_SANDBOX_HOME:-$HOME/.pill}/seed/$name"
ok=0; made=0
if [ "$dir" = "." ]; then dest="$w"; mine="$w/.git"; else dest="$w/$dir"; mine="$dest"; fi
finish() {
  rm -f "$b" "$b".p*
  if [ "$ok" -ne 1 ] && [ "$made" -eq 1 ]; then rm -rf "$mine"; fi
}
trap finish EXIT
trap 'exit 1' HUP INT TERM
if [ -e "$dest/.git" ]; then
  if [ -e "$dest/.git/.pill-seeding" ]; then
    ok=1
    echo "an earlier checkout of it is still being made" >&2
    exit 1
  fi
  ok=1
  echo "already"
  exit 0
fi
if [ "$dir" = "." ] && [ -n "$(ls -A "$w" 2>/dev/null)" ]; then
  echo "the workspace is not empty" >&2
  exit 3
fi
if [ -e "$mine" ]; then
  echo "$mine is there already" >&2
  exit 3
fi
made=1
mkdir -p "$dest/.git"
: > "$dest/.git/.pill-seeding"
unpack() {
  case "$name" in
    *.tgz) tar -xozf "$1" -C "$dest/.git" ;;
    *) tar -xof "$1" -C "$dest/.git" ;;
  esac
}
if [ -f "$b" ]; then
  unpack "$b"
elif [ -f "$b.p000000" ]; then
  cat "$b".p* | unpack -
else
  echo "its clone was not received" >&2
  exit 1
fi
g() { git -c safe.directory="$dest" -C "$dest" "$@"; }
g config core.bare false
# Its own exit 3 (one there already) is never taken for a refusal's.
g remote set-url origin "$url" 2>/dev/null || g remote add origin "$url" || exit 1
g config remote.origin.fetch '+refs/heads/*:refs/remotes/origin/*'
if g rev-parse --verify -q HEAD >/dev/null 2>&1; then
  g reset --hard -q
  br="$(g symbolic-ref --short -q HEAD 2>/dev/null || true)"
  if [ -n "$br" ]; then
    g update-ref "refs/remotes/origin/$br" HEAD
    g config "branch.$br.remote" origin
    g config "branch.$br.merge" "refs/heads/$br"
  fi
fi
rm -f "$dest/.git/.pill-seeding"
ok=1
if [ -n "$gname" ] && [ -n "$gmail" ] && { ! g config --get user.name >/dev/null 2>&1 || ! g config --get user.email >/dev/null 2>&1; }; then
  he="$(g log -1 --format=%ae HEAD 2>/dev/null || true)"
  low() { printf '%s' "$1" | tr 'A-Z' 'a-z'; }
  lhe="$(low "$he")"; lmail="$(low "$gmail")"
  case "${lmail##*@}" in
    *github*) forms="+" ;;
    *gitlab*) forms="+-" ;;
    *) forms="" ;;
  esac
  use=0
  case "$lhe" in
    "$lmail") use=1 ;;
    *"+$lmail"|*"-$lmail")
      sep="${lhe%"$lmail"}"; sep="${sep#"${sep%?}"}"; id="${lhe%?"$lmail"}"
      case "$forms" in *"$sep"*) case "$id" in ''|*[!0-9]*) ;; *) use=1 ;; esac ;; esac ;;
  esac
  if [ "$use" -eq 1 ]; then gmail="$he"; fi
  g config --get user.name >/dev/null 2>&1 || g config user.name "$gname" || true
  g config --get user.email >/dev/null 2>&1 || g config user.email "$gmail" || true
fi
echo "cloned"
"#;

/// Removes a clone received as `$1`, whole or in pieces, when it is not to
/// be checked out.
const DISCARD: &str = r#"b="${PILL_SANDBOX_HOME:-$HOME/.pill}/seed/$1"; rm -f "$b" "$b".p*"#;

/// Answers Git's questions on the hub, for the forge `$PILL_GIT_ORIGIN`
/// alone: its user, and the key read from its file. Any other question,
/// or one for another address, gets nothing.
const ASKPASS: &str = r#"#!/bin/sh
case "$1" in
  *"://$PILL_GIT_ORIGIN'"*|*"@$PILL_GIT_ORIGIN'"*) ;;
  *) exit 1 ;;
esac
case "$1" in
  [Uu]sername*) printf '%s\n' "$PILL_GIT_USER" ;;
  [Pp]assword*) cat "$PILL_GIT_KEY" ;;
  *) exit 1 ;;
esac
"#;

/// What a project's repositories are reached for, and from where: what a
/// forge profile's key is held to ([`seeds_of`]). A Git account not moved
/// is held to its reach alone, as before profiles.
#[derive(Clone, Debug, PartialEq)]
pub enum SeedFor {
    /// Cloned into a fresh cloud sandbox of this provider, before any
    /// thread runs there: a read, held to the project's runtime scope for a
    /// sandbox of that provider.
    Sandbox { provider: SandboxProviderId },
    /// A thread's handoff from where it runs (`runtime`, the hub's
    /// `runtime_of`; none: unknown, which only a scope of everywhere
    /// holds): a fetch reads, a push (`write`) needs the profile at
    /// Standard or more.
    Thread { thread: ThreadId, runtime: Option<EffectiveRuntime>, write: bool },
}

impl SeedFor {
    fn writes(&self) -> bool {
        matches!(self, SeedFor::Thread { write: true, .. })
    }
}

/// What reaches a project's repository: a forge profile (named by the
/// link, or the one its Git account moved to, with that account), or a
/// Git account not moved.
enum Source {
    Account(GitAccount),
    Profile(Box<IntegrationProfileRow>, Option<GitAccount>),
}

/// The profile a Git account moved to, among a forge's profiles.
fn moved_to(profiles: &[IntegrationProfileRow], account: &GitAccountId) -> Option<IntegrationProfileRow> {
    profiles.iter().find(|p| p.git_config.as_ref().and_then(|g| g.legacy_git_account.as_ref()) == Some(account)).cloned()
}

/// A forge profile as the clone works with it: its forge, host, base
/// address and login ([`IntegrationProfileRow::forge_site`]), and its Git
/// settings' sign-in where it has one. None for a profile of no forge.
pub fn account_of_profile(profile: &IntegrationProfileRow) -> Option<GitAccount> {
    let site = profile.forge_site()?;
    let id: GitAccountId = match profile.git_config.as_ref().and_then(|g| g.legacy_git_account.clone()) {
        Some(id) => id,
        None => format!("gac_{}", profile.id.as_str().split_once('_').map_or("", |(_, ulid)| ulid)).parse().ok()?,
    };
    Some(GitAccount {
        id,
        forge: site.forge,
        host: site.host,
        base_url: site.base_url,
        login: profile.account_label.trim().to_owned(),
        // Read apart ([`seeds_of`]): a profile with no Git sign-in of its
        // own is never asked of as an app's.
        sign_in: profile.git_config.as_ref().and_then(|g| g.sign_in.clone()).unwrap_or(GitSignIn::App { secret_ref: String::new(), how: Default::default() }),
        reach: Default::default(),
        state: pill_proto::GitAccountState::Ok,
        reason: None,
        moved_onto: None,
        rev: pill_proto::Revision::ZERO,
        created_rev: pill_proto::Revision::ZERO,
    })
}

/// The person's identity a fresh checkout of `link` is given, as
/// [`seeds_of`] gives it: a Git account's own (moved or not), else the
/// forge profile the link names, read as its account. None where neither
/// is kept or the login is not plainly one ([`identity_of`]).
pub fn identity_of_link(store: &SqliteStore, link: &pill_proto::RepoLink) -> Result<Option<GitIdentity>, StoreError> {
    match (&link.profile, &link.git_account) {
        (Some(id), _) => Ok(store
            .find::<IntegrationProfileRow>(id.as_str())?
            .filter(|p| pill_proto::git_forge_of(&p.integration_id).is_some())
            .and_then(|p| account_of_profile(&p))
            .and_then(|account| identity_of(&account))),
        (None, Some(id)) => Ok(store.find::<GitAccount>(id.as_str())?.and_then(|account| identity_of(&account))),
        (None, None) => Ok(None),
    }
}

/// The key an app sign-in keeps on the hub, or why none goes.
fn app_token(keys: &Keys, secret_ref: &str, named: &str) -> (Option<String>, Option<String>) {
    match keys.secret(secret_ref).map(|(value, _)| value.trim().to_owned()) {
        Some(value) if !value.is_empty() && !value.chars().any(char::is_control) => (Some(value), None),
        Some(value) if !value.is_empty() => (None, Some(format!("the token kept for {named} is not one"))),
        _ => (None, Some(format!("no token is kept for {named}; sign it in again in Settings"))),
    }
}

/// The repositories a project's fresh sandbox is seeded with, or a
/// thread's handoff reaches (`purpose`), read from the record and the
/// hub's keys. Each is reached through a forge profile (the one its link
/// names, or the one its Git account moved to), else a Git account not
/// moved yet.
/// - A profile gives its key only where the project's work may use it for
///   `purpose`: held to where it runs, and at Standard or more to push.
/// - A moved account the profile is not given for that still reaches what
///   its own reach covers (as before the move), save a place the member
///   took its profile from: with the account's own sign-in and forge
///   alone, never the profile's key or machine.
/// - A Git account not moved gives its key where its reach covers the
///   project.
///
/// Only for an address on its own forge; a repository whose address
/// cannot be told is left out.
///
/// In the project's own order, none marked [`Seed::required`]: what a
/// handoff picks its repository among ([`crate::git_handoff`]).
pub fn seeds_of(store: &SqliteStore, keys: &Keys, project: &ProjectId, purpose: &SeedFor) -> Result<Vec<Seed>, StoreError> {
    plan_seeds(store, keys, project, purpose, None).map_err(|fail| match fail {
        PlanFail::Store(error) => error,
        // Never without a required repository.
        PlanFail::Required(why) => StoreError::Other(why),
    })
}

/// [`seeds_of`] for a thread's fresh sandbox (`purpose`): the repository
/// its work is in ([`Seed::required`]) first, never queued behind the
/// others. That is the one `preferred_repo` names (its claimed item's
/// `repo`, as [`repo_matches`] reads it), else the project's first. A
/// required one that cannot be seeded (its forge profile or Git account
/// gone, its address not one, or not on its forge) is an error naming it
/// (never its user or key) and why, never left out quietly; any other is
/// left out as [`seeds_of`] leaves it. A project with no repository needs
/// none.
pub fn seeds_of_for(store: &SqliteStore, keys: &Keys, project: &ProjectId, purpose: &SeedFor, preferred_repo: Option<&str>) -> Result<Vec<Seed>, String> {
    plan_seeds(store, keys, project, purpose, Some(preferred_repo)).map_err(|fail| match fail {
        PlanFail::Store(error) => format!("the project's repositories could not be read: {error}"),
        PlanFail::Required(why) => why,
    })
}

/// Why a project's seeds could not be planned.
enum PlanFail {
    Store(StoreError),
    /// The required repository cannot be seeded: why, naming it.
    Required(String),
}

impl From<StoreError> for PlanFail {
    fn from(error: StoreError) -> PlanFail {
        PlanFail::Store(error)
    }
}

/// A repository as one names it, to tell it among others: its path on its
/// forge (an address's scheme, any user or key, and its host dropped; an
/// SCP-like `git@host:` too), in lowercase, with no `/` around it and no
/// `.git` after it. Never holds a key: what was before an `@` is dropped.
pub(crate) fn repo_key(repo: &str) -> String {
    let repo = repo.trim().to_ascii_lowercase();
    let path = match repo.split_once("://") {
        Some((_, rest)) => rest.split_once('/').map_or("", |(_, path)| path).to_owned(),
        None => {
            let rest = repo.rsplit_once('@').map_or(repo.as_str(), |(_, rest)| rest);
            match rest.split_once(':') {
                // `host:owner/name`, as `git@host:owner/name` leaves it.
                Some((host, path)) if !host.contains('/') => path.to_owned(),
                _ => rest.to_owned(),
            }
        }
    };
    let path = path.trim_matches('/');
    path.strip_suffix(".git").unwrap_or(path).trim_matches('/').to_owned()
}

/// A repository as it may be said (in a reason, a log): with any user or
/// key in its address taken out, an SCP-like or bare `user@` alike.
pub fn shown_repo(repo: &str) -> String {
    let repo = repo.trim();
    if let Some((scheme, rest)) = repo.split_once("://") {
        // One address, whole: its user or key may hold an unencoded `/`
        // (`user:pa/ss@host`) or a quote (`it's`), so all up to its last
        // `@` goes, never cut short at either.
        return format!("{scheme}://{}", rest.rsplit_once('@').map_or(rest, |(_, rest)| rest));
    }
    repo.rsplit_once('@').map_or(repo.to_owned(), |(_, rest)| rest.to_owned())
}

/// Text with any user or key taken out of each address in it
/// (`https://user:key@host/x` → `https://host/x`): what a reason that
/// might name an address is said with, beside [`redact_token`]. All up to
/// the last `@` before the address ends (a space or a quote) goes, so a
/// key with an unencoded `/` in it (`https://u:pa/ss@host/x`) goes whole.
pub fn without_url_userinfo(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        let end = tail.find(|c: char| c.is_whitespace() || c == '`' || c == '\'' || c == '"').unwrap_or(tail.len());
        let address = &tail[..end];
        out.push_str(address.rfind('@').map_or(address, |user| &address[user + 1..]));
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// Whether `named` (an item's `repo`: `owner/name`, its address, or its
/// name alone) is the project's repository `link`: the same path, or one
/// ending the other at a `/`.
pub fn repo_matches(link: &str, named: &str) -> bool {
    let (link, named) = (repo_key(link), repo_key(named));
    if link.is_empty() || named.is_empty() {
        return false;
    }
    link == named || link.ends_with(&format!("/{named}")) || named.ends_with(&format!("/{link}"))
}

/// The seeds of `project` for `purpose` ([`seeds_of`]); `required`: for a
/// thread's fresh sandbox ([`seeds_of_for`]), with the repository it names
/// (else the first) required and first. None: in order, none required.
fn plan_seeds(store: &SqliteStore, keys: &Keys, project: &ProjectId, purpose: &SeedFor, required: Option<Option<&str>>) -> Result<Vec<Seed>, PlanFail> {
    let Some(row) = store.find::<Project>(project.as_str())? else { return Ok(Vec::new()) };
    if row.settings.repos.is_empty() || store.find::<pill_proto::Workspace>(WORKSPACE_KEY)?.is_none() {
        return Ok(Vec::new());
    }
    let repos = &row.settings.repos;
    // The one named exactly first, then one named by its end alone.
    let must: Option<usize> = required.map(|preferred| {
        preferred
            .filter(|named| !named.trim().is_empty())
            .and_then(|named| repos.iter().position(|link| repo_key(&link.repo) == repo_key(named)).or_else(|| repos.iter().position(|link| repo_matches(&link.repo, named))))
            .unwrap_or(0)
    });
    if let Some(Some(named)) = required.filter(|_| must == Some(0)).map(|preferred| preferred.filter(|named| !named.trim().is_empty())) {
        if !repo_matches(&repos[0].repo, named) {
            eprintln!("pill-hub: the repository its claimed item names ({}) is none of project {project}'s; its first is seeded as the thread's own", repo_key(named));
        }
    }
    let order: Vec<usize> = must.into_iter().chain((0..repos.len()).filter(|n| Some(*n) != must)).collect();
    let reaching = crate::reach::of_work(store, Some(project))?;
    let profiles: Vec<IntegrationProfileRow> = store.all::<IntegrationProfileRow>()?.into_iter().filter(|p| pill_proto::git_forge_of(&p.integration_id).is_some()).collect();
    let connections: Vec<IntegrationConnectionRow> = store.all::<IntegrationConnectionRow>()?;
    let place = IntegrationPlace::Project { project: project.clone() };
    let now = crate::now_ms();
    let access_of = |profile: &IntegrationProfileRow| -> Result<Option<EffectiveIntegrationAccess>, StoreError> {
        match purpose {
            SeedFor::Sandbox { provider } => {
                let at = EffectiveRuntime::Sandbox { provider: provider.clone() };
                pill_record::resolve_integration_access_for_place_at(store, &place, &profile.integration_id, Some(&profile.id), &at, now)
            }
            SeedFor::Thread { thread, runtime, .. } => pill_record::resolve_integration_access_for_thread(store, thread, &profile.integration_id, Some(&profile.id), runtime.as_ref(), now),
        }
    };
    let several = repos.len() > 1;
    let mut seeds: Vec<Seed> = Vec::new();
    for n in order {
        let link = &repos[n];
        let required = Some(n) == must;
        // The required one is never left out quietly.
        let left_out = |why: String| if required { Err(PlanFail::Required(without_url_userinfo(&format!("the project's repository {} cannot be seeded: {why}", shown_repo(&link.repo))))) } else { Ok(()) };
        let mut source = match (&link.profile, &link.git_account) {
            (Some(id), _) => match profiles.iter().find(|p| &p.id == id) {
                Some(profile) => Source::Profile(Box::new(profile.clone()), None),
                None => {
                    left_out("its forge profile is gone or of no forge; set one for it in the project's settings".into())?;
                    continue;
                }
            },
            (None, Some(id)) => match store.find::<GitAccount>(id.as_str())? {
                Some(account) => match moved_to(&profiles, id) {
                    Some(profile) => Source::Profile(Box::new(profile), Some(account)),
                    None => Source::Account(account),
                },
                None => {
                    left_out("its Git account is gone; set one for it in the project's settings".into())?;
                    continue;
                }
            },
            (None, None) => {
                left_out("it names no forge profile or Git account; set one for it in the project's settings".into())?;
                continue;
            }
        };
        // A profile the work may not use for this: a moved account goes on
        // as itself where its reach covers the project; else no key.
        let mut denied: Option<String> = None;
        let mut as_account: Option<GitAccount> = None;
        if let Source::Profile(profile, moved_from) = &source {
            let access = access_of(profile)?;
            let read_only = access.as_ref().is_some_and(|a| a.capability_tier < CapabilityTier::Standard);
            if access.is_none() || (purpose.writes() && read_only) {
                let declined = profile.git_config.as_ref().is_some_and(|g| g.declined_places.contains(&place));
                match moved_from {
                    Some(from) if reaching.covers(&from.reach) && !declined => as_account = Some(from.clone()),
                    Some(from) => denied = Some(format!("Git account {}@{} does not reach this project", from.login.trim(), from.host.trim())),
                    None if access.is_some() => {
                        denied = Some(format!("{} profile {} is read-only here: a push needs it at Standard", profile.integration_id, profile.name.trim()));
                    }
                    None => {
                        denied = Some(format!("{} profile {} is not given to this project where this runs, or is not signed in", profile.integration_id, profile.name.trim()));
                    }
                }
            }
        }
        if let Some(account) = as_account {
            source = Source::Account(account);
        }
        let account = match &source {
            Source::Account(account) => account.clone(),
            Source::Profile(profile, _) => match account_of_profile(profile) {
                Some(account) => account,
                None => {
                    left_out(format!("its forge profile {} names no forge site", profile.name.trim()))?;
                    continue;
                }
            },
        };
        let url = match repo_url(&account, &link.repo) {
            Ok(url) => url,
            Err(why) => {
                left_out(why)?;
                continue;
            }
        };
        // Only an address on the forge's own is cloned on the hub: never
        // one that would have the hub reach anywhere else (its own
        // machine, its network).
        if !same_origin(&url, &account) {
            let shown = shown_repo(&url);
            eprintln!("pill-hub: {shown} is not on its forge ({}), so it is not cloned", account.host);
            left_out(format!("{shown} is not on its forge ({})", account.host.trim()))?;
            continue;
        }
        let dir = if several { dir_of(&link.repo) } else { ".".to_owned() };
        if seeds.iter().any(|s| s.dir == dir || s.url == url) {
            continue;
        }
        // The person's identity: a moved account's own, as before the
        // move; else the account its profile reads as.
        let identity = match &source {
            Source::Profile(_, Some(from)) => identity_of(from),
            _ => identity_of(&account),
        };
        let mut seed = Seed { url, dir, user: user_of(&account), token: None, cli_account: None, profile_ask: None, token_note: None, no_ai_attribution: link.no_ai_attribution, identity, required };
        match (&source, denied) {
            (_, Some(why)) => {
                // Its key is never used, nor its machine asked.
                seed.token_note = Some(why);
            }
            (Source::Account(account), None) => {
                let named = format!("Git account {}@{}", account.login.trim(), account.host.trim());
                if !reaching.covers(&account.reach) {
                    // Out of the project's reach: its key is never used, nor
                    // its node asked.
                    seed.token_note = Some(format!("{named} does not reach this project"));
                } else {
                    match &account.sign_in {
                        GitSignIn::App { secret_ref, .. } => (seed.token, seed.token_note) = app_token(keys, secret_ref, &named),
                        GitSignIn::Cli { .. } => seed.cli_account = Some(account.clone()),
                    }
                }
            }
            (Source::Profile(profile, moved_from), None) => {
                // A moved account is named as the Git screen names it.
                let named = match moved_from {
                    Some(from) => format!("Git account {}@{}", from.login.trim(), from.host.trim()),
                    None => format!("{} profile {}", profile.integration_id, profile.name.trim()),
                };
                // Its own machine; a profile named outright, else its
                // connection's. A moved account's profile is asked of the
                // machine it names alone.
                let connection_node = || connections.iter().find(|c| c.integration_id == profile.integration_id).and_then(|c| c.default_node_id.clone());
                let node = profile.node_id.clone().or_else(|| if moved_from.is_none() { connection_node() } else { None });
                let forge_kept = pill_proto::integrations_exec::GIT_TOKEN_SECRETS.iter().any(|(id, _)| *id == profile.integration_id);
                if let Some(node) = node.filter(|_| forge_kept) {
                    seed.profile_ask = Some(ProfileAsk { profile: profile.id.clone(), integration_id: profile.integration_id.clone(), slug: profile.slug.clone(), node, host: account.host.clone() });
                }
                // Its Git settings' sign-in: what goes where its machine
                // gives none (or is from before it).
                match profile.git_config.as_ref().and_then(|g| g.sign_in.as_ref()) {
                    Some(GitSignIn::App { secret_ref, .. }) => (seed.token, seed.token_note) = app_token(keys, secret_ref, &named),
                    Some(GitSignIn::Cli { .. }) => seed.cli_account = Some(account.clone()),
                    None if seed.profile_ask.is_none() => seed.token_note = Some(format!("{named} keeps no Git sign-in on a machine of yours")),
                    None => {}
                }
            }
        }
        seeds.push(seed);
    }
    Ok(seeds)
}

/// Asks for each seed's key where it is still to be asked: a forge
/// profile's machine for its own token first ([`ProfileAsk`]), then a CLI
/// account's tool on its node. Each once however many of its repositories
/// there are, within `budget` for them all (and [`crate::git::TOKEN_WAIT`]
/// for each). A key is held in `seeds` alone, for this seeding: never
/// kept, cached or written. One not given leaves its seeds with the key
/// their sign-in kept on the hub, else none and a note of why.
pub async fn resolve_cli_tokens(seeds: &mut [Seed], forges: &crate::git::Forges, keys: &Keys, budget: Duration) {
    if seeds.iter().all(|seed| seed.cli_account.is_none() && seed.profile_ask.is_none()) {
        return;
    }
    let until = tokio::time::Instant::now() + budget;
    let paired = keys.nodes();
    let name_of = |node: &NodeId| paired.iter().find(|p| p.id == *node).map(|p| p.name.trim().to_owned()).filter(|name| !name.is_empty()).unwrap_or_else(|| node.to_string());
    let mut profiles_asked: std::collections::HashMap<IntegrationProfileId, Result<String, String>> = std::collections::HashMap::new();
    for seed in seeds.iter_mut() {
        let Some(ask) = seed.profile_ask.take() else { continue };
        // A key its Git settings keep on the hub is in hand already: its
        // machine is not asked as well.
        if seed.token.is_some() {
            continue;
        }
        let got = match profiles_asked.get(&ask.profile) {
            Some(got) => got.clone(),
            None => {
                let name = name_of(&ask.node);
                let left = until.saturating_duration_since(tokio::time::Instant::now());
                // With its CLI still to ask after it, half of what is left at
                // most: a machine slow to answer never takes the fallback's
                // time too.
                let most = if seed.cli_account.is_some() { left / 2 } else { left };
                let got = if most.is_zero() {
                    Err(format!("there was no time left to ask {name} for a token for {}", ask.host))
                } else {
                    forges.profile_token(&ask.node, &name, &ask.integration_id, &ask.slug, &ask.host, most.min(crate::git::TOKEN_WAIT)).await
                };
                profiles_asked.insert(ask.profile.clone(), got.clone());
                got
            }
        };
        match got {
            Ok(token) => {
                (seed.token, seed.token_note) = (Some(token), None);
                // Given: its CLI is never asked as well.
                seed.cli_account = None;
            }
            // Its Git settings' sign-in goes instead: a key kept on the hub
            // already, or its CLI still to ask.
            Err(why) if seed.token.is_none() && seed.cli_account.is_none() => seed.token_note = Some(why),
            Err(_) => {}
        }
    }
    let mut asked: std::collections::HashMap<pill_proto::GitAccountId, Result<String, String>> = std::collections::HashMap::new();
    for seed in seeds.iter_mut() {
        let Some(account) = seed.cli_account.take() else { continue };
        let GitSignIn::Cli { node, .. } = &account.sign_in else { continue };
        let got = match asked.get(&account.id) {
            Some(got) => got.clone(),
            None => {
                let name = name_of(node);
                let left = until.saturating_duration_since(tokio::time::Instant::now());
                let got = if left.is_zero() {
                    Err(format!("there was no time left to ask {name} for a token for {}", account.host.trim()))
                } else {
                    let wait = left.min(crate::git::TOKEN_WAIT);
                    let asked_at = tokio::time::Instant::now();
                    match forges.cli_token(&account, &name, wait).await {
                        // Failed for a while, and quickly (never one that
                        // took its whole wait): asked once more, within
                        // what is left.
                        Err(why) if token_worth_asking_again(&why, asked_at.elapsed(), wait) => {
                            let left = until.saturating_duration_since(tokio::time::Instant::now());
                            if left < MIN_RETRY_HEADROOM {
                                Err(why)
                            } else {
                                forges.cli_token(&account, &name, left.min(crate::git::TOKEN_WAIT)).await
                            }
                        }
                        got => got,
                    }
                };
                asked.insert(account.id.clone(), got.clone());
                got
            }
        };
        match got {
            Ok(token) => (seed.token, seed.token_note) = (Some(token), None),
            Err(why) => (seed.token, seed.token_note) = (None, Some(why)),
        }
    }
}

/// Whether a CLI's failure to give a token is worth one more ask
/// ([`resolve_cli_tokens`]): the forge, the network or its node failing for
/// a while ([`is_transient_git_error`]), said before its wait was out. One
/// that took its whole wait (a node that never answers) is not asked
/// again: that would only spend the seeding's time twice.
fn token_worth_asking_again(why: &str, took: Duration, wait: Duration) -> bool {
    took + MIN_RETRY_HEADROOM < wait && is_transient_git_error(why)
}

/// Where no CLI can be asked: each CLI account's seeds go with no key, and
/// say why.
pub fn cli_unasked(seeds: &mut [Seed], why: &str) {
    for seed in seeds.iter_mut() {
        let profile = seed.profile_ask.take().is_some();
        if seed.cli_account.take().is_some() || (profile && seed.token.is_none()) {
            seed.token_note = Some(why.to_owned());
        }
    }
}

/// A repository's plain `https://` address: `owner/name` on the account's
/// forge, or the address given. Never one with a user or key in it.
pub fn repo_url(account: &GitAccount, repo: &str) -> Result<String, String> {
    let repo = repo.trim().trim_end_matches('/');
    let url = if repo.contains("://") {
        repo.to_owned()
    } else {
        let path = repo.trim_start_matches('/');
        if path.is_empty() || path.contains('@') || path.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
            return Err(format!("`{}` is not a repository's path", shown_repo(repo)));
        }
        format!("{}/{}", forge_base(account).trim_end_matches('/'), path)
    };
    let url = if url.ends_with(".git") { url } else { format!("{url}.git") };
    let (authority, path) = split_https(&url).ok_or("a repository is cloned over https:// alone")?;
    // Any `@` at all: a user or key with an unencoded `/` in it
    // (`https://user:pa/ss@host/x`) ends the authority early and would
    // otherwise pass as a path.
    if authority.is_empty() || url.contains('@') || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("a repository's address names no user, key or space".into());
    }
    if !plain_path(path) {
        return Err("a repository's address is a plain path: no `.` or `..`, no query, no fragment".into());
    }
    Ok(url)
}

/// The account's forge's address: its `base_url`, else its host's.
fn forge_base(account: &GitAccount) -> String {
    account.base_url.clone().unwrap_or_else(|| format!("https://{}", account.host.trim()))
}

/// An `https://` address's authority and path, or None for any other.
fn split_https(url: &str) -> Option<(&str, &str)> {
    let rest = url.get(..8).filter(|s| s.eq_ignore_ascii_case("https://")).map(|_| &url[8..])?;
    let at = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    Some((&rest[..at], &rest[at..]))
}

/// Whether an address's path is plain: no `.` or `..` segment, no query
/// and no fragment, so what is checked is what is fetched.
fn plain_path(path: &str) -> bool {
    !path.contains(['?', '#']) && !path.split('/').any(|part| part == "." || part == "..")
}

/// An authority's host (lowercase) and port (443 when none is written).
fn host_port(authority: &str) -> Option<(String, u16)> {
    if authority.contains('@') {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, 443),
    };
    (!host.is_empty()).then(|| (host.to_ascii_lowercase(), port))
}

/// Whether `url` is on the account's own forge: `https`, the same host (in
/// any case) and port, and under its base address's path, at a segment's
/// edge. Only then may the account's key go with it.
pub fn same_origin(url: &str, account: &GitAccount) -> bool {
    let base = forge_base(account);
    let (Some((url_auth, url_path)), Some((base_auth, base_path))) = (split_https(url), split_https(&base)) else { return false };
    let (Some(at), Some(own)) = (host_port(url_auth), host_port(base_auth)) else { return false };
    if at != own || !plain_path(url_path) {
        return false;
    }
    let prefix = base_path.trim_end_matches('/');
    prefix.is_empty() || url_path == prefix || url_path.starts_with(&format!("{prefix}/"))
}

/// The folder a repository is cloned into beside others: its name, in
/// letters, digits, `.`, `_` and `-`.
pub fn dir_of(repo: &str) -> String {
    let name = repo.trim().trim_end_matches('/').rsplit('/').next().unwrap_or_default().trim_end_matches(".git");
    let clean: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c } else { '-' }).collect();
    let clean = clean.trim_start_matches(['.', '-']).to_owned();
    if clean.is_empty() {
        "repo".into()
    } else {
        clean
    }
}

/// Who a key is said to be for: what each forge takes with a key in the
/// password's place.
fn user_of(account: &GitAccount) -> String {
    match account.forge {
        Forge::Gitlab => "oauth2".into(),
        _ if !account.login.trim().is_empty() => account.login.trim().to_owned(),
        _ => "x-access-token".into(),
    }
}

/// Text with every key it might hold hidden.
pub fn redact_secret(text: &str, secrets: &[&str]) -> String {
    let mut out = redact_token(text);
    for secret in secrets.iter().map(|s| s.trim()).filter(|s| s.len() >= 4) {
        out = out.replace(secret, "[redacted]");
    }
    out
}

/// A repository cloned on the hub, packed to send: its folder, only the
/// hub's user's, removed with everything in it (the key's file too) when
/// this is dropped (by the last of the seedings that share it).
pub struct Cloned {
    dir: PathBuf,
    /// The bare clone, as a tarball (not gzipped: Git's packs are already).
    pub packed: PathBuf,
}

impl Cloned {
    /// An empty folder for one clone, under `limits`' work folder.
    fn new(limits: &SeedLimits) -> Result<Cloned, String> {
        let dir = private_dir(limits.work.as_deref())?;
        Ok(Cloned { packed: dir.join("repo.tar"), dir })
    }
}

impl Drop for Cloned {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Empties the folder clones are made in: what a hub that stopped while
/// it cloned left (a key's file among it) is never kept. Its cache of
/// clones ([`cache_dir_for`]) keeps only whole entries, none older than
/// [`CACHE_MAX_AGE`], within [`CACHE_MAX_BYTES`].
pub fn sweep(work: &Path) {
    if let Ok(entries) = std::fs::read_dir(work) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with("pill-seed-") {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    if let Some(cache) = cache_dir_for(work) {
        prune_cache(&cache, CACHE_MAX_BYTES, None, true);
    }
}

/// The hub's cache of packed clones, beside the folder clones are made in
/// (`<data>/seeding` → `<data>/seeding-cache`): never in it, so that
/// folder is empty once every clone is sent.
fn cache_dir_for(work: &Path) -> Option<PathBuf> {
    let name = work.file_name()?.to_string_lossy().into_owned();
    Some(work.with_file_name(format!("{name}-cache")))
}

/// What a repository's `HEAD` is: its commit, and the branch it names (None
/// where it is detached).
#[derive(Clone, Debug, PartialEq, Eq)]
struct HeadRef {
    oid: String,
    symref: Option<String>,
}

fn is_oid(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A ref's name as `HEAD` may name it: under `refs/`, no `..`, no empty or
/// dotted segment, no control character.
fn is_ref_name(name: &str) -> bool {
    name.starts_with("refs/")
        && !name.contains("..")
        && !name.ends_with('/')
        && !name.chars().any(|c| c.is_control() || c == '\\' || c == ' ')
        && !name.split('/').any(|part| part.is_empty() || part == "." || part.starts_with('.'))
}

/// A bare repository's `HEAD`, read from its files alone (no `git` run):
/// `HEAD`, the loose ref it names, else `packed-refs`. None for an empty
/// repository or anything not plainly one.
fn read_bare_head(bare: &Path) -> Option<HeadRef> {
    let head = std::fs::read_to_string(bare.join("HEAD")).ok()?;
    let head = head.trim();
    if is_oid(head) {
        return Some(HeadRef { oid: head.to_ascii_lowercase(), symref: None });
    }
    let symref = head.strip_prefix("ref:")?.trim();
    if !is_ref_name(symref) {
        return None;
    }
    let loose = std::fs::read_to_string(bare.join(symref)).ok().map(|s| s.trim().to_owned()).filter(|s| is_oid(s));
    let oid = loose.or_else(|| {
        let packed = std::fs::read_to_string(bare.join("packed-refs")).ok()?;
        packed.lines().filter(|l| !l.starts_with('#') && !l.starts_with('^')).find_map(|l| {
            let (oid, name) = l.trim().split_once(' ')?;
            (name.trim() == symref && is_oid(oid)).then(|| oid.to_owned())
        })
    })?;
    Some(HeadRef { oid: oid.to_ascii_lowercase(), symref: Some(symref.to_owned()) })
}

/// What `git ls-remote --symref -- <url> HEAD` says of `HEAD`; None where
/// it says nothing (an empty repository).
fn parse_ls_remote(out: &str) -> Option<HeadRef> {
    let mut symref = None;
    let mut oid = None;
    for line in out.lines() {
        let Some((left, name)) = line.split_once('\t') else { continue };
        if name.trim() != "HEAD" {
            continue;
        }
        match left.strip_prefix("ref:") {
            Some(target) if is_ref_name(target.trim()) => symref = Some(target.trim().to_owned()),
            Some(_) => {}
            None if is_oid(left.trim()) => oid = Some(left.trim().to_ascii_lowercase()),
            None => {}
        }
    }
    Some(HeadRef { oid: oid?, symref })
}

/// The cache's name for a repository as one key reaches it: from its
/// address and the key (or none), so a clone made with one key is never
/// sent for another, nor for none. Names no key.
fn cache_key(seed: &Seed) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut field = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(bytes);
    };
    field(b"pill-sandbox-seed-cache-v1");
    field(seed.url.as_bytes());
    match &seed.token {
        Some(token) => {
            field(b"auth");
            field(seed.user.as_bytes());
            field(token.as_bytes());
        }
        None => field(b"anon"),
    }
    crate::keys::hex(&hash.finalize())
}

/// What a refresh ([`refresh`]) that asked the forge found of it, for the
/// seedings that waited on it.
#[derive(Clone, Copy, Debug)]
enum SlotOutcome {
    /// The cache was found current, or made so, by a read of the forge
    /// begun at `probe_started`.
    Verified { probe_started: tokio::time::Instant },
    /// The forge failed for a while.
    ForgeFailing,
}

/// A Git failure as it may be told to another seeding of the same
/// repository (and key): Git's own words, or a whole message (a timeout).
/// Names no seeding's note.
#[derive(Clone, Debug)]
enum SharedFail {
    Git(String),
    Raw(String),
}

/// `fail` as `seed`'s failure: with its own note (its key hidden).
fn said_for(seed: &Seed, fail: &SharedFail) -> String {
    let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
    match fail {
        SharedFail::Git(short) => match &seed.token_note {
            Some(note) => format!("its clone failed ({}): {short}", redact_secret(note, &hidden)),
            None => format!("its clone failed: {short}"),
        },
        SharedFail::Raw(why) => why.clone(),
    }
}

/// How far a refresh is.
#[derive(Clone)]
enum Step {
    /// What it does now, as a seeding that stops waiting says it.
    Doing(&'static str),
    Done(Landed),
}

/// What a refresh came to: the clone to send, shared by every seeding it
/// answers, or why there is none (each says it with its own note,
/// [`said_for`]).
#[derive(Clone)]
struct Landed {
    got: Result<std::sync::Arc<Cloned>, SharedFail>,
    outcome: Option<SlotOutcome>,
    started: tokio::time::Instant,
}

impl Landed {
    /// Whether this answers a seeding that came at `came`: it read the
    /// forge about then or since (so a commit made before it came is never
    /// missed), or found the forge failing. A refresh begun once it came
    /// always does.
    fn answers(&self, came: tokio::time::Instant, retry: Retry) -> bool {
        let read = match self.outcome {
            Some(SlotOutcome::ForgeFailing) => return true,
            Some(SlotOutcome::Verified { probe_started }) => probe_started,
            None => self.started,
        };
        came.saturating_duration_since(read) <= retry.verified_window
    }
}

/// One cached repository in this hub: the refresh of it running now, if one
/// is. Only one ever is, so seedings of it at once ask its forge once and
/// never write over each other. Its lock is held for a moment alone, never
/// while the forge is asked.
#[derive(Default)]
struct KeySlot {
    running: std::sync::Mutex<Option<tokio::sync::watch::Receiver<Step>>>,
}

impl KeySlot {
    fn running(&self) -> std::sync::MutexGuard<'_, Option<tokio::sync::watch::Receiver<Step>>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A running refresh's hold on its slot: let go however it ends (a panic
/// too), so the next seeding starts another.
struct Running(std::sync::Arc<KeySlot>);

impl Drop for Running {
    fn drop(&mut self) {
        *self.0.running() = None;
    }
}

type Slots = std::sync::Mutex<std::collections::HashMap<(PathBuf, String), std::sync::Weak<KeySlot>>>;

fn slots() -> std::sync::MutexGuard<'static, std::collections::HashMap<(PathBuf, String), std::sync::Weak<KeySlot>>> {
    static SLOTS: std::sync::OnceLock<Slots> = std::sync::OnceLock::new();
    SLOTS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// The slot of the cached repository `key` in `dir`.
fn cache_slot(dir: &Path, key: &str) -> std::sync::Arc<KeySlot> {
    let mut slots = slots();
    slots.retain(|_, slot| slot.strong_count() > 0);
    let at = (dir.to_path_buf(), key.to_owned());
    if let Some(slot) = slots.get(&at).and_then(std::sync::Weak::upgrade) {
        return slot;
    }
    let slot = std::sync::Arc::new(KeySlot::default());
    slots.insert(at, std::sync::Arc::downgrade(&slot));
    slot
}

/// The cached repositories in `dir` a seeding waits on or a refresh writes
/// now: never pruned from under it.
fn live_keys(dir: &Path) -> std::collections::HashSet<String> {
    slots().iter().filter(|((at, _), slot)| at == dir && slot.strong_count() > 0).map(|((_, key), _)| key.clone()).collect()
}

/// A file's size and SHA-256, read off the hub's async workers.
async fn digest(path: PathBuf) -> std::io::Result<(u64, String)> {
    tokio::task::spawn_blocking(move || {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        let mut file = std::fs::File::open(&path)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 256 * 1024];
        let mut bytes = 0u64;
        loop {
            match file.read(&mut buf)? {
                0 => break,
                n => {
                    hash.update(&buf[..n]);
                    bytes += n as u64;
                }
            }
        }
        Ok((bytes, crate::keys::hex(&hash.finalize())))
    })
    .await
    .unwrap_or_else(|e| Err(std::io::Error::other(e)))
}

/// Why a cached copy could not be sent: it is not whole (or gone), so it is
/// dropped; or the hub could not read it, so it is kept.
#[derive(Debug, PartialEq, Eq)]
enum ServeFail {
    Corrupt,
    Local,
}

impl ServeFail {
    fn of(error: &std::io::Error) -> ServeFail {
        if error.kind() == std::io::ErrorKind::NotFound {
            ServeFail::Corrupt
        } else {
            ServeFail::Local
        }
    }
}

/// One repository's place in the cache.
#[derive(Clone)]
struct CacheEntry {
    dir: PathBuf,
    key: String,
}

/// What the cache holds of a repository: its `HEAD`, how long since it was
/// last made or found current, its size and its digest.
struct Cached {
    head: HeadRef,
    age: Duration,
    bytes: u64,
    sha256: String,
}

impl Cached {
    /// Whether it may be sent while the forge fails for a while.
    fn stale_ok(&self, limits: &SeedLimits) -> bool {
        self.age <= CACHE_STALE_MAX && self.bytes <= limits.most_bytes
    }
}

impl CacheEntry {
    /// The cache entry for `seed`, where clones are made in a named folder.
    fn of(limits: &SeedLimits, seed: &Seed) -> Option<CacheEntry> {
        let dir = cache_dir_for(limits.work.as_deref()?)?;
        Some(CacheEntry { dir, key: cache_key(seed) })
    }

    fn tar(&self) -> PathBuf {
        self.dir.join(format!("{}.tar", self.key))
    }

    fn meta(&self) -> PathBuf {
        self.dir.join(format!("{}.meta", self.key))
    }

    /// What is cached, if a whole entry is: its description, and a tarball
    /// of the size it says.
    fn load(&self) -> Option<Cached> {
        let text = std::fs::read_to_string(self.meta()).ok()?;
        let mut lines = text.lines();
        if lines.next()? != "pill-seed-cache v2" {
            return None;
        }
        let oid = lines.next()?.strip_prefix("oid ")?.trim().to_owned();
        let symref = match lines.next()?.strip_prefix("symref ")?.trim() {
            "-" => None,
            name if is_ref_name(name) => Some(name.to_owned()),
            _ => return None,
        };
        let bytes: u64 = lines.next()?.strip_prefix("bytes ")?.trim().parse().ok()?;
        let sha256 = lines.next()?.strip_prefix("sha256 ")?.trim().to_ascii_lowercase();
        if !is_oid(&oid) || bytes == 0 || sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let on_disk = std::fs::metadata(self.tar()).ok().filter(|m| m.is_file()).map(|m| m.len())?;
        if on_disk != bytes {
            return None;
        }
        let age = std::fs::metadata(self.meta()).and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).unwrap_or_default();
        Some(Cached { head: HeadRef { oid, symref }, age, bytes, sha256 })
    }

    /// Where a seeding holds the cached tarball it may send: in its own
    /// folder, so pruning the cache meanwhile never takes it away.
    fn pin_of(cloned: &Cloned) -> PathBuf {
        cloned.dir.join("cached.tar")
    }

    /// Holds the cached tarball in `cloned`'s folder.
    fn pin(&self, cloned: &Cloned) -> std::io::Result<()> {
        let pin = CacheEntry::pin_of(cloned);
        let _ = std::fs::remove_file(&pin);
        if std::fs::hard_link(self.tar(), &pin).is_err() {
            std::fs::copy(self.tar(), &pin)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&pin, std::fs::Permissions::from_mode(0o600))?;
            }
        }
        Ok(())
    }

    /// Puts the cached tarball (held, else held now) where `cloned` sends
    /// it from, once it is found whole: its size and digest as described.
    async fn serve(&self, cached: &Cached, cloned: &Cloned) -> Result<(), ServeFail> {
        let pin = CacheEntry::pin_of(cloned);
        if !pin.is_file() {
            self.pin(cloned).map_err(|e| ServeFail::of(&e))?;
        }
        let whole = match digest(pin.clone()).await {
            Ok((bytes, sha256)) => bytes == cached.bytes && sha256 == cached.sha256,
            Err(e) => {
                let _ = std::fs::remove_file(&pin);
                return Err(ServeFail::of(&e));
            }
        };
        if !whole {
            let _ = std::fs::remove_file(&pin);
            return Err(ServeFail::Corrupt);
        }
        let _ = std::fs::remove_file(&cloned.packed);
        std::fs::rename(&pin, &cloned.packed).map_err(|e| ServeFail::of(&e))
    }

    /// Drops the entry where it was found not whole.
    fn evict_if(&self, fail: &ServeFail) {
        if *fail == ServeFail::Corrupt {
            self.evict();
        }
    }

    /// Puts `packed` in the cache as `head`: the old entry gone first, its
    /// tarball then its description (with the tarball's size and digest)
    /// each written whole and to disk before they are named, only the hub's
    /// user's. Then the cache is kept within its size.
    async fn publish(&self, packed: &Path, head: &HeadRef) -> Result<(), String> {
        let (bytes, sha256) = digest(packed.to_path_buf()).await.map_err(|e| format!("its clone could not be read to cache it: {e}"))?;
        private_folder(&self.dir)?;
        let _ = std::fs::remove_file(self.meta());
        let tmp = self.dir.join(format!("{}.tar.tmp-{}", self.key, crate::keys::random_hex(6)?));
        // Off the hub's async workers: up to a whole clone copied and flushed.
        // It removes what it half wrote itself, should this be let go meanwhile.
        let (from, half, to) = (packed.to_path_buf(), tmp.clone(), self.tar());
        let written = tokio::task::spawn_blocking(move || put_whole(&from, &half, &to).inspect_err(|_| drop(std::fs::remove_file(&half)))).await;
        written.unwrap_or_else(|e| {
            let _ = std::fs::remove_file(&tmp);
            Err(format!("caching its clone: {e}"))
        })?;
        let meta = format!("pill-seed-cache v2\noid {}\nsymref {}\nbytes {bytes}\nsha256 {sha256}\n", head.oid, head.symref.as_deref().unwrap_or("-"));
        let tmp = self.dir.join(format!("{}.meta.tmp-{}", self.key, crate::keys::random_hex(6)?));
        let written = write_private(&tmp, &meta, 0o600).and_then(|()| sync(&tmp)).and_then(|()| std::fs::rename(&tmp, self.meta()).map_err(|e| format!("caching its clone: {e}")));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::remove_file(self.tar());
            return written;
        }
        prune_cache(&self.dir, CACHE_MAX_BYTES, Some(&self.key), false);
        Ok(())
    }

    /// Marks the entry current: just found so at its forge.
    fn touch(&self) {
        if let Ok(file) = std::fs::File::options().write(true).open(self.meta()) {
            let _ = file.set_modified(std::time::SystemTime::now());
        }
    }

    fn evict(&self) {
        let _ = std::fs::remove_file(self.meta());
        let _ = std::fs::remove_file(self.tar());
    }
}

/// Puts `from` at `to` by way of `tmp`: linked (else copied), only the
/// hub's user's, on disk, then named.
fn put_whole(from: &Path, tmp: &Path, to: &Path) -> Result<(), String> {
    if std::fs::hard_link(from, tmp).is_err() {
        std::fs::copy(from, tmp).map_err(|e| format!("caching its clone: {e}"))?;
    }
    set_mode(tmp, 0o600)?;
    sync(tmp)?;
    std::fs::rename(tmp, to).map_err(|e| format!("caching its clone: {e}"))
}

/// A file's bytes put on disk. Opened to write: Windows flushes no file
/// open only to read.
fn sync(path: &Path) -> Result<(), String> {
    std::fs::OpenOptions::new().read(true).write(true).open(path).and_then(|file| file.sync_all()).map_err(|e| format!("{}: {e}", path.display()))
}

/// Makes `dir` if it is not there, only the hub's user's.
fn private_folder(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    set_mode(dir, 0o700)
}

fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

/// Keeps the cache within `most` bytes, dropping the least recently current
/// entries first, and none older than [`CACHE_MAX_AGE`]; never `keep`, nor
/// one a seeding holds or waits on now ([`live_keys`]). With `all` (the hub
/// starting, nothing being written), what is not a whole entry goes too: a
/// half-written file, a tarball or description alone, one an older hub kept
/// (`.tgz`), anything else.
fn prune_cache(dir: &Path, most: u64, keep: Option<&str>, all: bool) {
    use std::collections::HashMap;
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let live = live_keys(dir);
    let kept = |key: &str| keep == Some(key) || live.contains(key);
    // Each key's tarball size and description's time, as found.
    let mut found: HashMap<String, (Option<u64>, Option<std::time::SystemTime>)> = HashMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let meta = entry.metadata().ok();
        let whole = name.rsplit_once('.').filter(|(key, ext)| matches!(*ext, "tar" | "meta") && key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) && meta.as_ref().is_some_and(|m| m.is_file()));
        match whole {
            Some((key, "tar")) => found.entry(key.to_owned()).or_default().0 = meta.map(|m| m.len()),
            Some((key, _)) => found.entry(key.to_owned()).or_default().1 = meta.and_then(|m| m.modified().ok()),
            None if all => {
                if path.is_dir() {
                    let _ = std::fs::remove_dir_all(&path);
                } else {
                    let _ = std::fs::remove_file(&path);
                }
            }
            None => {}
        }
    }
    let gone = |key: &str| {
        let _ = std::fs::remove_file(dir.join(format!("{key}.meta")));
        let _ = std::fs::remove_file(dir.join(format!("{key}.tar")));
    };
    let mut whole: Vec<(String, u64, std::time::SystemTime)> = Vec::new();
    for (key, (bytes, at)) in found {
        match (bytes, at) {
            (Some(bytes), Some(at)) => {
                let old = at.elapsed().is_ok_and(|age| age > CACHE_MAX_AGE);
                if old && !kept(&key) {
                    gone(&key);
                } else {
                    whole.push((key, bytes, at));
                }
            }
            _ if all && !kept(&key) => gone(&key),
            _ => {}
        }
    }
    let mut total: u64 = whole.iter().map(|(_, bytes, _)| *bytes).sum();
    whole.sort_by_key(|(_, _, at)| *at);
    for (key, bytes, _) in whole {
        if total <= most {
            break;
        }
        if kept(&key) {
            continue;
        }
        gone(&key);
        total = total.saturating_sub(bytes);
    }
}

/// A folder of its own under `work` (or the system's temporary folder),
/// only the hub's user's.
fn private_dir(work: Option<&Path>) -> Result<PathBuf, String> {
    let name = format!("pill-seed-{}", crate::keys::random_hex(12)?);
    let under = work.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&under).map_err(|e| format!("a folder for the clone: {e}"))?;
    let dir = under.join(name);
    std::fs::create_dir(&dir).map_err(|e| format!("a folder for the clone: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| format!("a folder for the clone: {e}"))?;
    }
    Ok(dir)
}

/// Writes a file that must not be there yet, made with `mode` from the
/// start (never readable by others for a moment), then held to it.
fn write_private(path: &Path, text: &str, mode: u32) -> Result<(), String> {
    use std::io::Write;
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.mode(mode);
    }
    let mut file = open.open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

/// Why a command run on the hub came to nothing: it ran out of time (as a
/// slow forge would have it), or the hub could not run it.
enum RunFail {
    TimedOut(String),
    Local(String),
}

impl From<RunFail> for String {
    fn from(fail: RunFail) -> String {
        match fail {
            RunFail::TimedOut(why) | RunFail::Local(why) => why,
        }
    }
}

/// Runs a command on the hub in a process group of its own, for at most
/// `within`: every process it started (Git's helpers, `tar`'s) is killed
/// when it ends, runs out of time or is let go, so none outlives it. Out of
/// time is said with "timed out", as [`SEEDING_TIMED_OUT`] is.
async fn run_within(mut command: tokio::process::Command, within: Duration, what: &str) -> Result<std::process::Output, RunFail> {
    #[cfg(unix)]
    command.process_group(0);
    command.kill_on_drop(true);
    let child = command.spawn().map_err(|e| RunFail::Local(format!("{what} could not be run on the hub: {e}")))?;
    let _group = crate::sandboxes::Group::of(child.id());
    match tokio::time::timeout(within, child.wait_with_output()).await {
        Ok(ran) => ran.map_err(|e| RunFail::Local(format!("{what}: {e}"))),
        Err(_) => Err(RunFail::TimedOut(format!("{what} took longer than {} s (timed out)", within.as_secs()))),
    }
}

/// Clones one repository on the hub, shallow and bare, with redirects off
/// and its key (if any) given to Git through a one-shot askpass for its
/// own forge alone, then packs it. Refused past `within`, or larger than
/// `most_bytes`.
///
/// The forge failing for a while ([`is_transient_git_error`]) is tried
/// again, within `within`. Where clones are made in a named folder, each is
/// cached beside it ([`cache_dir_for`]), by its address and key: sent again
/// while the forge's `HEAD` is the same, and while the forge fails for a
/// while (for [`CACHE_STALE_MAX`]). A refusal is never answered from the
/// cache, and drops what it held. Seedings of one repository at once share
/// one refresh of it ([`join_refresh`]): `within` bounds how long this one
/// waits, never the refresh. Where that is less than a clone may take
/// ([`SeedLimits::clone`]), running out of it is said as the time this
/// seeding had left.
pub async fn clone_on_hub(seed: &Seed, limits: &SeedLimits, within: Duration) -> Result<std::sync::Arc<Cloned>, String> {
    clone_on_hub_with(seed, limits, within, Retry::PROD).await
}

/// What kind of failure a Git call's was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GitFailKind {
    /// The forge or the network, for a while: tried again, or the cache.
    Transient,
    /// The forge refused (a key, a repository, a redirect): what was cached
    /// with this key is dropped.
    Refused,
    /// The hub could not run it: neither dropped nor sent from the cache.
    Local,
}

/// Why a Git call failed: said as the clone's failure, its key hidden; as
/// it may be told another seeding; and (for one that failed for a while)
/// whether the forge was the cause, never this seeding's own deadline,
/// so that others that waited may take it as theirs; and whether what ended
/// it was the hub's clock (`timed_out`), not anything the forge or the way
/// to it said.
#[derive(Debug)]
struct GitFail {
    why: String,
    kind: GitFailKind,
    shared: SharedFail,
    shareable: bool,
    timed_out: bool,
}

/// Why a clone could not be made: Git's failure, or anything else (its
/// size, its packing).
enum CloneFail {
    Git(GitFail),
    Other(String),
}

impl From<String> for CloneFail {
    fn from(why: String) -> CloneFail {
        CloneFail::Other(why)
    }
}

impl CloneFail {
    fn into_message(self) -> String {
        match self {
            CloneFail::Git(fail) => fail.why,
            CloneFail::Other(why) => why,
        }
    }
}

fn too_large(limits: &SeedLimits) -> String {
    format!("it is larger than {} MiB", limits.most_bytes / (1024 * 1024))
}

fn said_stale(seed: &Seed, cached: &Cached, why: &str) {
    eprintln!("pill-hub: using cached seed for {} (age {}s) after transient forge error: {why}", seed.url, cached.age.as_secs());
}

async fn clone_on_hub_with(seed: &Seed, limits: &SeedLimits, within: Duration, retry: Retry) -> Result<std::sync::Arc<Cloned>, String> {
    let came = tokio::time::Instant::now();
    let deadline = came + within;
    let Some(cache) = CacheEntry::of(limits, seed) else {
        let cloned = Cloned::new(limits)?;
        fresh_clone(seed, limits, &cloned, deadline, retry).await.map_err(CloneFail::into_message)?;
        return Ok(std::sync::Arc::new(cloned));
    };
    let slot = cache_slot(&cache.dir, &cache.key);
    // Twice at most: the refresh running as this came may have read the
    // forge too long before; the one after it was begun since.
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Err("seeding ran out of time waiting for its clone (timed out)".into());
        }
        let mut step = join_refresh(&slot, seed, limits, &cache, retry);
        let waited = tokio::time::timeout_at(deadline, step.wait_for(|step| matches!(step, Step::Done(_)))).await.map(|done| done.map(|step| step.clone()));
        match waited {
            Ok(Ok(Step::Done(landed))) if landed.answers(came, retry) => return landed.got.map_err(|fail| said_for(seed, &fail)),
            Ok(Ok(_)) => {}
            Ok(Err(_)) => return Err("its clone stopped on the hub before it was done".into()),
            Err(_) => {
                let doing = match *step.borrow() {
                    Step::Doing(what) => what,
                    Step::Done(_) => "its clone",
                };
                // Only a wait of a clone's whole time says the clone is slow:
                // a shorter one is what the seeding had left, and no limit.
                return Err(if within < limits.clone {
                    format!("{doing} was not done in the {} s this seeding had left (timed out)", within.as_secs())
                } else {
                    format!("{doing} took longer than {} s (timed out)", within.as_secs())
                });
            }
        }
    }
}

/// The refresh of `cache` running now, else one begun now: a task of its
/// own, with a clone's whole time ([`SeedLimits::clone`]) whoever began it
/// and however little time they had left. It goes on when they stop
/// waiting, so what it clones is cached for whoever comes next: a clone
/// longer than some seedings have left never keeps the cache behind for all.
fn join_refresh(slot: &std::sync::Arc<KeySlot>, seed: &Seed, limits: &SeedLimits, cache: &CacheEntry, retry: Retry) -> tokio::sync::watch::Receiver<Step> {
    let mut running = slot.running();
    if let Some(step) = running.as_ref() {
        return step.clone();
    }
    let (says, step) = tokio::sync::watch::channel(Step::Doing("its clone"));
    *running = Some(step.clone());
    drop(running);
    let hold = Running(slot.clone());
    let (seed, limits, cache) = (seed.clone(), limits.clone(), cache.clone());
    tokio::spawn(async move {
        let landed = refresh(&seed, &limits, &cache, retry, &says).await;
        // Let go before it is said: one that finds it too old begins another.
        drop(hold);
        says.send_replace(Step::Done(landed));
    });
    step
}

/// One refresh, by [`join_refresh`]'s task.
async fn refresh(seed: &Seed, limits: &SeedLimits, cache: &CacheEntry, retry: Retry, says: &tokio::sync::watch::Sender<Step>) -> Landed {
    let started = tokio::time::Instant::now();
    let cloned = match Cloned::new(limits) {
        Ok(cloned) => cloned,
        Err(why) => return Landed { got: Err(SharedFail::Raw(why)), outcome: None, started },
    };
    let (got, outcome) = check_or_clone(seed, limits, cache, &cloned, started + limits.clone, retry, says).await;
    Landed { got: got.map(|()| std::sync::Arc::new(cloned)), outcome, started }
}

/// What is cached sent where its forge's `HEAD` is the same, else cloned
/// (and cached) afresh, else (the forge failing for a while, never the hub
/// out of time to clone) what is cached sent if recent enough. What came of
/// it, and what it found of the forge. Run by one refresh at a time
/// ([`join_refresh`]), which says to `says` what it does.
async fn check_or_clone(seed: &Seed, limits: &SeedLimits, cache: &CacheEntry, cloned: &Cloned, deadline: tokio::time::Instant, retry: Retry, says: &tokio::sync::watch::Sender<Step>) -> (Result<(), SharedFail>, Option<SlotOutcome>) {
    // Held at once, so a prune while the forge is asked never takes it.
    let cached = cache.load().filter(|_| cache.pin(cloned).is_ok());
    let Some(cached) = cached else {
        // Nothing cached: cloned, and cached where its `HEAD` is known.
        return match clone_into_cache(seed, limits, cache, cloned, deadline, retry).await {
            Ok(outcome) => (Ok(()), outcome),
            Err(CloneFail::Other(why)) => (Err(SharedFail::Raw(why)), None),
            Err(CloneFail::Git(fail)) if fail.kind == GitFailKind::Transient => {
                (Err(fail.shared), fail.shareable.then_some(SlotOutcome::ForgeFailing))
            }
            Err(CloneFail::Git(fail)) => {
                if fail.kind == GitFailKind::Refused {
                    cache.evict();
                }
                (Err(fail.shared), None)
            }
        };
    };
    // A forge that hangs gives way to a recent cached copy in time for
    // those waiting on it.
    let stale_ok = cached.stale_ok(limits);
    let asked_by = if stale_ok { deadline.min(tokio::time::Instant::now() + LS_REMOTE_STALE_BUDGET) } else { deadline };
    let ls_remote = ["ls-remote", "--symref", "--", seed.url.as_str(), "HEAD"].map(std::ffi::OsStr::new);
    let probe_started = tokio::time::Instant::now();
    let ask = Ask { deadline: asked_by, cap: Some(LS_REMOTE_CAP), deadline_is_cap: asked_by < deadline };
    says.send_replace(Step::Doing("its check of HEAD"));
    let fail = match run_git(seed, limits, &cloned.dir, &ls_remote, "its check of HEAD", ask, retry, || {}).await {
        Ok(out) => {
            if parse_ls_remote(&String::from_utf8_lossy(&out)).as_ref() == Some(&cached.head) {
                if cached.bytes > limits.most_bytes {
                    return (Err(SharedFail::Raw(too_large(limits))), None);
                }
                match cache.serve(&cached, cloned).await {
                    Ok(()) => {
                        cache.touch();
                        return (Ok(()), Some(SlotOutcome::Verified { probe_started }));
                    }
                    // Gone or broken: dropped; either way cloned afresh.
                    Err(fail) => cache.evict_if(&fail),
                }
            }
            // Moved on, empty, or not whole: cloned again.
            says.send_replace(Step::Doing("its clone"));
            match clone_into_cache(seed, limits, cache, cloned, deadline, retry).await {
                Ok(outcome) => return (Ok(()), outcome),
                Err(CloneFail::Other(why)) => return (Err(SharedFail::Raw(why)), None),
                // The forge answered, and what is cached is not what it
                // has: a clone the hub had no time for is said, never the
                // old commit sent for it, here or to those that waited.
                Err(CloneFail::Git(fail)) if fail.timed_out => return (Err(fail.shared), None),
                Err(CloneFail::Git(fail)) => fail,
            }
        }
        Err(fail) => fail,
    };
    match fail.kind {
        GitFailKind::Local => (Err(fail.shared), None),
        GitFailKind::Refused => {
            // Refused: what was cached with this key is no longer sent.
            cache.evict();
            (Err(fail.shared), None)
        }
        GitFailKind::Transient => {
            // Only the forge's failure answers whoever waited however long,
            // or sends what is cached: the refresh's own deadline says
            // nothing of the forge.
            let found = fail.shareable.then_some(SlotOutcome::ForgeFailing);
            if stale_ok && fail.shareable {
                match cache.serve(&cached, cloned).await {
                    Ok(()) => {
                        said_stale(seed, &cached, &fail.why);
                        return (Ok(()), found);
                    }
                    Err(serving) => cache.evict_if(&serving),
                }
            }
            (Err(fail.shared), found)
        }
    }
}

/// Clones afresh and caches it where its `HEAD` is known: whether the cache
/// was made current (dropped where it has none).
async fn clone_into_cache(seed: &Seed, limits: &SeedLimits, cache: &CacheEntry, cloned: &Cloned, deadline: tokio::time::Instant, retry: Retry) -> Result<Option<SlotOutcome>, CloneFail> {
    let probe_started = tokio::time::Instant::now();
    match fresh_clone(seed, limits, cloned, deadline, retry).await? {
        Some(head) => {
            if let Err(why) = cache.publish(&cloned.packed, &head).await {
                eprintln!("pill-hub: a clone of {} was not cached: {why}", seed.url);
                cache.evict();
                return Ok(None);
            }
            Ok(Some(SlotOutcome::Verified { probe_started }))
        }
        None => {
            cache.evict();
            Ok(None)
        }
    }
}

/// Clones `seed` into `cloned`'s folder, shallow and bare, and packs it: its
/// tarball is kept, the clone it was made of is not. Its `HEAD` where it has one.
async fn fresh_clone(seed: &Seed, limits: &SeedLimits, cloned: &Cloned, deadline: tokio::time::Instant, retry: Retry) -> Result<Option<HeadRef>, CloneFail> {
    let bare = cloned.dir.join("repo.git");
    let mut args = ["clone", "--bare", "--depth=1", "--no-local", "--quiet", "--", seed.url.as_str()].map(std::ffi::OsStr::new).to_vec();
    args.push(bare.as_os_str());
    // A part-made clone is never built on.
    let clear = || {
        let _ = std::fs::remove_dir_all(&bare);
    };
    let ask = Ask { deadline, cap: None, deadline_is_cap: false };
    run_git(seed, limits, &cloned.dir, &args, "its clone", ask, retry, clear).await.map_err(CloneFail::Git)?;
    if size_of(&bare) > limits.most_bytes {
        return Err(too_large(limits).into());
    }
    let _ = std::fs::remove_file(&cloned.packed);
    let mut tar = tokio::process::Command::new("tar");
    tar.arg("-cf").arg(&cloned.packed).arg("-C").arg(&bare).arg(".").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let left = deadline.saturating_duration_since(tokio::time::Instant::now()).max(Duration::from_secs(1)).min(Duration::from_secs(120));
    let packed = run_within(tar, left, "packing its clone").await.map_err(String::from)?;
    if !packed.status.success() {
        return Err("its clone could not be packed".to_owned().into());
    }
    if std::fs::metadata(&cloned.packed).map(|m| m.len()).unwrap_or(u64::MAX) > limits.most_bytes {
        return Err(too_large(limits).into());
    }
    let head = read_bare_head(&bare);
    // Packed: not kept beside its tarball while that is sent.
    let _ = std::fs::remove_dir_all(&bare);
    Ok(head)
}

/// By when a Git call is to be done: `deadline`, each attempt by `cap`
/// too; `deadline_is_cap` where that deadline is a cap of its own, short
/// of the seeding's (so running into it is the forge's slowness).
#[derive(Clone, Copy)]
struct Ask {
    deadline: tokio::time::Instant,
    cap: Option<Duration>,
    deadline_is_cap: bool,
}

/// Runs Git on the hub for `seed` with `args`, in `dir` (its own, only the
/// hub's user's), by `ask`'s deadline (each attempt by its cap too): with no one's
/// settings, redirects off, and its key (if any) given through a one-shot
/// askpass for its own forge alone, its file there only while Git runs.
/// The forge failing for a while is tried again, waiting as `retry` says,
/// while there is time; `clear` runs before each attempt. Git's output, or
/// why it failed, its key hidden.
#[allow(clippy::too_many_arguments)]
async fn run_git(
    seed: &Seed,
    limits: &SeedLimits,
    dir: &Path,
    args: &[&std::ffi::OsStr],
    what: &str,
    ask: Ask,
    retry: Retry,
    clear: impl Fn(),
) -> Result<Vec<u8>, GitFail> {
    let Ask { deadline, cap, deadline_is_cap } = ask;
    let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
    let local = |why: String| {
        let why = redact_secret(&why, &hidden);
        GitFail { why: why.clone(), kind: GitFailKind::Local, shared: SharedFail::Raw(why), shareable: false, timed_out: false }
    };
    let origin = match &seed.token {
        Some(_) => Some(split_https(&seed.url).map(|(origin, _)| origin).ok_or_else(|| local("a repository is cloned over https:// alone".into()))?),
        None => None,
    };
    let askpass = dir.join("askpass");
    let key = dir.join("key");
    if origin.is_some() && !askpass.exists() {
        write_private(&askpass, ASKPASS, 0o700).map_err(local)?;
    }
    // Whether the forge (not this seeding's own deadline) failed it.
    let mut forge_failed = false;
    let mut attempt = 0;
    loop {
        attempt += 1;
        clear();
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            // Out of time is the forge being slow, never a refusal.
            let why = format!("{what} ran out of time (timed out)");
            return Err(GitFail { why: why.clone(), kind: GitFailKind::Transient, shared: SharedFail::Raw(why), shareable: forge_failed || deadline_is_cap, timed_out: true });
        }
        let mut git = tokio::process::Command::new(&limits.git);
        git.env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            // No one's own Git settings, credential helpers or stores.
            .env("HOME", dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["-c", "credential.helper=", "-c", "http.followRedirects=false"])
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if let (Some(token), Some(origin)) = (&seed.token, origin) {
            let _ = std::fs::remove_file(&key);
            write_private(&key, token, 0o600).map_err(local)?;
            git.env("GIT_ASKPASS", &askpass).env("PILL_GIT_KEY", &key).env("PILL_GIT_USER", &seed.user).env("PILL_GIT_ORIGIN", origin);
        }
        let capped = cap.is_some_and(|cap| cap <= left);
        let ran = run_within(git, cap.map_or(left, |cap| left.min(cap)), what).await;
        // The key goes as soon as Git is done with it.
        let _ = std::fs::remove_file(&key);
        let (shared, kind, timed_out) = match ran {
            Ok(out) if out.status.success() => return Ok(out.stdout),
            Ok(out) => {
                let said = redact_secret(String::from_utf8_lossy(&out.stderr).trim(), &hidden);
                let transient = is_transient_git_error(&said);
                forge_failed |= transient;
                (SharedFail::Git(said.chars().take(300).collect()), if transient { GitFailKind::Transient } else { GitFailKind::Refused }, false)
            }
            Err(RunFail::TimedOut(why)) => {
                // Slow past a cap of its own: the forge's; past this
                // seeding's deadline: its own.
                forge_failed |= capped || deadline_is_cap;
                (SharedFail::Raw(redact_secret(&why, &hidden)), GitFailKind::Transient, true)
            }
            Err(RunFail::Local(why)) => return Err(local(why)),
        };
        let fail = GitFail { why: said_for(seed, &shared), kind, shared, shareable: forge_failed, timed_out };
        if kind != GitFailKind::Transient || attempt >= MAX_GIT_ATTEMPTS {
            return Err(fail);
        }
        let wait = retry.backoffs.get(attempt - 1).copied().unwrap_or_default();
        let headroom = if wait.is_zero() { Duration::ZERO } else { MIN_RETRY_HEADROOM };
        if deadline.saturating_duration_since(tokio::time::Instant::now()) <= wait + headroom {
            return Err(fail);
        }
        tokio::time::sleep(wait).await;
    }
}

/// How many bytes a folder's files hold.
fn size_of(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => size_of(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Which side a seeding failed on: what decides whether another provider
/// is worth trying ([`crate::sandbox_links`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeedFailKind {
    /// The hub, the forge, a key or the project's settings: would fail at
    /// every provider alike.
    Hub,
    /// The sandbox (its workspace, what it was sent, its checkout) or the
    /// way to it: a fresh one elsewhere may do.
    Sandbox,
}

/// Why a sandbox could not be seeded with a repository it needs: which side
/// failed, and why (its key hidden, the repository named).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeedError {
    pub kind: SeedFailKind,
    pub why: String,
}

impl SeedError {
    pub fn hub(why: String) -> SeedError {
        SeedError { kind: SeedFailKind::Hub, why }
    }

    pub fn sandbox(why: String) -> SeedError {
        SeedError { kind: SeedFailKind::Sandbox, why }
    }
}

impl std::fmt::Display for SeedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

/// How sending a clone and checking it out is tried again in the sandbox:
/// one wait before each further attempt.
#[derive(Clone, Copy)]
pub struct SendRetry<'a> {
    /// Of the whole of it, sent afresh and checked out ([`seed_one`]).
    pub backoffs: &'a [Duration],
    /// Of one piece alone, in place ([`send_in_pieces`]), within each of
    /// those attempts.
    pub piece_backoffs: &'a [Duration],
}

impl SendRetry<'static> {
    pub const PROD: SendRetry<'static> = SendRetry { backoffs: &SEND_BACKOFFS, piece_backoffs: &PIECE_BACKOFFS };
}

/// The waits before a clone is sent again ([`SendRetry::PROD`]): three
/// attempts in all.
const SEND_BACKOFFS: [Duration; 2] = [Duration::from_millis(500), Duration::from_millis(1500)];

/// The waits before one piece of a clone is sent again
/// ([`SendRetry::PROD`]): four attempts in all.
const PIECE_BACKOFFS: [Duration; 3] = [Duration::from_millis(500), Duration::from_millis(1500), Duration::from_millis(3000)];

/// A seeding past its own deadline. "timed out" is what a sandbox start
/// that may pass is read by (`crate::runner`'s recovery).
const SEEDING_TIMED_OUT: &str = "seeding ran out of time (timed out)";

/// Sends a packed clone to the sandbox over `exec`'s stdin, as `name`: whole
/// where it is one piece ([`PIECE`]), else as `<name>.p000000` and on, a few
/// at once ([`SEND_CONCURRENCY`]), which [`CHECKOUT`] reads in order. Nothing
/// but the clone's own bytes is sent. A piece that fails is sent again in
/// place, after each of `piece_backoffs`. A clone the hub cannot read is the
/// hub's failure; anything else the sandbox's.
#[allow(clippy::too_many_arguments)]
async fn send(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, seed: &Seed, packed: &Path, name: &str, until: tokio::time::Instant, piece_backoffs: &[Duration]) -> Result<(), SeedError> {
    send_in_pieces(sandboxes, provider, sandbox, seed, packed, name, until, PIECE, piece_backoffs).await
}

/// Reads into `buf` until it is full or the file ends: how much was read.
async fn fill(file: &mut tokio::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    use tokio::io::AsyncReadExt;
    let mut filled = 0;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]).await? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

/// Why a clone could not be sent where the hub could not read it.
fn unread(e: std::io::Error) -> SeedError {
    SeedError::hub(format!("its clone could not be read: {e}"))
}

/// The piece of `packed` that begins at `from`, `len` bytes of it, read
/// again: as [`RECEIVE`] takes it.
async fn piece_again(packed: &Path, from: u64, len: usize) -> std::io::Result<Vec<u8>> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut file = tokio::fs::File::open(packed).await?;
    file.seek(std::io::SeekFrom::Start(from)).await?;
    let mut piece = vec![0u8; len];
    file.read_exact(&mut piece).await?;
    Ok(crate::pictures::base64_encode(&piece).into_bytes())
}

/// That a piece of a clone failed for good, for the others on their way.
#[derive(Default)]
struct Aborted {
    set: std::sync::atomic::AtomicBool,
    woken: tokio::sync::Notify,
}

impl Aborted {
    /// Says so, ending every wait ([`Aborted::sleep`]) at once.
    fn set(&self) {
        self.set.store(true, std::sync::atomic::Ordering::Relaxed);
        self.woken.notify_waiters();
    }

    fn is_set(&self) -> bool {
        self.set.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Waits `wait`, or until it is said: whether it was not.
    async fn sleep(&self, wait: Duration) -> bool {
        // Listening before it looks, so none said between is missed.
        let woken = self.woken.notified();
        if !self.is_set() {
            tokio::select! {
                _ = woken => {}
                _ = tokio::time::sleep(wait) => {}
            }
        }
        !self.is_set()
    }
}

/// [`send`], in pieces of `most` bytes. Each is read only once it may go,
/// and held once: one that fails is read again from `packed`, never kept
/// beside what is being sent, so no more than [`SEND_CONCURRENCY`] pieces
/// are in memory.
///
/// A piece that fails is sent again in place, as the same name with the
/// same bytes ([`RECEIVE`] writes over), after each of `piece_backoffs`
/// while `until` leaves room, and each time said (`seed` named, its key
/// hidden); those that landed are never sent again. One that cannot be read
/// again fails as it did in the sandbox: the clone was read once. Once one
/// fails for good no other is begun or tried again, and the calls on their
/// way are waited for (each by its own time), so nothing lands after what
/// was sent is removed.
#[allow(clippy::too_many_arguments)]
async fn send_in_pieces(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, seed: &Seed, packed: &Path, name: &str, until: tokio::time::Instant, most: usize, piece_backoffs: &[Duration]) -> Result<(), SeedError> {
    use futures_util::StreamExt;
    let mut file = tokio::fs::File::open(packed).await.map_err(unread)?;
    let whole = file.metadata().await.map_err(unread)?.len() <= most as u64;
    let mut piece = vec![0u8; most];
    let mut sending = futures_util::stream::FuturesUnordered::new();
    let mut n = 0usize;
    let mut done = false;
    let mut failed: Option<SeedError> = None;
    let aborted = std::sync::Arc::new(Aborted::default());
    loop {
        while !done && failed.is_none() && sending.len() < SEND_CONCURRENCY {
            let filled = match fill(&mut file, &mut piece).await {
                Ok(0) => {
                    done = true;
                    break;
                }
                Ok(filled) => filled,
                Err(e) => {
                    failed = Some(unread(e));
                    break;
                }
            };
            if until.saturating_duration_since(tokio::time::Instant::now()).is_zero() {
                failed = Some(SeedError::sandbox(SEEDING_TIMED_OUT.into()));
                break;
            }
            let text = crate::pictures::base64_encode(&piece[..filled]).into_bytes();
            let as_name = if whole { name.to_owned() } else { format!("{name}.p{n:06}") };
            let from = n as u64 * most as u64;
            n += 1;
            done = whole;
            let aborted = aborted.clone();
            sending.push(async move {
                let mut bytes = text;
                let mut tried = 0;
                loop {
                    let left = until.saturating_duration_since(tokio::time::Instant::now());
                    if left.is_zero() {
                        return Err(SeedError::sandbox(SEEDING_TIMED_OUT.into()));
                    }
                    let why = match sandboxes.exec_in(provider, sandbox, &["sh", "-c", RECEIVE, "pill", &as_name], Some(bytes), left.min(Duration::from_secs(115))).await {
                        Ok((Some(0), _, _)) => return Ok(()),
                        Ok((code, out, err)) => format!("its clone could not be sent: {}", exec_failed(code, &out, &err)),
                        Err(why) => why,
                    };
                    let left = until.saturating_duration_since(tokio::time::Instant::now());
                    if left.is_zero() {
                        return Err(SeedError::sandbox(SEEDING_TIMED_OUT.into()));
                    }
                    let Some(wait) = piece_backoffs.get(tried).copied().filter(|wait| left >= *wait + MIN_RETRY_HEADROOM) else { return Err(SeedError::sandbox(why)) };
                    tried += 1;
                    if !aborted.sleep(wait).await {
                        return Err(SeedError::sandbox(why));
                    }
                    bytes = match piece_again(packed, from, filled).await {
                        // Another failed for good while this was read.
                        Ok(_) if aborted.is_set() => return Err(SeedError::sandbox(why)),
                        Ok(again) => again,
                        Err(e) => {
                            eprintln!("pill-hub: {as_name} of {} could not be read again to send it: {e}", seed.url);
                            return Err(SeedError::sandbox(why));
                        }
                    };
                    let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
                    eprintln!("pill-hub: {as_name} of {} did not reach a thread's sandbox ({}); sending it again (attempt {} of {})", seed.url, redact_secret(&why, &hidden), tried + 1, piece_backoffs.len() + 1);
                }
            });
        }
        if failed.is_some() {
            aborted.set();
        }
        match sending.next().await {
            Some(Ok(())) => {}
            // The first failure is the one said; the others stop trying.
            Some(Err(fail)) => {
                aborted.set();
                failed.get_or_insert(fail);
            }
            None => return failed.map_or(Ok(()), Err),
        }
    }
}

/// Seeds a fresh sandbox: its workspace made, and each repository cloned
/// on the hub and checked out there, all within `limits`. The workspace's
/// whole path in the sandbox.
///
/// The repositories the thread's work needs ([`Seed::required`]) go first,
/// before any other takes a turn or the time: one that fails (after its
/// tries) ends the seeding at once with why, its key hidden and the
/// repository named, and no other is cloned for nothing. Then the others,
/// a few at once ([`SEED_CONCURRENCY`]): one of those that would fail
/// anywhere (the hub's or its forge's failure) or whose checkout is refused
/// for good is said, its key hidden, and left out; one the sandbox or the
/// way to it failed, or `limits.total` ran out on, ends the seeding with why
/// too, so a thread never starts without a repository that is there to be
/// had. A workspace that cannot be
/// made is the sandbox's failure.
pub async fn seed(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, workspace: &str, seeds: &[Seed], limits: &SeedLimits) -> Result<String, SeedError> {
    seed_with(sandboxes, provider, sandbox, workspace, seeds, limits, SendRetry::PROD).await
}

#[allow(clippy::too_many_arguments)]
async fn seed_with(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, workspace: &str, seeds: &[Seed], limits: &SeedLimits, retry: SendRetry<'_>) -> Result<String, SeedError> {
    let until = tokio::time::Instant::now() + limits.total;
    let (code, out, err) = sandboxes
        .exec_in(provider, sandbox, &["sh", "-c", PREPARE, "pill", workspace], None, Duration::from_secs(60))
        .await
        .map_err(|why| SeedError::sandbox(format!("its workspace could not be made: {why}")))?;
    let at = out.lines().rev().map(str::trim).find(|l| l.starts_with('/')).map(str::to_owned);
    let at = match (code, at) {
        (Some(0), Some(at)) => at,
        (Some(0), None) => {
            let said: String = redact_token(out.trim()).chars().take(300).collect();
            let said = if said.is_empty() { said } else { format!(" (stdout: {said})") };
            return Err(SeedError::sandbox(format!("its workspace could not be made: it printed no workspace path{said}")));
        }
        _ => return Err(SeedError::sandbox(format!("its workspace could not be made: {}", exec_failed(code, &out, &err)))),
    };
    use futures_util::StreamExt;
    // Each under its own name in the sandbox (its place in `seeds`), all by
    // the one deadline. The required ones first, a few at once.
    let (required, optional): (Vec<_>, Vec<_>) = seeds.iter().enumerate().partition(|(_, seed)| seed.required);
    let at_ref: &str = &at;
    let needed: Vec<_> = required
        .into_iter()
        .map(|(n, seed)| async move {
            seed_one(sandboxes, provider, sandbox, at_ref, seed, n, limits, until, retry).await.map_err(|fail| not_seeded(seed, &fail.error))
        })
        .collect();
    let needed: Vec<Result<(), SeedError>> = futures_util::stream::iter(needed).buffer_unordered(SEED_CONCURRENCY).collect().await;
    if let Some(Err(fail)) = needed.into_iter().find(Result::is_err) {
        return Err(fail);
    }
    let each: Vec<_> = optional.into_iter().map(|(n, seed)| seed_or_leave_out(sandboxes, provider, sandbox, &at, seed, n, limits, until, retry)).collect();
    let each: Vec<Result<(), SeedError>> = futures_util::stream::iter(each).buffer_unordered(SEED_CONCURRENCY).collect().await;
    if let Some(Err(fail)) = each.into_iter().find(Result::is_err) {
        return Err(fail);
    }
    Ok(at)
}

/// `fail` as the seeding says it: `seed` named, its key hidden.
fn not_seeded(seed: &Seed, fail: &SeedError) -> SeedError {
    let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
    SeedError { kind: fail.kind, why: format!("{} could not be seeded: {}", seed.url, redact_secret(&fail.why, &hidden)) }
}

/// Seeds one repository the thread does not need. One that would fail
/// anywhere ([`SeedFailKind::Hub`]), or whose checkout is refused for good,
/// is said, its key hidden, and left out; the sandbox or the way to it
/// failing is the seeding's failure. So is the hub's failure once `until`
/// has passed: the seeding ran out of time, which says nothing of the
/// repository (its clone past [`SeedLimits::clone`] with time left does).
#[allow(clippy::too_many_arguments)]
async fn seed_or_leave_out(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, at: &str, seed: &Seed, n: usize, limits: &SeedLimits, until: tokio::time::Instant, retry: SendRetry<'_>) -> Result<(), SeedError> {
    let Err(fail) = seed_one(sandboxes, provider, sandbox, at, seed, n, limits, until, retry).await else { return Ok(()) };
    if fail.error.kind == SeedFailKind::Hub && tokio::time::Instant::now() >= until {
        // Said as out of time whatever it was cut in: a start is tried
        // again for that.
        let why = if fail.error.why.contains("timed out") { fail.error.why } else { format!("{SEEDING_TIMED_OUT}: {}", fail.error.why) };
        return Err(not_seeded(seed, &SeedError::sandbox(why)));
    }
    if fail.error.kind == SeedFailKind::Sandbox && !fail.permanent_checkout {
        return Err(not_seeded(seed, &fail.error));
    }
    let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
    eprintln!("pill-hub: {} was left out of a thread's sandbox: {}", seed.url, redact_secret(&fail.error.why, &hidden));
    Ok(())
}

/// Why one repository was not seeded ([`seed_one`]).
struct SeedOneFail {
    error: SeedError,
    /// Its checkout was refused for good (the workspace not empty, or its
    /// folder there already): the same in this sandbox however often tried.
    permanent_checkout: bool,
}

impl From<SeedError> for SeedOneFail {
    fn from(error: SeedError) -> SeedOneFail {
        SeedOneFail { error, permanent_checkout: false }
    }
}

/// Clones one repository on the hub once, then sends it and checks it out
/// in the sandbox: that is tried again (sent afresh, under a new name,
/// what was half sent removed first) where the sandbox or the way to it
/// failed for a while (a piece only once its own tries in place are spent),
/// up to three attempts in all ([`SendRetry`]) within `until`. A checkout
/// refused for good (exit 3: the workspace not empty, or its folder there
/// already) is never tried again, and said to be so
/// ([`SeedOneFail::permanent_checkout`]); the plugin's own error with that
/// exit is no such refusal, nor is one once an earlier attempt got as far
/// as its checkout, which may have left what is in the way. The clone on
/// the hub is kept until its checkout is done.
#[allow(clippy::too_many_arguments)]
async fn seed_one(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, at: &str, seed: &Seed, n: usize, limits: &SeedLimits, until: tokio::time::Instant, retry: SendRetry<'_>) -> Result<(), SeedOneFail> {
    let left = until.saturating_duration_since(tokio::time::Instant::now());
    if left.is_zero() {
        return Err(SeedError::hub(SEEDING_TIMED_OUT.into()).into());
    }
    let cloned = clone_on_hub(seed, limits, left.min(limits.clone)).await.map_err(SeedError::hub)?;
    let (gname, gmail) = seed.identity.as_ref().map_or(("", ""), |who| (who.name.as_str(), who.email.as_str()));
    let mut attempt = 0;
    let mut reached_checkout = false;
    loop {
        let fail = match send_and_check_out(sandboxes, provider, sandbox, at, seed, n, &cloned, (gname, gmail), until, retry.piece_backoffs, &mut reached_checkout).await {
            Ok(()) => break,
            Err(Attempt::Final(fail)) => return Err(fail.into()),
            Err(Attempt::Refused(error)) => return Err(SeedOneFail { error, permanent_checkout: true }),
            Err(Attempt::Again(fail)) => fail,
        };
        let Some(wait) = retry.backoffs.get(attempt).copied() else { return Err(fail.into()) };
        attempt += 1;
        if until.saturating_duration_since(tokio::time::Instant::now()) < wait + MIN_RETRY_HEADROOM {
            return Err(fail.into());
        }
        let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
        eprintln!("pill-hub: {} could not be put in a thread's sandbox ({}); trying again", seed.url, redact_secret(&fail.why, &hidden));
        tokio::time::sleep(wait).await;
    }
    // Kept until here: what was sent is checked out.
    drop(cloned);
    Ok(())
}

/// One attempt's failure ([`seed_one`]): worth another, not, or its
/// checkout refused for good (never another either).
enum Attempt {
    Again(SeedError),
    Final(SeedError),
    Refused(SeedError),
}

/// Sends `cloned` to the sandbox under a name of its own and checks it out.
/// What was half sent is removed on a failure; a checkout that fails
/// leaves nothing of itself ([`CHECKOUT`]). `reached_checkout`: whether an
/// earlier attempt began its checkout, and then whether this one did.
#[allow(clippy::too_many_arguments)]
async fn send_and_check_out(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, at: &str, seed: &Seed, n: usize, cloned: &Cloned, (gname, gmail): (&str, &str), until: tokio::time::Instant, piece_backoffs: &[Duration], reached_checkout: &mut bool) -> Result<(), Attempt> {
    let name = format!("repo-{n}-{}.tar", crate::keys::random_hex(6).map_err(|why| Attempt::Final(SeedError::hub(why)))?);
    if let Err(fail) = send(sandboxes, provider, sandbox, seed, &cloned.packed, &name, until, piece_backoffs).await {
        // What came of it is not left in the sandbox.
        let _ = sandboxes.exec_in(provider, sandbox, &["sh", "-c", DISCARD, "pill", &name], None, Duration::from_secs(5)).await;
        return Err(match fail.kind {
            SeedFailKind::Sandbox if fail.why != SEEDING_TIMED_OUT => Attempt::Again(fail),
            _ => Attempt::Final(fail),
        });
    }
    let left = until.saturating_duration_since(tokio::time::Instant::now()).max(Duration::from_secs(5));
    let earlier = std::mem::replace(reached_checkout, true);
    let checked = sandboxes.exec_in(provider, sandbox, &["sh", "-c", CHECKOUT, "pill", at, &seed.dir, &seed.url, &name, gname, gmail], None, left.min(Duration::from_secs(115))).await;
    match checked {
        Ok((Some(0), _, _)) => Ok(()),
        Ok((code, out, err)) => {
            // Removed by the checkout itself; again, where it never ran.
            let _ = sandboxes.exec_in(provider, sandbox, &["sh", "-c", DISCARD, "pill", &name], None, Duration::from_secs(5)).await;
            // The plugin's own error (its exit may be 3 too) is never the
            // checkout's word.
            let plugins = plugin_error(&out).is_some();
            let both = format!("{} {}", redact_token(err.trim()), redact_token(out.trim()));
            let said = if plugins || both.trim().is_empty() { exec_failed(code, &out, &err) } else { both.trim().to_owned() };
            let why: String = format!("its checkout failed: {said}").chars().take(300).collect();
            // Refused for good: the workspace is not empty, or its folder is
            // there already, and by no earlier checkout of ours.
            Err(if code == Some(3) && !plugins && !earlier { Attempt::Refused(SeedError::sandbox(why)) } else { Attempt::Again(SeedError::sandbox(why)) })
        }
        Err(why) => {
            let _ = sandboxes.exec_in(provider, sandbox, &["sh", "-c", DISCARD, "pill", &name], None, Duration::from_secs(5)).await;
            Err(Attempt::Again(SeedError::sandbox(format!("its checkout could not be run: {why}"))))
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn account(forge: Forge, host: &str, base: Option<&str>, login: &str) -> GitAccount {
        GitAccount {
            id: pill_proto::IdGen::new().id(1),
            forge,
            host: host.into(),
            base_url: base.map(str::to_owned),
            login: login.into(),
            sign_in: GitSignIn::App { secret_ref: "k".into(), how: Default::default() },
            reach: Default::default(),
            state: Default::default(),
            reason: None,
            moved_onto: None,
            rev: pill_proto::Revision::ZERO,
            created_rev: pill_proto::Revision::ZERO,
        }
    }

    #[test]
    fn a_repository_is_cloned_from_its_plain_address() {
        let hub = account(Forge::Github, "github.com", None, "octo");
        assert_eq!(repo_url(&hub, "acme/site").unwrap(), "https://github.com/acme/site.git");
        assert_eq!(repo_url(&hub, "acme/site.git").unwrap(), "https://github.com/acme/site.git");
        let own = account(Forge::Other, "git.corp.invalid", Some("https://git.corp.invalid/scm/"), "me");
        assert_eq!(repo_url(&own, "team/app").unwrap(), "https://git.corp.invalid/scm/team/app.git");
        assert_eq!(repo_url(&hub, "https://github.com/acme/site").unwrap(), "https://github.com/acme/site.git");
        for bad in [
            "https://user:key@github.com/a/b",
            "https://user:pa/ss@github.com/acme/site",
            "https://github.com/acme/site@v1",
            "http://github.com/a/b",
            "ssh://git@github.com/a/b",
            "../x",
            "a//b",
            "a b/c",
            "",
            "https://forge.invalid/scm/../other/x.git",
            "https://forge.invalid/a/./b.git",
            "https://forge.invalid/a/b.git?ref=x",
            "https://forge.invalid/a/b.git#frag",
        ] {
            assert!(repo_url(&hub, bad).is_err(), "{bad}");
        }
        assert_eq!(user_of(&hub), "octo");
        assert_eq!(user_of(&account(Forge::Gitlab, "gitlab.com", None, "me")), "oauth2");
        assert_eq!(user_of(&account(Forge::Forgejo, "f.invalid", None, " ")), "x-access-token");
    }

    #[test]
    fn a_key_goes_only_with_an_address_on_its_own_forge() {
        let hub = account(Forge::Github, "github.com", None, "octo");
        for own in ["https://github.com/acme/site.git", "https://GitHub.com/acme/site.git", "https://github.com:443/acme/site.git", "HTTPS://github.com/a/b.git"] {
            assert!(same_origin(own, &hub), "{own}");
        }
        for foreign in [
            "https://evil.invalid/acme/site.git",
            "https://github.com.evil.invalid/a.git",
            "https://github.com:8443/a/b.git",
            "http://github.com/a/b.git",
            "https://octo@github.com/a/b.git",
            "https://github.com/acme/../evil/x.git",
            "https://github.com/a/./b.git",
            "https://github.com/a/b.git?x=1",
            "https://github.com/a/b.git#x",
        ] {
            assert!(!same_origin(foreign, &hub), "{foreign}");
        }
        let scm = account(Forge::Other, "forge.invalid", Some("https://forge.invalid/scm"), "me");
        assert!(same_origin("https://forge.invalid/scm/team/app.git", &scm));
        assert!(!same_origin("https://forge.invalid/scm-evil/team/app.git", &scm), "under its path, at a segment's edge");
        assert!(!same_origin("https://forge.invalid/other/app.git", &scm));
        assert!(!same_origin("https://forge.invalid/scm/../other/x.git", &scm), "no way out of its path");
        let port = account(Forge::Other, "forge.invalid", Some("https://forge.invalid:8443/"), "me");
        assert!(same_origin("https://forge.invalid:8443/a/b.git", &port) && !same_origin("https://forge.invalid/a/b.git", &port));
    }

    #[test]
    fn several_repositories_go_into_folders_named_for_them() {
        assert_eq!(dir_of("acme/site"), "site");
        assert_eq!(dir_of("https://x.invalid/a/My Repo.git"), "My-Repo");
        assert_eq!(dir_of("acme/..hidden"), "hidden");
        assert_eq!(dir_of("/"), "repo");
    }

    #[test]
    fn a_key_is_never_shown_nor_sent() {
        let seed = Seed {
            url: "https://x.invalid/a.git".into(),
            dir: ".".into(),
            user: "u".into(),
            token: Some("ghp_secretvalue".into()),
            cli_account: Some(account(Forge::Github, "x.invalid", None, "u")),
            profile_ask: None,
            token_note: None,
            no_ai_attribution: false,
            identity: None,
            required: false,
        };
        assert!(!format!("{seed:?}").contains("ghp_secretvalue"));
        assert!(format!("{seed:?}").contains("[redacted]"));
        assert_eq!(redact_secret("fatal: ghp_secretvalue at https://x/?_token=abc", &["ghp_secretvalue"]), "fatal: [redacted] at https://x/?_token=[redacted]");
        // What the sandbox runs names no key, no askpass and no store.
        for script in [PREPARE, RECEIVE, CHECKOUT] {
            for word in ["ASKPASS", "KEY", "credential", ".netrc", "git-credentials", "token"] {
                assert!(!script.contains(word), "{word}");
            }
        }
        assert!(ASKPASS.contains("PILL_GIT_ORIGIN"), "the askpass answers its own forge alone");
    }

    /// A record with its workspace, a paired node, a project and its
    /// repositories, each on a Git account that signs in with the node's
    /// CLI or a kept token; and the hub's keys, mirroring the node.
    /// Seeding a fresh sandbox of a provider: what most tests ask.
    fn in_sandbox() -> SeedFor {
        SeedFor::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() }
    }

    struct World {
        dir: std::path::PathBuf,
        store: SqliteStore,
        keys: std::sync::Arc<Keys>,
        member: pill_proto::MemberId,
        n: u32,
    }

    impl World {
        fn new(name: &str) -> World {
            let dir = scratch(name);
            let mut store = SqliteStore::open(dir.join("record.db")).unwrap();
            let member = store.init("A workspace", "The owner", 1_800_000_000_000).unwrap();
            let keys = std::sync::Arc::new(Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), crate::keys::Kek::random().unwrap()).unwrap());
            World { dir, store, keys, member, n: 0 }
        }

        fn run(&mut self, name: &str, args: serde_json::Value) -> String {
            use pill_record::RecordStore;
            self.n += 1;
            let command: pill_proto::Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            let actor = pill_proto::Actor::Member { member: self.member.clone() };
            let applied = self.store.apply(&pill_proto::Envelope::new(format!("c{}", self.n), actor, command), 1_800_000_000_000).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            match applied.output {
                pill_proto::Output::Created { row } => row.id,
                _ => String::new(),
            }
        }

        /// Rewrites a Git account's reach in the record as it is kept,
        /// past the reducer's own checks.
        fn drift_reach(&self, account: &str, reach: serde_json::Value) {
            let db = rusqlite::Connection::open(self.dir.join("record.db")).unwrap();
            db.busy_timeout(Duration::from_secs(10)).unwrap();
            let body: String = db.query_row("SELECT body FROM r_git_account WHERE id = ?1", [account], |row| row.get(0)).unwrap();
            let mut row: serde_json::Value = serde_json::from_str(&body).unwrap();
            row["reach"] = reach;
            db.execute("UPDATE r_git_account SET body = ?1 WHERE id = ?2", rusqlite::params![row.to_string(), account]).unwrap();
        }

        fn mirror(&self) {
            self.keys.mirror(&self.store.all::<pill_proto::Node>().unwrap(), &[]);
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A thread's handoff from where it runs: a read, or a push.
    fn from_thread(thread: &str, runtime: Option<pill_proto::EffectiveRuntime>, write: bool) -> SeedFor {
        SeedFor::Thread { thread: thread.parse().unwrap(), runtime, write }
    }

    /// A Forgejo profile kept on the hub (its Git settings' token), given
    /// to a new project by name with `grant` (a tier, a runtime scope), and
    /// the project's one repository linked to it: (project, its thread,
    /// the paired machine).
    fn berg_world(w: &mut World, grant: serde_json::Value) -> (ProjectId, String, String) {
        let node = w.run("node.pair", serde_json::json!({ "name": "the mac", "public_key": format!("sha256:{}", "1a".repeat(32)) }));
        w.mirror();
        w.keys.put_secret("git:berg", "fj_keptToken42", 1).unwrap();
        w.run("integration.connect", serde_json::json!({ "integration_id": "forgejo" }));
        let berg = w.run("integration.profile_add", serde_json::json!({
            "integration_id": "forgejo", "name": "Berg", "account_label": "ada", "capability_tier": "standard",
            "git": { "forge": "forgejo", "sign_in": { "kind": "app", "secret_ref": "git:berg" } }
        }));
        let project = w.run("project.create", serde_json::json!({ "name": "Notes" }));
        let mut access = serde_json::json!({ "place": { "kind": "project", "project": project }, "integration_id": "forgejo", "profiles": [{ "profile": berg, "max_capability_tier": grant["tier"] }] });
        if let Some(runtime) = grant.get("runtime") {
            access["runtime"] = serde_json::from_str(&runtime.to_string().replace("$NODE", &node)).unwrap();
        }
        w.run("integration.set_access", access);
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "ada/notes", "profile": berg }] }));
        let thread = w.run("thread.create", serde_json::json!({ "project": project, "title": "Push the notes" }));
        (project.parse().unwrap(), thread, node)
    }

    /// P1-2 (a): a profile given to a project on one machine alone is never
    /// cloned with its key into a cloud sandbox, nor read or pushed from
    /// one; from that machine it is.
    #[test]
    fn a_profile_scoped_to_a_machine_gives_no_key_to_a_sandbox() {
        let mut w = World::new("scoped");
        let (project, thread, node) = berg_world(&mut w, serde_json::json!({ "tier": "standard", "runtime": { "kind": "scoped", "nodes": { "kind": "specific", "nodes": ["$NODE"] }, "sandboxes": false } }));
        let sandbox = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        assert!(sandbox[0].token.is_none() && sandbox[0].token_note.as_deref().is_some_and(|n| n.contains("where this runs")), "{sandbox:?}");
        let mac = pill_proto::EffectiveRuntime::Node { node: node.parse().unwrap() };
        let on_mac = seeds_of(&w.store, &w.keys, &project, &from_thread(&thread, Some(mac.clone()), true)).unwrap();
        assert_eq!(on_mac[0].token.as_deref(), Some("fj_keptToken42"));
        let cloud = pill_proto::EffectiveRuntime::Sandbox { provider: "sbx_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
        for write in [false, true] {
            let seeds = seeds_of(&w.store, &w.keys, &project, &from_thread(&thread, Some(cloud.clone()), write)).unwrap();
            assert!(seeds[0].token.is_none(), "{seeds:?}");
        }
    }

    /// P1-2 (b): an Agent-Managed server is reached by no scope of
    /// everywhere: a thread there is given no profile's key.
    #[test]
    fn an_agent_managed_server_is_given_no_profiles_key_under_everywhere() {
        let mut w = World::new("managed");
        let (project, thread, node) = berg_world(&mut w, serde_json::json!({ "tier": "standard" }));
        let managed = pill_proto::EffectiveRuntime::AgentManaged { node: node.parse().unwrap() };
        for write in [false, true] {
            let seeds = seeds_of(&w.store, &w.keys, &project, &from_thread(&thread, Some(managed.clone()), write)).unwrap();
            assert!(seeds[0].token.is_none() && seeds[0].profile_ask.is_none(), "{seeds:?}");
        }
        let mac = pill_proto::EffectiveRuntime::Node { node: node.parse().unwrap() };
        assert!(seeds_of(&w.store, &w.keys, &project, &from_thread(&thread, Some(mac), true)).unwrap()[0].token.is_some());
    }

    /// P1-2 (c): a profile given read-only clones and fetches with its key,
    /// and never pushes: said so.
    #[test]
    fn a_read_only_profile_reads_and_never_pushes() {
        let mut w = World::new("readonly");
        let (project, thread, node) = berg_world(&mut w, serde_json::json!({ "tier": "read_only" }));
        assert_eq!(seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap()[0].token.as_deref(), Some("fj_keptToken42"));
        let mac = pill_proto::EffectiveRuntime::Node { node: node.parse().unwrap() };
        assert_eq!(seeds_of(&w.store, &w.keys, &project, &from_thread(&thread, Some(mac.clone()), false)).unwrap()[0].token.as_deref(), Some("fj_keptToken42"));
        let push = seeds_of(&w.store, &w.keys, &project, &from_thread(&thread, Some(mac), true)).unwrap();
        assert!(push[0].token.is_none() && push[0].token_note.as_deref().is_some_and(|n| n.contains("read-only")), "{push:?}");
    }

    /// P1-1: a Git account moved onto the member's own profile, where the
    /// profile is not given (its integration switched off), still reaches
    /// what its own reach covers: with the account's own key alone, never
    /// the profile's, and the profile's machine never asked.
    #[test]
    fn a_moved_account_the_profile_is_not_given_for_goes_with_its_own_key_alone() {
        let mut w = World::new("moved-own");
        let node = w.run("node.pair", serde_json::json!({ "name": "the mac", "public_key": format!("sha256:{}", "2b".repeat(32)) }));
        w.mirror();
        w.keys.put_secret("git:mine", "ghp_profilesOwn1", 1).unwrap();
        w.keys.put_secret("git:octo", "ghp_accountsOwn2", 1).unwrap();
        let connection = w.run("integration.connect", serde_json::json!({ "integration_id": "github", "default_node": node }));
        let personal = w.run("integration.profile_add", serde_json::json!({
            "integration_id": "github", "name": "Personal", "account_label": "octo", "capability_tier": "standard", "node": node,
            "git": { "forge": "github", "sign_in": { "kind": "app", "secret_ref": "git:mine" } }
        }));
        let account = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:octo" } }));
        let moved: IntegrationProfileRow = w.store.find(&personal).unwrap().unwrap();
        assert_eq!(moved.git_config.as_ref().and_then(|g| g.legacy_git_account.as_ref()).map(|a| a.as_str()), Some(account.as_str()), "moved onto the member's own");
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "octo/site", "git_account": account }] }));
        let project: ProjectId = project.parse().unwrap();
        // Given (bound by name): the profile's own key, and its machine asked.
        let given = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        assert!(given[0].profile_ask.is_some() && given[0].token.as_deref() == Some("ghp_profilesOwn1"), "{given:?}");
        // Switched off: the account's own key alone, nothing asked of the profile's machine.
        w.run("integration.update", serde_json::json!({ "connection": connection, "enabled": false }));
        let off = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        assert!(off[0].profile_ask.is_none() && off[0].cli_account.is_none(), "{off:?}");
        assert_eq!(off[0].token.as_deref(), Some("ghp_accountsOwn2"));
        assert_eq!(off[0].url, "https://github.com/octo/site.git");
    }

    /// P2-3 / M6: a moved account's profile the member took away from a
    /// project gives no key there, its own reach or not.
    #[test]
    fn a_moved_profile_taken_from_a_project_gives_no_key_there() {
        let mut w = World::new("declined");
        w.keys.put_secret("git:octo", "ghp_accountsOwn3", 1).unwrap();
        let account = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:octo" } }));
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "octo/site", "git_account": account }] }));
        let project_id: ProjectId = project.parse().unwrap();
        w.run("integration.set_access", serde_json::json!({ "place": { "kind": "project", "project": project }, "integration_id": "github", "profiles": [] }));
        let seeds = seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap();
        assert!(seeds[0].token.is_none() && seeds[0].token_note.as_deref().is_some_and(|n| n.ends_with("does not reach this project")), "{seeds:?}");
    }

    /// M6: where no machine can be asked, a profile's key its Git settings
    /// keep on the hub still goes, with no note.
    #[test]
    fn a_profiles_kept_key_goes_where_no_machine_can_be_asked() {
        let mut w = World::new("unasked");
        let node = w.run("node.pair", serde_json::json!({ "name": "the mac", "public_key": format!("sha256:{}", "3c".repeat(32)) }));
        w.mirror();
        w.keys.put_secret("git:mine", "ghp_keptOnHub4", 1).unwrap();
        w.run("integration.connect", serde_json::json!({ "integration_id": "github", "default_node": node }));
        let personal = w.run("integration.profile_add", serde_json::json!({
            "integration_id": "github", "name": "Personal", "account_label": "octo", "capability_tier": "standard",
            "git": { "forge": "github", "sign_in": { "kind": "app", "secret_ref": "git:mine" } }
        }));
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        w.run("integration.set_access", serde_json::json!({ "place": { "kind": "project", "project": project }, "integration_id": "github", "profiles": [{ "profile": personal, "max_capability_tier": "standard" }] }));
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "octo/site", "profile": personal }] }));
        let mut seeds = seeds_of(&w.store, &w.keys, &project.parse().unwrap(), &in_sandbox()).unwrap();
        assert!(seeds[0].profile_ask.is_some());
        cli_unasked(&mut seeds, "no machine can be asked here");
        assert!(seeds[0].profile_ask.is_none() && seeds[0].token.as_deref() == Some("ghp_keptOnHub4") && seeds[0].token_note.is_none(), "{seeds:?}");
    }

    /// Answers the first profile-token order the machine is sent with
    /// `result`: 1 if one came within 3 s, else 0.
    async fn answer_once(files: &crate::files::Files, node: &pill_proto::NodeId, sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>, result: pill_proto::integrations_exec::IntegrationResult) -> usize {
        use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp};
        use pill_proto::wire::{HubFrame, NodeFrame};
        let until = tokio::time::Instant::now() + Duration::from_secs(3);
        while tokio::time::Instant::now() < until {
            match sent.try_recv() {
                Ok(crate::outbox::Out::Frame(text)) => {
                    if let Ok(HubFrame::Integration(order)) = serde_json::from_str::<HubFrame>(&text) {
                        assert_eq!(order.op, IntegrationOp::ProfileGitToken { integration_id: "github".into(), profile: "personal".into(), host: Some("github.com".into()) });
                        files.answered(node, NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result }));
                        return 1;
                    }
                }
                _ => tokio::time::sleep(Duration::from_millis(5)).await,
            }
        }
        0
    }

    /// Integration orders the machine was sent and nobody answered.
    fn more_asks(sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>) -> usize {
        let mut n = 0;
        while let Ok(out) = sent.try_recv() {
            if let crate::outbox::Out::Frame(text) = out {
                n += usize::from(matches!(serde_json::from_str::<pill_proto::wire::HubFrame>(&text), Ok(pill_proto::wire::HubFrame::Integration(_))));
            }
        }
        n
    }

    /// M3 / M6: a profile's machine is asked for its own token once (and
    /// its answer taken); one that refuses leaves the reason; one from
    /// before is never sent the order; and a key kept on the hub already
    /// spares the machine the ask.
    #[tokio::test]
    async fn a_profiles_machine_is_asked_for_its_token_and_its_answer_taken() {
        use pill_proto::integrations_exec::{IntegrationResult, SecretString, INTEGRATION_EXEC_FEATURE, INTEGRATION_GIT_TOKEN_FEATURE};
        let mut w = World::new("ask");
        let node = w.run("node.pair", serde_json::json!({ "name": "the mac", "public_key": format!("sha256:{}", "4d".repeat(32)) }));
        w.mirror();
        w.run("integration.connect", serde_json::json!({ "integration_id": "github", "default_node": node }));
        let personal = w.run("integration.profile_add", serde_json::json!({ "integration_id": "github", "name": "Personal", "account_label": "octo", "capability_tier": "standard" }));
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        w.run("integration.set_access", serde_json::json!({ "place": { "kind": "project", "project": project }, "integration_id": "github", "profiles": [{ "profile": personal, "max_capability_tier": "standard" }] }));
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "octo/site", "profile": personal }, { "repo": "octo/api", "profile": personal }] }));
        let project: ProjectId = project.parse().unwrap();
        let node_id: pill_proto::NodeId = node.parse().unwrap();
        let outbox = crate::outbox::Outbox::default();
        let files = crate::files::Files::new(outbox.clone(), w.keys.clone());
        let shapes = crate::forges::load(None).unwrap();
        let setup = std::sync::Arc::new(crate::setup::Setup::with_forges(shapes.clone()));
        let forges = crate::git::Forges::new(files.clone(), setup, w.keys.clone(), shapes, Vec::new());
        let (line, mut sent) = outbox.line();
        outbox.put(&node_id, 1, line);
        // From before: never sent the order; said.
        files.note_features(&node_id, &[INTEGRATION_EXEC_FEATURE.to_owned()], false);
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(2)).await;
        assert!(seeds.iter().all(|s| s.token.is_none() && s.token_note.as_deref().is_some_and(|n| n.contains("from before"))), "{seeds:?}");
        assert!(sent.try_recv().is_err(), "nothing sent to a machine from before");

        // Its token, asked once for both repositories.
        files.note_features(&node_id, &[INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_GIT_TOKEN_FEATURE.to_owned()], false);
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        let ((), asked) = tokio::join!(resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(5)), answer_once(&files, &node_id, &mut sent, IntegrationResult::GitToken { token: SecretString::new("gho_fromTheMachine5") }));
        assert_eq!(asked + more_asks(&mut sent), 1, "one ask for both repositories");
        assert!(seeds.iter().all(|s| s.token.as_deref() == Some("gho_fromTheMachine5") && s.token_note.is_none()), "{seeds:?}");

        // Refused: the reason is said, its key never guessed.
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        let ((), asked) = tokio::join!(resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(5)), answer_once(&files, &node_id, &mut sent, IntegrationResult::Refused { reason: "gh in this profile gave no token for github.com".into() }));
        assert_eq!(asked + more_asks(&mut sent), 1);
        assert!(seeds.iter().all(|s| s.token.is_none() && s.token_note.as_deref().is_some_and(|n| n.contains("gave no token"))), "{seeds:?}");

        // A key its Git settings keep on the hub: the machine is not asked.
        w.keys.put_secret("git:mine", "ghp_keptOnHub6", 1).unwrap();
        w.run("integration.profile_update", serde_json::json!({ "profile": personal, "git": { "forge": "github", "sign_in": { "kind": "app", "secret_ref": "git:mine" } } }));
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(2)).await;
        assert!(sent.try_recv().is_err(), "nothing asked of the machine");
        assert!(seeds.iter().all(|s| s.token.as_deref() == Some("ghp_keptOnHub6")), "{seeds:?}");
    }

    /// A repository reached through a forge profile (GitHub, GitLab,
    /// Forgejo) is cloned at its profile's server with the key its Git
    /// settings keep on the hub, and its profile's machine is to be asked
    /// for its own token first; only where the project is given the
    /// profile, and only for an address on its forge.
    #[test]
    fn a_forge_profile_seeds_its_repositories_where_the_project_is_given_it() {
        let mut w = World::new("profile");
        let node = w.run("node.pair", serde_json::json!({ "name": "the laptop", "public_key": format!("sha256:{}", "ef".repeat(32)) }));
        w.mirror();
        w.keys.put_secret("git:berg", "fj_keptToken42", 1).unwrap();
        w.run("integration.connect", serde_json::json!({ "integration_id": "forgejo" }));
        w.run("integration.connect", serde_json::json!({ "integration_id": "github", "default_node": node }));
        let berg = w.run("integration.profile_add", serde_json::json!({
            "integration_id": "forgejo", "name": "Berg", "account_label": "ada", "capability_tier": "standard",
            "fields": { "server": "https://git.example.com" },
            "git": { "forge": "forgejo", "sign_in": { "kind": "app", "secret_ref": "git:berg" } }
        }));
        let hub = w.run("integration.profile_add", serde_json::json!({ "integration_id": "github", "name": "Personal", "account_label": "ada-gh", "capability_tier": "standard" }));
        let project = w.run("project.create", serde_json::json!({ "name": "Notes" }));
        let place = serde_json::json!({ "kind": "project", "project": project });
        for (integration, profile) in [("forgejo", &berg), ("github", &hub)] {
            w.run("integration.set_access", serde_json::json!({ "place": place, "integration_id": integration, "profiles": [{ "profile": profile, "max_capability_tier": "standard" }] }));
        }
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [
            { "repo": "ada/notes", "profile": berg },
            { "repo": "ada/site", "profile": hub },
            { "repo": "https://elsewhere.example.net/ada/notes", "profile": berg }
        ] }));
        let project_id: ProjectId = project.parse().unwrap();

        let seeds = seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap();
        assert_eq!(seeds.len(), 2, "an address off its forge is never cloned: {seeds:?}");
        assert_eq!((seeds[0].url.as_str(), seeds[0].user.as_str(), seeds[0].token.as_deref()), ("https://git.example.com/ada/notes.git", "ada", Some("fj_keptToken42")));
        assert!(seeds[0].profile_ask.is_none(), "kept on no machine: its Git settings' key alone");
        // GitHub: its connection's machine is asked for the profile's own token.
        assert_eq!(seeds[1].url, "https://github.com/ada/site.git");
        let ask = seeds[1].profile_ask.clone().expect("its machine is asked");
        assert_eq!((ask.integration_id.as_str(), ask.slug.as_str(), ask.node.as_str(), ask.host.as_str()), ("github", "personal", node.as_str(), "github.com"));
        assert!(seeds[1].token.is_none() && seeds[1].cli_account.is_none() && seeds[1].token_note.is_none());
        assert!(!format!("{seeds:?}").contains("fj_keptToken42"));

        // Where no machine can be asked, why is said.
        let mut unasked = seeds.clone();
        cli_unasked(&mut unasked, "no CLI can be asked here");
        assert_eq!(unasked[1].token_note.as_deref(), Some("no CLI can be asked here"));
        assert_eq!(unasked[0].token.as_deref(), Some("fj_keptToken42"));

        // Taken from the project: no key, no machine asked, and why.
        for integration in ["forgejo", "github"] {
            w.run("integration.set_access", serde_json::json!({ "place": place, "integration_id": integration, "profiles": [] }));
        }
        let seeds = seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap();
        for seed in &seeds {
            assert!(seed.token.is_none() && seed.profile_ask.is_none() && seed.cli_account.is_none(), "{seed:?}");
            assert!(seed.token_note.as_deref().is_some_and(|n| n.contains("is not given to this project")), "{seed:?}");
        }
    }

    /// A CLI account's seed asks its node only where it reaches the
    /// project; out of reach, nothing is asked and why is said. A kept
    /// token goes as before; one missing is said.
    #[test]
    fn a_cli_account_is_asked_only_where_it_reaches_the_project() {
        let mut w = World::new("reach");
        let node = w.run("node.pair", serde_json::json!({ "name": "the laptop", "public_key": format!("sha256:{}", "ab".repeat(32)) }));
        w.mirror();
        let cli = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "cli", "node": node, "program": "gh" } }));
        w.keys.put_secret("git:kept", "ghp_keptValue1", 1).unwrap();
        let app = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "app-user", "sign_in": { "kind": "app", "secret_ref": "git:kept" } }));
        let gone = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "lost", "sign_in": { "kind": "app", "secret_ref": "git:nothing-here" } }));
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        let repos = serde_json::json!([
            { "repo": "acme/site", "git_account": cli },
            { "repo": "acme/api", "git_account": cli },
            { "repo": "acme/docs", "git_account": app, "no_ai_attribution": true },
            { "repo": "acme/old", "git_account": gone }
        ]);
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": repos }));
        let project_id: ProjectId = project.parse().unwrap();

        let seeds = seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap();
        assert_eq!(seeds.len(), 4, "{seeds:?}");
        for seed in &seeds[..2] {
            assert_eq!(seed.cli_account.as_ref().map(|a| a.id.as_str().to_owned()), Some(cli.clone()), "{seed:?}");
            assert!(seed.token.is_none() && seed.token_note.is_none(), "{seed:?}");
        }
        assert_eq!((seeds[2].token.as_deref(), seeds[2].cli_account.is_none()), (Some("ghp_keptValue1"), true));
        // Each carries its repository's own `no_ai_attribution`.
        assert_eq!(seeds.iter().map(|seed| seed.no_ai_attribution).collect::<Vec<_>>(), vec![false, false, true, false]);
        // And its account's person's identity, at the forge's no-reply address.
        assert_eq!(seeds[2].identity, Some(GitIdentity { name: "app-user".into(), email: "app-user@users.noreply.github.com".into() }));
        assert_eq!(seeds[0].identity.as_ref().map(|who| who.name.as_str()), Some("octo"));
        assert!(seeds[3].token.is_none() && seeds[3].token_note.as_deref().is_some_and(|n| n.contains("no token is kept for Git account lost@github.com")), "{:?}", seeds[3]);
        assert!(!format!("{seeds:?}").contains("ghp_keptValue1"));

        // Out of the project's reach (a record the reducer would refuse to
        // narrow so, as one from before): no key, no node asked, and why.
        for account in [&cli, &app] {
            w.drift_reach(account, serde_json::json!({ "projects": { "kind": "none" }, "threads": { "kind": "none" } }));
        }
        let seeds = seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap();
        for seed in &seeds[..3] {
            assert!(seed.token.is_none() && seed.cli_account.is_none(), "{seed:?}");
            assert!(seed.token_note.as_deref().is_some_and(|n| n.ends_with("does not reach this project")), "{seed:?}");
        }
        assert_eq!(seeds[0].token_note.as_deref(), Some("Git account octo@github.com does not reach this project"));
    }

    /// A CLI's token is asked once per account however many repositories
    /// it has, never of a revoked node, and one not given (away, slow)
    /// leaves each of its seeds with none and a note of why.
    #[tokio::test]
    async fn a_cli_token_is_asked_once_per_account_and_a_failure_is_said() {
        let mut w = World::new("resolve");
        let node = w.run("node.pair", serde_json::json!({ "name": "the laptop", "public_key": format!("sha256:{}", "cd".repeat(32)) }));
        w.mirror();
        let cli = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "cli", "node": node, "program": "gh" } }));
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": cli }, { "repo": "acme/api", "git_account": cli }] }));
        let project: ProjectId = project.parse().unwrap();
        let outbox = crate::outbox::Outbox::default();
        let files = crate::files::Files::new(outbox.clone(), w.keys.clone());
        let shapes = crate::forges::load(None).unwrap();
        let setup = std::sync::Arc::new(crate::setup::Setup::with_forges(shapes.clone()));
        let forges = crate::git::Forges::new(files, setup, w.keys.clone(), shapes, Vec::new());

        // Away: said at once, as offline.
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(5)).await;
        for seed in &seeds {
            assert!(seed.token.is_none() && seed.cli_account.is_none(), "{seed:?}");
            assert_eq!(seed.token_note.as_deref(), Some("gh on the laptop is offline; connect the laptop or switch this Git account to an app/token sign-in"));
        }

        // Connected but silent: asked once for both, then timed out.
        let node_id: pill_proto::NodeId = node.parse().unwrap();
        let (line, mut sent) = outbox.line();
        outbox.put(&node_id, 1, line);
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_millis(200)).await;
        let mut asked = 0;
        while sent.try_recv().is_ok() {
            asked += 1;
        }
        assert_eq!(asked, 1, "one ask for both repositories");
        for seed in &seeds {
            assert_eq!(seed.token_note.as_deref(), Some("gh on the laptop timed out while retrieving a token"), "{seed:?}");
        }

        // No time left: never asked, and said.
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::ZERO).await;
        assert!(sent.try_recv().is_err(), "nothing sent with no time to wait");
        for seed in &seeds {
            assert!(seed.token.is_none() && seed.cli_account.is_none(), "{seed:?}");
            assert_eq!(seed.token_note.as_deref(), Some("there was no time left to ask the laptop for a token for github.com"));
        }

        // Revoked: never asked.
        let mut nodes = w.store.all::<pill_proto::Node>().unwrap();
        nodes.iter_mut().for_each(|n| n.revoked = true);
        w.keys.mirror(&nodes, &[]);
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(5)).await;
        assert!(sent.try_recv().is_err(), "nothing sent to a revoked node");
        assert!(seeds.iter().all(|s| s.token_note.as_deref().is_some_and(|n| n.starts_with("the laptop is revoked"))), "{seeds:?}");

        // Where no CLI can be asked: said, too.
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        cli_unasked(&mut seeds, "no CLI can be asked here");
        assert!(seeds.iter().all(|s| s.cli_account.is_none() && s.token_note.as_deref() == Some("no CLI can be asked here")));
    }

    /// A clone that fails with no key says why there was none, its key
    /// (if any) hidden; a key's file is made private from the start.
    #[tokio::test]
    async fn a_failed_clone_says_why_it_had_no_key() {
        let root = scratch("note");
        let git = root.join("git");
        exec_ready_script(&git, "#!/bin/sh\necho \"fatal: could not read Username for 'https://github.com': terminal prompts disabled\" >&2\nexit 128\n");
        let limits = SeedLimits { git: git.display().to_string(), work: Some(root.join("work")), ..SeedLimits::default() };
        let note = "gh on the laptop is offline; see https://x.invalid/?_token=leaky1";
        let seed = Seed { url: "https://github.com/acme/private.git".into(), dir: ".".into(), user: "octo".into(), token: None, cli_account: None, profile_ask: None, token_note: Some(note.into()), no_ai_attribution: false, identity: None, required: false };
        let why = clone_on_hub(&seed, &limits, Duration::from_secs(10)).await.err().unwrap();
        assert!(why.starts_with("its clone failed (gh on the laptop is offline; see https://x.invalid/?_token=[redacted]): fatal: could not read Username"), "{why}");
        assert!(!why.contains("leaky1"));
        // With no note, as before.
        let plain = Seed { token_note: None, ..seed };
        let why = clone_on_hub(&plain, &limits, Duration::from_secs(10)).await.err().unwrap();
        assert!(why.starts_with("its clone failed: fatal:"), "{why}");

        // A key's file: its mode from the start, and never over one there.
        let key = root.join("key");
        write_private(&key, "ghp_x", 0o600).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(write_private(&key, "ghp_y", 0o600).is_err(), "never written over");
        assert_eq!(std::fs::read_to_string(&key).unwrap(), "ghp_x");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Runs `git` (real) with no one's settings, in `dir`.
    fn git(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
        std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t.invalid", "-c", "init.defaultBranch=main", "-c", "protocol.file.allow=always"])
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap()
    }

    fn ok(out: std::process::Output) -> String {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// A shallow bare clone of `src`, packed as the hub packs one (gzipped,
    /// as it once was, where `name` is `.tgz`), put where the sandbox receives it under `home`.
    fn packed(root: &std::path::Path, src: &std::path::Path, home: &std::path::Path, name: &str) {
        let bare = root.join(format!("{name}.git"));
        ok(git(root, &["clone", "--bare", "--depth=1", "--no-local", "--quiet", &format!("file://{}", src.display()), bare.to_str().unwrap()]));
        let seed = home.join(".pill").join("seed");
        std::fs::create_dir_all(&seed).unwrap();
        let how = if name.ends_with(".tgz") { "-czf" } else { "-cf" };
        let out = std::process::Command::new("tar").arg(how).arg(seed.join(name)).arg("-C").arg(&bare).arg(".").output().unwrap();
        assert!(out.status.success());
    }

    /// Runs CHECKOUT as the sandbox does.
    fn checkout(home: &std::path::Path, w: &std::path::Path, dir: &str, name: &str) -> std::process::Output {
        std::process::Command::new("sh")
            .args(["-c", CHECKOUT, "pill", w.to_str().unwrap(), dir, "https://forge.invalid/acme/site.git", name])
            .env("HOME", home)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("PILL_SANDBOX_HOME")
            .output()
            .unwrap()
    }

    /// Runs CHECKOUT as the sandbox does, given a person's identity
    /// (`args`, `$5` and `$6`) and the user's own Git config (`global`).
    fn checkout_as(home: &std::path::Path, w: &std::path::Path, name: &str, args: &[&str], global: &std::path::Path) -> std::process::Output {
        std::process::Command::new("sh")
            .args(["-c", CHECKOUT, "pill", w.to_str().unwrap(), ".", "https://forge.invalid/acme/site.git", name])
            .args(args)
            .env("HOME", home)
            .env("GIT_CONFIG_GLOBAL", global)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("PILL_SANDBOX_HOME")
            .output()
            .unwrap()
    }

    #[test]
    fn a_persons_identity_is_never_an_ai_tools_and_only_plain() {
        let who = |forge, host: &str, login: &str| identity_of(&account(forge, host, None, login)).map(|who| format!("{} <{}>", who.name, who.email));
        assert_eq!(who(Forge::Github, "github.com", "octo").as_deref(), Some("octo <octo@users.noreply.github.com>"));
        assert_eq!(who(Forge::Github, " GitHub.Example.com ", " Abdullah1738 ").as_deref(), Some("Abdullah1738 <Abdullah1738@users.noreply.github.example.com>"));
        assert_eq!(who(Forge::Gitlab, "gitlab.com", "jo.doe_1").as_deref(), Some("jo.doe_1 <jo.doe_1@users.noreply.gitlab.com>"));
        // An AI tool's login is never taken as a person's.
        for login in ["claude", "copilot", "claude[bot]", "Claude Code"] {
            assert_eq!(who(Forge::Github, "github.com", login), None, "{login}");
        }
        // Nor a login or host that is not plainly one.
        for (host, login) in [("github.com", ""), ("github.com", "a b"), ("github.com", "x\"$(id)"), ("github.com", "o<c>"), ("localhost", "octo"), (".github.com", "octo"), ("git hub.com", "octo"), ("", "octo")] {
            assert_eq!(who(Forge::Github, host, login), None, "{host} {login}");
        }
    }

    #[test]
    fn a_fresh_checkout_with_no_identity_is_given_the_persons() {
        let root = scratch("identity");
        let src = root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        ok(git(&src, &["init", "-q"]));
        let commit_as = |author: &str, email: &str, n: usize| {
            std::fs::write(src.join("n"), n.to_string()).unwrap();
            ok(git(&src, &["add", "n"]));
            ok(git(&src, &["-c", &format!("user.name={author}"), "-c", &format!("user.email={email}"), "commit", "-q", "-m", "c"]));
        };
        let none = root.join("none.gitconfig");
        std::fs::write(&none, "").unwrap();
        let given = ["octo", "octo@users.noreply.github.com"];
        let lab = ["jo.doe_1", "jo.doe_1@users.noreply.gitlab.com"];
        // (HEAD's author, the identity given, the user's own config) ->
        // (name, email) set in the repository.
        type Case<'a> = (&'a str, &'a str, [&'a str; 2], &'a str, (&'a str, &'a str));
        let cases: [Case; 11] = [
            // HEAD is the same account's address in GitHub's `<id>+` form:
            // its email taken, as cased, but never its name, only the given.
            ("Octo Cat", "12951142+Octo@users.noreply.github.com", given, "", ("octo", "12951142+Octo@users.noreply.github.com")),
            // An AI tool's name on it is never taken (`branch_push` refuses it).
            ("Claude", "12951142+octo@users.noreply.github.com", given, "", ("octo", "12951142+octo@users.noreply.github.com")),
            // The plain no-reply address itself.
            ("Octo Cat", "octo@users.noreply.github.com", given, "", ("octo", "octo@users.noreply.github.com")),
            // Someone else's commit, or another login that ends in it: the given identity.
            ("Someone", "someone@example.com", given, "", ("octo", "octo@users.noreply.github.com")),
            ("Evil", "evil-octo@users.noreply.github.com", given, "", ("octo", "octo@users.noreply.github.com")),
            ("Evil", "1x+octo@users.noreply.github.com", given, "", ("octo", "octo@users.noreply.github.com")),
            // GitHub's legacy `<id>-` form names another account: not taken.
            ("Octo", "123-octo@users.noreply.github.com", given, "", ("octo", "octo@users.noreply.github.com")),
            // GitLab's no-reply form is `<id>-`: taken there, as is `<id>+`.
            ("Jo", "123-jo.doe_1@users.noreply.gitlab.com", lab, "", ("jo.doe_1", "123-jo.doe_1@users.noreply.gitlab.com")),
            ("Jo", "123+jo.doe_1@users.noreply.gitlab.com", lab, "", ("jo.doe_1", "123+jo.doe_1@users.noreply.gitlab.com")),
            ("Jo", "12x-jo.doe_1@users.noreply.gitlab.com", lab, "", ("jo.doe_1", "jo.doe_1@users.noreply.gitlab.com")),
            // A name the user set already is kept (not set in the repository); only the email is.
            ("Someone", "someone@example.com", given, "[user]\n\tname = Pat\n", ("", "octo@users.noreply.github.com")),
        ];
        for (n, (author, email, given, global, (name, mail))) in cases.into_iter().enumerate() {
            commit_as(author, email, n);
            let (home, w) = (root.join(format!("home{n}")), root.join(format!("w{n}")));
            std::fs::create_dir_all(&w).unwrap();
            let config = root.join(format!("g{n}.gitconfig"));
            std::fs::write(&config, global).unwrap();
            packed(&root, &src, &home, &format!("i{n}.tgz"));
            let ran = checkout_as(&home, &w, &format!("i{n}.tgz"), &given, &config);
            assert!(ran.status.success(), "{n}: {}", String::from_utf8_lossy(&ran.stderr));
            let local = |key: &str| String::from_utf8_lossy(&git(&w, &["config", "--local", "--get", key]).stdout).trim().to_owned();
            assert_eq!((local("user.name").as_str(), local("user.email").as_str()), (name, mail), "case {n}");
        }
        // No identity given, or one set already in full: nothing is set.
        let (home, w) = (root.join("home-none"), root.join("w-none"));
        std::fs::create_dir_all(&w).unwrap();
        packed(&root, &src, &home, "none.tgz");
        assert!(checkout_as(&home, &w, "none.tgz", &[], &none).status.success());
        assert!(!git(&w, &["config", "--local", "--get", "user.email"]).status.success());
        let full = root.join("full.gitconfig");
        std::fs::write(&full, "[user]\n\tname = Pat\n\temail = pat@example.com\n").unwrap();
        let (home, w) = (root.join("home-full"), root.join("w-full"));
        std::fs::create_dir_all(&w).unwrap();
        packed(&root, &src, &home, "full.tgz");
        assert!(checkout_as(&home, &w, "full.tgz", &given, &full).status.success());
        assert!(!git(&w, &["config", "--local", "--get", "user.name"]).status.success());
        assert!(!git(&w, &["config", "--local", "--get", "user.email"]).status.success());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `len` bytes no packing makes smaller, the same each time.
    fn noise(len: usize) -> Vec<u8> {
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let mut out = Vec::with_capacity(len + 8);
        while out.len() < len {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            out.extend_from_slice(&x.to_le_bytes());
        }
        out.truncate(len);
        out
    }

    pub(crate) fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-sandbox-git-{name}-{}", crate::keys::random_hex(6).unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Set in a stand-in's pre-flight run: it exits at once, before it
    /// writes anything down.
    const EXEC_PROBE: &str = "PILL_TEST_EXEC_PROBE";

    /// Writes the `#!/bin/sh` `script` to `path`, executable, with a guard
    /// right after its first line that a pre-flight run takes to exit at
    /// once (`$?` stays 0 on a real run), and runs it so until it can be
    /// run ([`exec_ready`]).
    pub(crate) fn exec_ready_script(path: &std::path::Path, script: &str) {
        let body = script.strip_prefix("#!/bin/sh\n").expect("a stand-in is a #!/bin/sh script");
        std::fs::write(path, format!("#!/bin/sh\n[ -z \"${EXEC_PROBE}\" ] || exit 0\n{body}")).unwrap();
        set_mode(path, 0o755).unwrap();
        exec_ready(path);
    }

    /// Runs `path` (with [`EXEC_PROBE`] set) until Linux lets it run, at
    /// most ten seconds: a file just written is busy (`ETXTBSY`) while a
    /// child forked meanwhile by another test's thread still holds the
    /// write descriptor it inherited, until that child execs. Once it runs,
    /// no descriptor that writes it is left anywhere, and none can be made
    /// again (wiki `engineering/test-fixture-exec-safety`).
    #[cfg(unix)]
    fn exec_ready(path: &std::path::Path) {
        let by = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let run = std::process::Command::new(path)
                .env(EXEC_PROBE, "1")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            match run {
                Err(err) if err.kind() == std::io::ErrorKind::ExecutableFileBusy || err.raw_os_error() == Some(libc::ETXTBSY) => {
                    assert!(std::time::Instant::now() < by, "{} stayed busy: {err}", path.display());
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(err) => panic!("{}: {err}", path.display()),
                Ok(status) => {
                    assert!(status.success(), "{}: pre-flight {status}", path.display());
                    return;
                }
            }
        }
    }

    #[cfg(not(unix))]
    fn exec_ready(_path: &std::path::Path) {}

    #[test]
    fn a_real_clone_goes_through_its_tarball_into_a_working_checkout() {
        let root = scratch("real");
        let (src, home, w) = (root.join("src"), root.join("home"), root.join("w"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&w).unwrap();
        ok(git(&src, &["init", "-q"]));
        std::fs::write(src.join("README.md"), "hello\n").unwrap();
        ok(git(&src, &["add", "README.md"]));
        ok(git(&src, &["commit", "-q", "-m", "first"]));
        packed(&root, &src, &home, "one.tgz");
        let ran = checkout(&home, &w, ".", "one.tgz");
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "cloned");
        assert_eq!(std::fs::read_to_string(w.join("README.md")).unwrap(), "hello\n");
        assert_eq!(ok(git(&w, &["config", "core.bare"])), "false");
        assert_eq!(ok(git(&w, &["remote", "get-url", "origin"])), "https://forge.invalid/acme/site.git");
        assert_eq!(ok(git(&w, &["config", "branch.main.remote"])), "origin");
        assert_eq!(ok(git(&w, &["config", "branch.main.merge"])), "refs/heads/main");
        ok(git(&w, &["rev-parse", "--verify", "refs/remotes/origin/main"]));
        let status = ok(git(&w, &["status", "--short", "--branch"]));
        assert!(status.starts_with("## main...origin/main"), "{status}");
        assert!(!home.join(".pill").join("seed").join("one.tgz").exists(), "what was received is gone");
        // Again: left as it is.
        packed(&root, &src, &home, "two.tgz");
        let again = checkout(&home, &w, ".", "two.tgz");
        assert_eq!(String::from_utf8_lossy(&again.stdout).trim(), "already");
        assert!(!home.join(".pill").join("seed").join("two.tgz").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A clone is checked out as it was received: a tarball or a gzipped
    /// one, whole or in pieces, read in order; and nothing received is left.
    /// Pieces with their first missing are never checked out.
    #[test]
    fn a_clone_received_gzipped_or_not_whole_or_in_pieces_is_checked_out() {
        let root = scratch("forms");
        let (src, home) = (root.join("src"), root.join("home"));
        std::fs::create_dir_all(&src).unwrap();
        ok(git(&src, &["init", "-q"]));
        std::fs::write(src.join("blob"), noise(40_000)).unwrap();
        ok(git(&src, &["add", "blob"]));
        ok(git(&src, &["commit", "-q", "-m", "first"]));
        let seed = home.join(".pill").join("seed");
        // Into pieces of 4,000 bytes: more than ten, so their order counts.
        let cut = |name: &str| {
            let bytes = std::fs::read(seed.join(name)).unwrap();
            for (n, piece) in bytes.chunks(4_000).enumerate() {
                std::fs::write(seed.join(format!("{name}.p{n:06}")), piece).unwrap();
            }
            std::fs::remove_file(seed.join(name)).unwrap();
            assert!(bytes.len() > 40_000, "{}", bytes.len());
        };
        for (name, pieces) in [("a.tar", false), ("b.tgz", false), ("c.tar", true), ("d.tgz", true)] {
            packed(&root, &src, &home, name);
            assert_eq!(std::fs::read(seed.join(name)).unwrap().starts_with(&[0x1f, 0x8b]), name.ends_with(".tgz"), "{name}");
            if pieces {
                cut(name);
            }
            let w = root.join(format!("w-{name}"));
            std::fs::create_dir_all(&w).unwrap();
            let ran = checkout(&home, &w, ".", name);
            assert!(ran.status.success(), "{name}: {}", String::from_utf8_lossy(&ran.stderr));
            assert_eq!(std::fs::read(w.join("blob")).unwrap(), noise(40_000), "{name}");
            assert!(ok(git(&w, &["status", "--short"])).is_empty(), "{name}");
            assert!(files_in(&seed).is_empty(), "{name}: {:?}", files_in(&seed));
        }

        for name in ["e.tar", "f.tar"] {
            packed(&root, &src, &home, name);
            cut(name);
            if name == "e.tar" {
                std::fs::remove_file(seed.join("e.tar.p000000")).unwrap();
            } else {
                std::fs::write(seed.join("f.tar.p000000"), b"not a tarball").unwrap();
            }
            let w = root.join(format!("w-{name}"));
            std::fs::create_dir_all(&w).unwrap();
            let ran = checkout(&home, &w, ".", name);
            assert!(!ran.status.success(), "{name}");
            assert_ne!(ran.status.code(), Some(3), "{name}: worth another try");
            assert!(!w.join(".git").exists() && files_in(&seed).is_empty(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_empty_repository_and_a_broken_one_leave_a_clean_workspace() {
        let root = scratch("empty");
        let (src, home, w) = (root.join("src"), root.join("home"), root.join("w"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&w).unwrap();
        ok(git(&src, &["init", "-q"]));
        // An empty repository is packed as its bare self (a shallow clone
        // of nothing is no clone).
        let bare = root.join("empty.git");
        ok(git(&root, &["init", "-q", "--bare", bare.to_str().unwrap()]));
        let seed = home.join(".pill").join("seed");
        std::fs::create_dir_all(&seed).unwrap();
        assert!(std::process::Command::new("tar").arg("-czf").arg(seed.join("e.tgz")).arg("-C").arg(&bare).arg(".").status().unwrap().success());
        let ran = checkout(&home, &w, "empty", "e.tgz");
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        assert_eq!(ok(git(&w.join("empty"), &["config", "core.bare"])), "false");

        // Not a tarball: nothing of it is left, in the workspace or as it
        // was received, whether into the workspace or a folder of its own.
        for (dir, gone) in [(".", w.join(".git")), ("broken", w.join("broken"))] {
            let fresh = root.join(format!("w-{dir}"));
            std::fs::create_dir_all(&fresh).unwrap();
            std::fs::write(seed.join("bad.tgz"), b"not a tarball").unwrap();
            let ran = checkout(&home, &fresh, dir, "bad.tgz");
            assert!(!ran.status.success());
            let gone = fresh.join(gone.strip_prefix(&w).unwrap());
            assert!(!gone.exists(), "{} was left", gone.display());
            assert!(!seed.join("bad.tgz").exists());
        }
        // Unpacked as the sandbox user's own, never as who packed it.
        assert!(CHECKOUT.contains("tar -xozf") && CHECKOUT.contains("tar -xof") && !CHECKOUT.contains("tar -xf") && CHECKOUT.contains("safe.directory=\"$dest\""));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_the_forge_failing_for_a_while_is_tried_again() {
        for transient in [
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 503",
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 502",
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 504",
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 500",
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 522",
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 429",
            "error: RPC failed; HTTP 503 curl 22 The requested URL returned error: 503",
            "error: RPC failed; curl 56 GnuTLS recv error (-54): Error in the pull function.",
            "fetch-pack: unexpected disconnect while reading sideband packet\nfatal: early EOF",
            "fatal: unable to access 'https://github.com/a/b.git/': Recv failure: Connection reset by peer",
            "fatal: unable to access 'https://github.com/a/b.git/': Failed to connect to github.com port 443: Connection timed out",
            "fatal: unable to access 'https://github.com/a/b.git/': Could not resolve host: github.com",
            "fatal: the remote end hung up unexpectedly\nfatal: could not read from remote repository.",
            "its clone took longer than 180 s (timed out)",
            // A repository named for what it is not.
            "fatal: unable to access 'https://github.com/acme/url-redirector.git/': The requested URL returned error: 503",
            "fatal: unable to access https://git.redirect.example/a/b.git: Failed to connect to git.redirect.example port 443",
            "fatal: unable to access 'https://github.com/a/b.git/': Couldn't connect to server",
            // `info/refs` failing, with no `curl NN`.
            "fatal: unable to access 'https://github.com/a/b.git/': Empty reply from server",
            "fatal: unable to access 'https://github.com/a/b.git/': GnuTLS recv error (-110): The TLS connection was non-properly terminated.",
            "fatal: unable to access 'https://github.com/a/b.git/': gnutls_handshake() failed: Error in the pull function.",
            "fatal: unable to access 'https://github.com/a/b.git/': OpenSSL SSL_read: error:0A000126:SSL routines::unexpected eof while reading, errno 0",
            "fatal: unable to access 'https://github.com/a/b.git/': OpenSSL SSL_connect: SSL_ERROR_SYSCALL in connection to github.com:443",
            "fatal: unable to access 'https://github.com/a/b.git/': TLS connect error: error:0A000126:SSL routines::unexpected eof while reading",
            "fatal: unable to access 'https://github.com/a/b.git/': SSL connection timeout",
            "fatal: unable to access 'https://github.com/a/b.git/': Send failure: Broken pipe",
            "fatal: unable to access 'https://github.com/a/b.git/': Error in the HTTP2 framing layer",
            "fatal: unable to access 'https://github.com/a/b.git/': transfer closed with outstanding read data remaining",
            "fatal: unable to access 'https://github.com/a/b.git/': Failure when receiving data from the peer",
            "fatal: unable to access 'https://github.com/a/b.git/': Server aborted the SSL handshake",
            "fatal: unable to access 'https://github.com/a/b.git/': Connection died, tried 5 times before giving up",
        ] {
            assert!(is_transient_git_error(transient), "{transient}");
        }
        for refused in [
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 401",
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 403",
            "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 404",
            "remote: Invalid username or token. Password authentication is not supported.\nfatal: Authentication failed for 'https://github.com/a/b.git/'",
            "remote: Repository not found.\nfatal: repository 'https://github.com/a/b.git/' not found",
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
            "fatal: not a git repository (or any of the parent directories): .git",
            "fatal: 'x' does not appear to be a git repository\nfatal: Could not read from remote repository.",
            "fatal: unable to update url base from redirection",
            "error: RPC failed; HTTP 403 curl 22 The requested URL returned error: 403",
            "fatal: could not read https://github.com/a/b.git as octo:",
            "its clone could not be run on the hub: No such file or directory",
            "",
            // A repository named for what it is not.
            "fatal: unable to access 'https://github.com/acme/503-demo.git/': The requested URL returned error: 404",
            "fatal: unable to access https://github.com/acme/timed-out-rpc-failed.git: something else",
            "fatal: repository 'https://github.com/acme/connection-reset.git/' not found",
            // A certificate that does not verify.
            "fatal: unable to access 'https://github.com/a/b.git/': SSL certificate problem: unable to get local issuer certificate",
            "fatal: unable to access 'https://github.com/a/b.git/': server certificate verification failed. CAfile: none CRLfile: none; certificate verify failed",
            "fatal: unable to access 'https://github.com/a/b.git/': SSL certificate problem: self-signed certificate in certificate chain",
            "fatal: unable to access 'https://github.com/a/b.git/': SSL certificate problem: self signed certificate",
            "fatal: unable to access 'https://github.com/a/b.git/': Error in the HTTP2 framing layer; SSL certificate problem: certificate has expired",
        ] {
            assert!(!is_transient_git_error(refused), "{refused}");
        }
    }

    #[test]
    fn seeding_has_room_for_many_repositories_a_few_at_once() {
        let limits = SeedLimits::default();
        assert_eq!((limits.total, limits.clone, limits.most_bytes), (Duration::from_secs(300), Duration::from_secs(180), 1 << 30));
        assert_eq!((SEED_CONCURRENCY, SEND_CONCURRENCY, MAX_GIT_ATTEMPTS), (4, 4, 3));
        assert_eq!(Retry::PROD.backoffs, &[Duration::from_secs(1), Duration::from_secs(3)]);
        assert_eq!((LS_REMOTE_CAP, LS_REMOTE_STALE_BUDGET), (Duration::from_secs(10), Duration::from_secs(20)));
        assert_eq!((VERIFIED_COALESCE_WINDOW, Retry::PROD.verified_window), (Duration::from_secs(2), Duration::from_secs(2)));
        // Only a copy found not whole (or gone) is dropped; one the hub
        // could not read is kept.
        assert_eq!(ServeFail::of(&std::io::Error::from(std::io::ErrorKind::NotFound)), ServeFail::Corrupt);
        for kind in [std::io::ErrorKind::PermissionDenied, std::io::ErrorKind::Interrupted, std::io::ErrorKind::Other] {
            assert_eq!(ServeFail::of(&std::io::Error::from(kind)), ServeFail::Local, "{kind:?}");
        }
        assert_eq!((CACHE_STALE_MAX.as_secs(), CACHE_MAX_AGE.as_secs(), CACHE_MAX_BYTES), (86_400, 604_800, 4 << 30));
        assert_eq!(cache_dir_for(Path::new("/data/seeding")), Some(PathBuf::from("/data/seeding-cache")));
        assert_eq!(cache_dir_for(Path::new("/")), None);
    }

    #[test]
    fn a_bare_repositorys_head_is_read_from_its_files_alone() {
        let root = scratch("head");
        let oid = "0123456789abcdef0123456789abcdef01234567";
        let bare = root.join("loose.git");
        std::fs::create_dir_all(bare.join("refs/heads")).unwrap();
        std::fs::write(bare.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        // The stand-in the hub's tests use: a branch named, none there.
        assert_eq!(read_bare_head(&bare), None);
        std::fs::write(bare.join("packed-refs"), format!("# pack-refs with: peeled\n{} refs/heads/other\n{oid} refs/heads/main\n^{}\n", "f".repeat(40), "e".repeat(40))).unwrap();
        assert_eq!(read_bare_head(&bare), Some(HeadRef { oid: oid.into(), symref: Some("refs/heads/main".into()) }));
        let loose = "a".repeat(40);
        std::fs::write(bare.join("refs/heads/main"), format!("{loose}\n")).unwrap();
        assert_eq!(read_bare_head(&bare).unwrap().oid, loose, "the loose ref first");
        std::fs::write(bare.join("HEAD"), format!("{}\n", "B".repeat(64))).unwrap();
        assert_eq!(read_bare_head(&bare), Some(HeadRef { oid: "b".repeat(64), symref: None }), "detached, SHA-256 too");
        for bad in ["ref: ../../etc/passwd", "ref: refs/../../x", "ref: /refs/heads/main", "ref: refs/heads/a\0b", "nonsense", ""] {
            std::fs::write(bare.join("HEAD"), bad).unwrap();
            assert_eq!(read_bare_head(&bare), None, "{bad:?}");
        }
        assert_eq!(read_bare_head(&root.join("nowhere")), None);

        assert_eq!(parse_ls_remote(&format!("ref: refs/heads/main\tHEAD\n{oid}\tHEAD\n")), Some(HeadRef { oid: oid.into(), symref: Some("refs/heads/main".into()) }));
        assert_eq!(parse_ls_remote(&format!("{oid}\tHEAD\n")), Some(HeadRef { oid: oid.into(), symref: None }));
        assert_eq!(parse_ls_remote(""), None, "an empty repository");
        assert_eq!(parse_ls_remote(&format!("{oid}\trefs/heads/main\n")), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_cached_clone_is_named_for_its_address_and_key_never_by_it() {
        let seed = |url: &str, user: &str, token: Option<&str>| Seed { url: url.into(), dir: ".".into(), user: user.into(), token: token.map(str::to_owned), cli_account: None, profile_ask: None, token_note: None, no_ai_attribution: false, identity: None, required: false };
        let url = "https://github.com/acme/site.git";
        let keys = [
            cache_key(&seed(url, "octo", None)),
            cache_key(&seed(url, "octo", Some("ghp_tokenAlpha123"))),
            cache_key(&seed(url, "octo", Some("ghp_tokenBravo456"))),
            cache_key(&seed(url, "mallory", Some("ghp_tokenAlpha123"))),
            cache_key(&seed("https://github.com/acme/api.git", "octo", Some("ghp_tokenAlpha123"))),
            // Fields never run into each other.
            cache_key(&seed(url, "octoghp_", Some("tokenAlpha123"))),
        ];
        for (i, key) in keys.iter().enumerate() {
            assert!(key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "{key}");
            assert!(!key.contains("ghp_") && !key.contains("tokenAlpha"));
            assert!(keys.iter().skip(i + 1).all(|other| other != key), "{i}");
        }
        assert_eq!(keys[0], cache_key(&seed(url, "anyone", None)), "anonymous: one entry");
        assert_eq!(keys[1], cache_key(&seed(url, "octo", Some("ghp_tokenAlpha123"))));
    }

    /// The hub's `git` in these tests: real Git, its `https://` address the
    /// source repository's, noting each call (`calls`) and whether a key's
    /// file was there for it (`keys`); failing as `<op>.mode` says, for the
    /// next `<op>.times` calls (every one, where not set); an `ls-remote`
    /// removes the file `ls-remote.rm` names first; each `<op>` then waits
    /// `<op>.sleep` seconds after reading the source, where set, and while
    /// `<op>.hold` is there.
    const FAKE_GIT: &str = r#"#!/bin/sh
ctl="$(dirname "$0")/ctl"
op=""
for a in "$@"; do case "$a" in clone|ls-remote) op="$a"; break ;; esac; done
echo "$op" >> "$ctl/calls"
if [ -n "${PILL_GIT_KEY:-}" ] && [ -f "$PILL_GIT_KEY" ]; then echo "$op" >> "$ctl/keys"; fi
# A prune while the forge is asked: the file named in `ls-remote.rm` goes.
if [ "$op" = ls-remote ] && [ -f "$ctl/ls-remote.rm" ]; then rm -f "$(cat "$ctl/ls-remote.rm")"; fi
mode="$(cat "$ctl/$op.mode" 2>/dev/null || true)"
left="$(cat "$ctl/$op.times" 2>/dev/null || echo 999)"
if [ -n "$mode" ] && [ "$left" -gt 0 ]; then
  echo $((left - 1)) > "$ctl/$op.times"
  case "$mode" in
    503) echo "fatal: unable to access 'https://forge.invalid/acme/site.git/': The requested URL returned error: 503" >&2 ;;
    401) echo "remote: Invalid username or token." >&2; echo "fatal: Authentication failed for 'https://forge.invalid/acme/site.git/'" >&2 ;;
    403) echo "fatal: unable to access 'https://forge.invalid/acme/site.git/': The requested URL returned error: 403" >&2 ;;
    user) echo "fatal: could not read Username for 'https://forge.invalid': terminal prompts disabled" >&2 ;;
  esac
  exit 128
fi
n=$#
for a in "$@"; do
  case "$a" in https://*) a="file://$(cat "$ctl/src")" ;; esac
  set -- "$@" "$a"
done
shift "$n"
git -c protocol.file.allow=always "$@"
rc=$?
# Slow after reading the forge: `<op>.sleep` seconds.
if [ -f "$ctl/$op.sleep" ]; then sleep "$(cat "$ctl/$op.sleep")"; fi
while [ -f "$ctl/$op.hold" ]; do sleep 0.05; done
exit $rc
"#;

    const FAST: Retry = Retry { backoffs: &[Duration::ZERO, Duration::ZERO], verified_window: VERIFIED_COALESCE_WINDOW };
    const URL: &str = "https://forge.invalid/acme/site.git";

    /// A source repository behind [`FAKE_GIT`], and where the hub clones.
    struct Remote {
        root: PathBuf,
        src: PathBuf,
        ctl: PathBuf,
        limits: SeedLimits,
        n: std::cell::Cell<u32>,
    }

    impl Remote {
        fn new(name: &str) -> Remote {
            let root = scratch(name);
            let (src, ctl) = (root.join("src"), root.join("ctl"));
            std::fs::create_dir_all(&src).unwrap();
            std::fs::create_dir_all(&ctl).unwrap();
            ok(git(&src, &["init", "-q"]));
            std::fs::write(ctl.join("src"), src.display().to_string()).unwrap();
            let program = root.join("git");
            exec_ready_script(&program, FAKE_GIT);
            let limits = SeedLimits { git: program.display().to_string(), work: Some(root.join("seeding")), ..SeedLimits::default() };
            let forge = Remote { root, src, ctl, limits, n: std::cell::Cell::new(0) };
            forge.commit("hello\n");
            forge
        }

        fn commit(&self, text: &str) {
            std::fs::write(self.src.join("README.md"), text).unwrap();
            ok(git(&self.src, &["add", "README.md"]));
            ok(git(&self.src, &["commit", "-q", "-m", text.trim()]));
        }

        fn head(&self) -> String {
            ok(git(&self.src, &["rev-parse", "HEAD"]))
        }

        fn fail(&self, op: &str, mode: &str, times: Option<u32>) {
            std::fs::write(self.ctl.join(format!("{op}.mode")), mode).unwrap();
            match times {
                Some(times) => std::fs::write(self.ctl.join(format!("{op}.times")), times.to_string()).unwrap(),
                None => {
                    let _ = std::fs::remove_file(self.ctl.join(format!("{op}.times")));
                }
            }
        }

        fn heal(&self) {
            for op in ["clone", "ls-remote"] {
                let _ = std::fs::remove_file(self.ctl.join(format!("{op}.mode")));
                let _ = std::fs::remove_file(self.ctl.join(format!("{op}.times")));
            }
        }

        /// Holds each `op` once it has read the source, till let go.
        fn hold(&self, op: &str) {
            std::fs::write(self.ctl.join(format!("{op}.hold")), "").unwrap();
        }

        fn let_go(&self, op: &str) {
            std::fs::remove_file(self.ctl.join(format!("{op}.hold"))).unwrap();
        }

        /// Each call to Git since the last asked.
        fn calls(&self) -> Vec<String> {
            let path = self.ctl.join("calls");
            let calls = std::fs::read_to_string(&path).unwrap_or_default().lines().map(str::to_owned).collect();
            let _ = std::fs::remove_file(&path);
            calls
        }

        fn work(&self) -> PathBuf {
            self.limits.work.clone().unwrap()
        }

        fn cache(&self) -> PathBuf {
            cache_dir_for(&self.work()).unwrap()
        }

        fn entry(&self, seed: &Seed) -> CacheEntry {
            CacheEntry { dir: self.cache(), key: cache_key(seed) }
        }

        async fn fetch(&self, seed: &Seed) -> Result<std::sync::Arc<Cloned>, String> {
            clone_on_hub_with(seed, &self.limits, Duration::from_secs(30), FAST).await
        }

        /// Checks out what was cloned as the sandbox does: its README, and
        /// its commit.
        fn unpack(&self, cloned: &Cloned) -> (String, String) {
            self.n.set(self.n.get() + 1);
            let name = format!("c{}.tar", self.n.get());
            let (home, w) = (self.root.join(format!("home-{name}")), self.root.join(format!("w-{name}")));
            std::fs::create_dir_all(home.join(".pill").join("seed")).unwrap();
            std::fs::create_dir_all(&w).unwrap();
            std::fs::copy(&cloned.packed, home.join(".pill").join("seed").join(&name)).unwrap();
            let ran = checkout(&home, &w, ".", &name);
            assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
            assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "cloned");
            let status = ok(git(&w, &["status", "--short", "--branch"]));
            assert!(status.starts_with("## main...origin/main"), "{status}");
            (std::fs::read_to_string(w.join("README.md")).unwrap(), ok(git(&w, &["rev-parse", "HEAD"])))
        }
    }

    impl Drop for Remote {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn seed_of(token: Option<&str>) -> Seed {
        Seed { url: URL.into(), dir: ".".into(), user: "octo".into(), token: token.map(str::to_owned), cli_account: None, profile_ask: None, token_note: None, no_ai_attribution: false, identity: None, required: false }
    }

    fn files_in(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(files_in(&path));
            } else {
                out.push(path);
            }
        }
        out
    }

    fn set_age(path: &Path, age: Duration) {
        std::fs::File::options().write(true).open(path).unwrap().set_modified(std::time::SystemTime::now() - age).unwrap();
    }

    /// A 5xx is tried again, up to three times, and only while there is
    /// time for the wait; a refusal is tried once.
    #[tokio::test]
    async fn the_forge_failing_for_a_while_is_tried_again_and_a_refusal_never_is() {
        let f = Remote::new("retry");
        let limits = SeedLimits { work: None, ..f.limits.clone() };
        let seed = seed_of(None);
        let run = |retry, within| clone_on_hub_with(&seed, &limits, within, retry);

        f.fail("clone", "503", Some(2));
        let cloned = run(FAST, Duration::from_secs(30)).await.unwrap();
        assert_eq!(f.calls(), ["clone"; 3], "the third attempt did it");
        assert_eq!(f.unpack(&cloned).0, "hello\n");
        drop(cloned);

        f.fail("clone", "503", None);
        let why = run(FAST, Duration::from_secs(30)).await.err().unwrap();
        assert!(why.starts_with("its clone failed: fatal: unable to access") && why.contains("503"), "{why}");
        assert_eq!(f.calls(), ["clone"; 3], "three attempts at most");

        for (mode, said) in [("401", "its clone failed: remote: Invalid username or token."), ("403", "its clone failed: fatal: unable"), ("user", "its clone failed: fatal: could not read Username")] {
            f.fail("clone", mode, None);
            let why = run(FAST, Duration::from_secs(30)).await.err().unwrap();
            assert!(why.starts_with(said), "{mode}: {why}");
            assert_eq!(f.calls(), ["clone"], "{mode}: never tried again");
        }

        // With no time for the wait and its headroom: once.
        f.fail("clone", "503", None);
        assert!(run(Retry::PROD, Duration::from_secs(2)).await.is_err());
        assert_eq!(f.calls(), ["clone"]);
        // With time, the production waits are kept.
        f.fail("clone", "503", Some(1));
        let before = tokio::time::Instant::now();
        assert!(run(Retry::PROD, Duration::from_secs(30)).await.is_ok());
        assert!(before.elapsed() >= Duration::from_secs(1));
        assert_eq!(f.calls(), ["clone"; 2]);
    }

    /// Cloned once, a repository is sent from the cache while its forge's
    /// `HEAD` is the same, and cloned again once it moves on; the folder
    /// clones are made in is left empty.
    #[tokio::test]
    async fn an_unchanged_repository_is_sent_from_the_cache_and_a_new_commit_is_cloned() {
        let f = Remote::new("cache");
        let seed = seed_of(None);
        let first = f.head();
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["clone"], "nothing cached: no ls-remote");
        assert_eq!(files_in(&cloned.dir), std::slice::from_ref(&cloned.packed), "the tarball alone, not the clone it was made of");
        let entry = f.entry(&seed);
        assert!(entry.tar().is_file() && entry.meta().is_file());
        let meta = std::fs::read_to_string(entry.meta()).unwrap();
        assert!(meta.starts_with(&format!("pill-seed-cache v2\noid {first}\nsymref refs/heads/main\nbytes {}\nsha256 ", std::fs::metadata(entry.tar()).unwrap().len())), "{meta}");
        assert_eq!(entry.load().unwrap().sha256, digest(entry.tar()).await.unwrap().1);
        assert_eq!(f.unpack(&cloned), ("hello\n".to_owned(), first.clone()));
        drop(cloned);
        assert!(files_in(&f.work()).is_empty() && std::fs::read_dir(f.work()).unwrap().next().is_none(), "nothing left where clones are made");

        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote"], "the same HEAD: from the cache");
        assert_eq!(f.unpack(&cloned), ("hello\n".to_owned(), first.clone()));
        drop(cloned);
        assert!(entry.tar().is_file(), "the cache keeps its own");
        assert!(std::fs::read_dir(f.work()).unwrap().next().is_none());

        f.commit("again\n");
        let second = f.head();
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote", "clone"], "moved on: cloned again");
        assert_eq!(f.unpack(&cloned), ("again\n".to_owned(), second.clone()));
        drop(cloned);
        assert!(std::fs::read_to_string(entry.meta()).unwrap().contains(&second));
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote"]);
        assert_eq!(f.unpack(&cloned), ("again\n".to_owned(), second));
    }

    /// Seedings of one repository at once ask its forge once: those that
    /// waited take what the first found. One after asks again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn seedings_of_one_repository_at_once_clone_it_once() {
        let f = Remote::new("once");
        let seed = seed_of(None);
        let all = futures_util::future::join_all((0..10).map(|_| f.fetch(&seed))).await;
        assert_eq!(f.calls(), ["clone"], "one clone, and no ls-remote for those that waited");
        let first = f.head();
        for cloned in all {
            assert_eq!(f.unpack(&cloned.unwrap()), ("hello\n".to_owned(), first.clone()));
        }
        // After them, a new commit is seen at once.
        f.commit("again\n");
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote", "clone"]);
        assert_eq!(f.unpack(&cloned).0, "again\n");
    }

    /// Seedings of one repository at once while its forge fails: the first
    /// asks (and tries again), those that waited take the cached copy it
    /// found it may send, all in time.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn seedings_at_once_while_the_forge_fails_ask_it_once_and_are_all_sent_the_cache() {
        let f = Remote::new("burst");
        let seed = seed_of(None);
        drop(f.fetch(&seed).await.unwrap());
        f.calls();
        f.fail("ls-remote", "503", None);
        let before = tokio::time::Instant::now();
        let all = futures_util::future::join_all((0..10).map(|_| clone_on_hub_with(&seed, &f.limits, Duration::from_secs(20), Retry::PROD))).await;
        for cloned in all {
            assert_eq!(f.unpack(&cloned.unwrap()).0, "hello\n");
        }
        let calls = f.calls();
        assert!(!calls.is_empty() && calls.len() <= 3 && calls.iter().all(|c| c == "ls-remote"), "{calls:?}");
        assert!(before.elapsed() < Duration::from_secs(15), "{:?}", before.elapsed());
        // One after asks again, and is refused at once.
        f.fail("ls-remote", "401", None);
        assert!(f.fetch(&seed).await.is_err());
        assert_eq!(f.calls(), ["ls-remote"]);
        assert!(!f.entry(&seed).meta().exists());
    }

    /// A prune while the forge is asked never takes the cached copy from a
    /// seeding sending it; one broken or gone is cloned afresh, never sent;
    /// and none is pruned while a seeding holds it.
    #[tokio::test]
    async fn a_cached_copy_pruned_or_broken_meanwhile_is_cloned_afresh_never_sent() {
        let f = Remote::new("pinned");
        let seed = seed_of(None);
        drop(f.fetch(&seed).await.unwrap());
        f.calls();
        let entry = f.entry(&seed);

        // Pruned while the forge is asked: sent from what the seeding holds.
        std::fs::write(f.ctl.join("ls-remote.rm"), entry.tar().display().to_string()).unwrap();
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote"]);
        assert_eq!(f.unpack(&cloned).0, "hello\n");
        drop(cloned);
        std::fs::remove_file(f.ctl.join("ls-remote.rm")).unwrap();
        // Its description alone is no entry: cloned again, and cached.
        assert!(entry.load().is_none());
        drop(f.fetch(&seed).await.unwrap());
        assert_eq!(f.calls(), ["clone"]);
        assert!(entry.load().is_some());

        // Broken in place (the same size): never sent; dropped, cloned.
        let bytes = std::fs::metadata(entry.tar()).unwrap().len() as usize;
        std::fs::write(entry.tar(), vec![b'x'; bytes]).unwrap();
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote", "clone"]);
        assert_eq!(f.unpack(&cloned).0, "hello\n");
        drop(cloned);
        assert!(entry.load().is_some_and(|c| c.bytes == std::fs::metadata(entry.tar()).unwrap().len()));

        // Cut short: no entry at all.
        let file = std::fs::File::options().write(true).open(entry.tar()).unwrap();
        file.set_len(bytes as u64 / 2).unwrap();
        drop(file);
        assert!(entry.load().is_none());
        drop(f.fetch(&seed).await.unwrap());
        assert_eq!(f.calls(), ["clone"]);

        // Broken, with the forge failing: never sent, and dropped.
        let bytes = std::fs::metadata(entry.tar()).unwrap().len() as usize;
        std::fs::write(entry.tar(), vec![b'y'; bytes]).unwrap();
        f.fail("ls-remote", "503", None);
        let why = f.fetch(&seed).await.err().unwrap();
        assert!(why.contains("503"), "{why}");
        assert!(!entry.meta().exists() && !entry.tar().exists());
        f.heal();

        // Held by a seeding: never pruned; let go, it may be.
        drop(f.fetch(&seed).await.unwrap());
        f.calls();
        let held = cache_slot(&entry.dir, &entry.key);
        prune_cache(&entry.dir, 0, None, false);
        prune_cache(&entry.dir, 0, None, true);
        assert!(entry.load().is_some(), "held: kept");
        drop(held);
        prune_cache(&entry.dir, 0, None, false);
        assert!(!entry.tar().exists(), "let go: pruned");
    }

    /// A seeding that runs out of its own time stops nothing: one that
    /// waited beside it, with time, is sent the clone it had begun.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_seeding_out_of_its_own_time_leaves_the_clone_to_those_that_waited() {
        let f = Remote::new("own-time");
        let seed = seed_of(None);
        std::fs::write(f.ctl.join("clone.sleep"), "2").unwrap();
        let (short, long) = tokio::join!(clone_on_hub_with(&seed, &f.limits, Duration::from_secs(1), FAST), clone_on_hub_with(&seed, &f.limits, Duration::from_secs(20), FAST));
        let why = short.err().unwrap();
        assert_eq!(why, "its clone was not done in the 1 s this seeding had left (timed out)", "what it had left, never said as a clone's limit");
        assert!(crate::runner::sandbox_says_transient(&why), "tried again");
        assert_eq!(f.unpack(&long.expect("the one with time is sent it")).0, "hello\n");
        assert_eq!(f.calls(), ["clone"], "never begun again");
        assert!(f.entry(&seed).load().is_some());
    }

    /// The livelock of 2026-12-24: the forge's `HEAD` moves on, and its clone
    /// takes longer than any of a queue of seedings has left. Each used to
    /// begin a clone, be cut, and hand the next still less time, so the cache
    /// was behind for good. One clone outlives them all, and is sent to every
    /// seeding still waiting.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_queue_of_seedings_short_of_time_shares_one_clone_that_outlives_them() {
        let f = Remote::new("convoy");
        let seed = seed_of(None);
        // However slow this machine: all came about when the clone began.
        let retry = Retry { verified_window: Duration::from_secs(600), ..FAST };
        drop(f.fetch(&seed).await.unwrap());
        f.commit("again\n");
        f.calls();
        f.hold("clone");
        for wave in 0..3 {
            let short = (0..8).map(|n| clone_on_hub_with(&seed, &f.limits, Duration::from_millis(100 + 40 * n), retry));
            for got in futures_util::future::join_all(short).await {
                let why = got.err().unwrap_or_else(|| panic!("wave {wave}: sent the commit before"));
                assert!(why.contains("timed out"), "{why}");
            }
        }
        let long = futures_util::future::join_all((0..25).map(|_| clone_on_hub_with(&seed, &f.limits, Duration::from_secs(60), retry)));
        let (long, ()) = tokio::join!(long, async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            f.let_go("clone");
        });
        let long: Vec<_> = long.into_iter().map(|got| got.expect("one with time is sent the clone")).collect();
        assert!(long.iter().all(|cloned| std::sync::Arc::ptr_eq(cloned, &long[0])), "one clone, shared");
        assert_eq!(f.unpack(&long[0]), ("again\n".to_owned(), f.head()));
        assert_eq!(f.calls(), ["ls-remote", "clone"], "asked and cloned once for all 49");
        drop(long);
        drop(f.fetch(&seed).await.unwrap());
        assert_eq!(f.calls(), ["ls-remote"], "the cache caught up");
    }

    /// A clone every seeding stopped waiting for is still cached, for the
    /// next; one that comes with no time left begins none.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_clone_no_seeding_waits_for_any_more_is_still_cached() {
        let f = Remote::new("abandoned");
        let seed = seed_of(None);
        drop(f.fetch(&seed).await.unwrap());
        f.commit("again\n");
        f.calls();
        assert!(clone_on_hub_with(&seed, &f.limits, Duration::ZERO, FAST).await.is_err());
        assert!(f.calls().is_empty(), "no time left: nothing begun");

        f.hold("clone");
        for _ in 0..4 {
            assert!(clone_on_hub_with(&seed, &f.limits, Duration::from_millis(100), FAST).await.is_err());
        }
        f.let_go("clone");
        let (entry, head) = (f.entry(&seed), f.head());
        let caught_up = async {
            while entry.load().is_none_or(|cached| cached.head.oid != head) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(30), caught_up).await.expect("cached with no one waiting");
        assert_eq!(f.calls(), ["ls-remote", "clone"]);
    }

    /// Seedings that came too long after the running refresh read the forge
    /// share the one after it: two for all, never one each.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn seedings_that_came_late_share_the_next_refresh() {
        let f = Remote::new("late");
        let seed = seed_of(None);
        let retry = Retry { verified_window: Duration::ZERO, ..FAST };
        f.hold("clone");
        let late = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            futures_util::future::join_all((0..20).map(|_| clone_on_hub_with(&seed, &f.limits, Duration::from_secs(60), retry))).await
        };
        let (first, late, ()) = tokio::join!(clone_on_hub_with(&seed, &f.limits, Duration::from_secs(60), retry), late, async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            f.let_go("clone");
        });
        assert!(first.is_ok() && late.iter().all(Result::is_ok));
        assert_eq!(f.calls(), ["clone", "ls-remote"]);
    }

    /// A refresh out of its own time ([`SeedLimits::clone`]) is said to those
    /// waiting, and the next seeding begins another.
    #[tokio::test]
    async fn a_refresh_out_of_its_own_time_is_said_and_the_next_begins_another() {
        let f = Remote::new("refresh-time");
        let seed = seed_of(None);
        let limits = SeedLimits { clone: Duration::from_secs(1), ..f.limits.clone() };
        f.hold("clone");
        let all = futures_util::future::join_all((0..3).map(|_| clone_on_hub_with(&seed, &limits, Duration::from_secs(60), FAST))).await;
        for got in all {
            let why = got.err().unwrap();
            assert!(why.starts_with("its clone took longer than") && why.ends_with("s (timed out)"), "{why}");
        }
        assert_eq!(f.calls(), ["clone"]);
        f.let_go("clone");
        assert_eq!(f.unpack(&f.fetch(&seed).await.unwrap()).0, "hello\n");
    }

    /// A refresh cut short (its task let go, as by a panic) leaves its
    /// repository free for the next.
    #[test]
    fn a_refresh_cut_short_never_blocks_the_next() {
        let f = Remote::new("cut-short");
        let seed = seed_of(None);
        let entry = f.entry(&seed);
        let slot = cache_slot(&entry.dir, &entry.key);
        let runtime = || tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        f.hold("clone");
        let first = runtime();
        assert!(first.block_on(clone_on_hub_with(&seed, &f.limits, Duration::from_millis(200), FAST)).is_err());
        assert!(slot.running().is_some(), "it goes on");
        drop(first);
        assert!(slot.running().is_none(), "let go");
        f.let_go("clone");
        assert!(runtime().block_on(f.fetch(&seed)).is_ok());
    }

    /// One that waited takes another's check only where it began about
    /// when this came: a commit made meanwhile is never missed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_seeding_that_waited_past_anothers_check_reads_the_forge_itself() {
        let f = Remote::new("fresh");
        let seed = seed_of(None);
        let first = f.head();
        let retry = Retry { backoffs: &[Duration::ZERO, Duration::ZERO], verified_window: Duration::from_millis(200) };
        std::fs::write(f.ctl.join("clone.sleep"), "1").unwrap();
        let later = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            f.commit("again\n");
            tokio::time::sleep(Duration::from_millis(200)).await;
            clone_on_hub_with(&seed, &f.limits, Duration::from_secs(30), retry).await
        };
        let (holder, waiter) = tokio::join!(clone_on_hub_with(&seed, &f.limits, Duration::from_secs(30), retry), later);
        assert_eq!(f.unpack(&holder.unwrap()), ("hello\n".to_owned(), first));
        assert_eq!(f.unpack(&waiter.unwrap()), ("again\n".to_owned(), f.head()), "the new commit, read by the one that waited");
        assert_eq!(f.calls(), ["clone", "ls-remote", "clone"]);
    }

    /// The forge's failure told one that waited is said with its own note,
    /// never another's (another project's account, perhaps).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_failure_told_one_that_waited_bears_its_own_note() {
        let f = Remote::new("notes");
        let ours = Seed { token_note: Some("gh on the laptop of project A is offline".into()), ..seed_of(None) };
        let theirs = Seed { token_note: Some("no token is kept for Git account b@forge".into()), ..seed_of(None) };
        f.fail("clone", "503", None);
        let (a, b) = tokio::join!(f.fetch(&ours), f.fetch(&theirs));
        let (a, b) = (a.err().unwrap(), b.err().unwrap());
        assert!(a.starts_with("its clone failed (gh on the laptop of project A is offline): fatal: unable to access") && a.contains("503"), "{a}");
        assert!(b.starts_with("its clone failed (no token is kept for Git account b@forge): fatal: unable to access") && b.contains("503"), "{b}");
        assert!(!b.contains("project A"), "{b}");
        assert_eq!(f.calls(), ["clone"; 3], "asked once: the one that waited took its answer");

        // A refusal too: once for both, each with its own note.
        f.fail("clone", "401", None);
        let (a, b) = tokio::join!(f.fetch(&ours), f.fetch(&theirs));
        let (a, b) = (a.err().unwrap(), b.err().unwrap());
        assert!(a.starts_with("its clone failed (gh on the laptop of project A is offline): remote: Invalid username"), "{a}");
        assert!(b.starts_with("its clone failed (no token is kept for Git account b@forge): remote: Invalid username"), "{b}");
        assert_eq!(f.calls(), ["clone"]);
    }

    /// The hub failing to run Git is neither a refusal nor the forge's
    /// failure: what is cached is neither dropped nor sent.
    #[tokio::test]
    async fn the_hub_failing_to_run_git_neither_drops_nor_sends_the_cache() {
        let f = Remote::new("local");
        let seed = seed_of(None);
        drop(f.fetch(&seed).await.unwrap());
        let broken = SeedLimits { git: f.root.join("no-such-git").display().to_string(), ..f.limits.clone() };
        let why = clone_on_hub_with(&seed, &broken, Duration::from_secs(10), FAST).await.err().unwrap();
        assert!(why.contains("could not be run on the hub"), "{why}");
        assert!(f.entry(&seed).load().is_some(), "kept");
        // With a key that may not be sent to its address: the same.
        let keyed = Seed { url: "file:///nowhere/site.git".into(), ..seed_of(Some("ghp_tokenAlpha123")) };
        let why = clone_on_hub_with(&keyed, &f.limits, Duration::from_secs(10), FAST).await.err().unwrap();
        assert!(why.contains("https:// alone"), "{why}");
        assert!(f.entry(&seed).load().is_some());
    }

    /// The forge failing for a while: what is cached is sent, for a day.
    #[tokio::test]
    async fn the_forge_failing_for_a_while_sends_what_is_cached_for_a_day() {
        let f = Remote::new("stale");
        let seed = seed_of(None);
        drop(f.fetch(&seed).await.unwrap());
        f.calls();

        f.fail("ls-remote", "503", None);
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote"; 3], "tried again, then the cache; never cloned");
        assert_eq!(f.unpack(&cloned).0, "hello\n");
        drop(cloned);

        // Moved on, and its clone failing for a while: the cache too.
        f.heal();
        f.commit("again\n");
        f.fail("clone", "503", None);
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote", "clone", "clone", "clone"]);
        assert_eq!(f.unpack(&cloned).0, "hello\n");
        drop(cloned);

        // Older than a day: never.
        f.heal();
        f.fail("ls-remote", "503", None);
        set_age(&f.entry(&seed).meta(), CACHE_STALE_MAX + Duration::from_secs(3600));
        let why = f.fetch(&seed).await.err().unwrap();
        assert!(why.starts_with("its clone failed: fatal: unable to access") && why.contains("503"), "{why}");
        assert!(std::fs::read_dir(f.work()).unwrap().next().is_none());
    }

    /// Cached as a plain tarball, described as v2. What an older hub cached
    /// (gzipped, v1) is never sent, whole as it is: cloned afresh, and gone
    /// once the hub starts.
    #[tokio::test]
    async fn an_older_hubs_gzipped_cache_is_never_sent_and_goes_as_the_hub_starts() {
        let f = Remote::new("legacy");
        let seed = seed_of(None);
        let entry = f.entry(&seed);
        drop(f.fetch(&seed).await.unwrap());
        assert_eq!(entry.tar().extension().unwrap(), "tar");
        assert!(!std::fs::read(entry.tar()).unwrap().starts_with(&[0x1f, 0x8b]), "not gzipped");
        assert!(std::fs::read_to_string(entry.meta()).unwrap().starts_with("pill-seed-cache v2\n"));
        f.calls();

        // As the older hub left it: its tarball gzipped, described as v1.
        let old = entry.dir.join(format!("{}.tgz", entry.key));
        let gzipped = std::process::Command::new("gzip").arg("-c").arg(entry.tar()).output().unwrap();
        assert!(gzipped.status.success());
        std::fs::write(&old, &gzipped.stdout).unwrap();
        std::fs::remove_file(entry.tar()).unwrap();
        let (bytes, sha256) = digest(old.clone()).await.unwrap();
        std::fs::write(entry.meta(), format!("pill-seed-cache v1\noid {}\nsymref refs/heads/main\nbytes {bytes}\nsha256 {sha256}\n", f.head())).unwrap();
        assert!(entry.load().is_none());
        f.fail("clone", "503", None);
        assert!(f.fetch(&seed).await.is_err(), "never sent, even with the forge failing");
        assert_eq!(f.calls(), ["clone"; 3], "as with nothing cached");
        f.heal();

        prune_cache(&entry.dir, CACHE_MAX_BYTES, None, true);
        assert!(files_in(&entry.dir).is_empty(), "{:?}", files_in(&entry.dir));
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.unpack(&cloned).0, "hello\n");
        assert!(entry.load().is_some());
    }

    /// The forge's `HEAD` moved on and the hub has no time to clone it: said
    /// so, never the old commit sent for it, whether the forge failed once
    /// before or not. What is cached is kept for a forge that fails.
    #[tokio::test]
    async fn a_clone_out_of_time_never_sends_the_commit_before() {
        let f = Remote::new("moved-timeout");
        let seed = seed_of(None);
        let first = f.head();
        drop(f.fetch(&seed).await.unwrap());
        f.commit("again\n");
        std::fs::write(f.ctl.join("clone.sleep"), "30").unwrap();
        let within = |secs| SeedLimits { clone: Duration::from_secs(secs), ..f.limits.clone() };
        for failed_first in [false, true] {
            f.calls();
            if failed_first {
                f.fail("clone", "503", Some(1));
            }
            let why = clone_on_hub_with(&seed, &within(3), Duration::from_secs(30), FAST).await.err().expect("never the commit before");
            assert!(why.starts_with("its clone took longer than"), "{why}");
            let calls = f.calls();
            assert_eq!(calls, if failed_first { vec!["ls-remote", "clone", "clone"] } else { vec!["ls-remote", "clone"] });
            assert_eq!(f.entry(&seed).load().unwrap().head.oid, first, "kept");
            f.heal();
        }

        // Its check of `HEAD` past the hub's own time says nothing of the
        // forge either.
        std::fs::write(f.ctl.join("ls-remote.sleep"), "30").unwrap();
        let why = clone_on_hub_with(&seed, &within(1), Duration::from_secs(30), FAST).await.err().expect("never the commit before");
        assert!(why.starts_with("its check of HEAD took longer than"), "{why}");
        std::fs::remove_file(f.ctl.join("ls-remote.sleep")).unwrap();

        // The forge failing the clone itself: what is cached, as before.
        f.fail("clone", "503", None);
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.unpack(&cloned), ("hello\n".to_owned(), first));
    }

    /// Nor is the commit before sent to those that stop waiting for the new:
    /// each fails, and one with time is sent the new.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn those_that_waited_on_a_clone_out_of_time_are_never_sent_the_commit_before() {
        let f = Remote::new("moved-waiters");
        let seed = seed_of(None);
        drop(f.fetch(&seed).await.unwrap());
        f.commit("again\n");
        f.calls();
        std::fs::write(f.ctl.join("clone.sleep"), "4").unwrap();
        let within = |ms| clone_on_hub_with(&seed, &f.limits, Duration::from_millis(ms), FAST);
        let (holder, same, little, long) = tokio::join!(within(3000), within(3005), within(3300), within(40_000));
        for (who, got) in [("the first", holder), ("one with the same time", same), ("one with a little more", little)] {
            let why = got.err().unwrap_or_else(|| panic!("{who} was sent the commit before"));
            assert!(why.contains("took longer than") || why.contains("timed out"), "{who}: {why}");
        }
        assert_eq!(f.unpack(&long.expect("the one with time is sent it")), ("again\n".to_owned(), f.head()));
        assert_eq!(f.calls(), ["ls-remote", "clone"], "the one clone, for all");

        // The forge failing the clone: all are sent what is cached, asked once.
        std::fs::remove_file(f.ctl.join("clone.sleep")).unwrap();
        f.commit("third\n");
        f.fail("clone", "503", None);
        f.calls();
        let all = futures_util::future::join_all((0..4).map(|_| f.fetch(&seed))).await;
        for cloned in all {
            assert_eq!(f.unpack(&cloned.unwrap()).0, "again\n");
        }
        assert_eq!(f.calls(), ["ls-remote", "clone", "clone", "clone"]);
    }

    /// A clone cached with one key is never sent for another or none, even
    /// with the forge failing; a refusal drops what was cached; no key is
    /// ever in a file the hub keeps, and what it keeps is its user's alone.
    #[tokio::test]
    async fn a_cached_clone_goes_only_with_its_own_key_and_a_refusal_drops_it() {
        let f = Remote::new("keys");
        let (alpha, bravo, none) = (seed_of(Some("ghp_tokenAlpha123")), seed_of(Some("ghp_tokenBravo456")), seed_of(None));
        drop(f.fetch(&alpha).await.unwrap());
        assert_eq!(f.calls(), ["clone"]);
        assert!(f.entry(&alpha).tar().is_file() && !f.entry(&bravo).meta().exists() && !f.entry(&none).meta().exists());

        f.fail("ls-remote", "503", None);
        f.fail("clone", "503", None);
        for other in [&none, &bravo] {
            let why = f.fetch(other).await.err().unwrap();
            assert!(why.contains("503"), "{why}");
            assert_eq!(f.calls(), ["clone"; 3], "nothing cached for it: cloned, and never sent another's");
        }
        let cloned = f.fetch(&alpha).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote"; 3], "its own: sent from the cache");
        drop(cloned);

        // Refused: never sent from the cache, and dropped from it.
        for (op, mode) in [("ls-remote", "401"), ("ls-remote", "403"), ("clone", "401"), ("clone", "403")] {
            f.heal();
            drop(f.fetch(&alpha).await.unwrap());
            assert!(f.entry(&alpha).tar().is_file());
            if op == "clone" {
                // Moved on, so it is cloned again.
                f.commit(&format!("{mode}\n"));
            }
            f.fail(op, mode, None);
            f.calls();
            let why = f.fetch(&alpha).await.err().unwrap();
            assert!(why.starts_with("its clone failed: "), "{op} {mode}: {why}");
            assert!(!why.contains("tokenAlpha"));
            assert!(!f.entry(&alpha).tar().exists() && !f.entry(&alpha).meta().exists(), "{op} {mode}: dropped from the cache");
            assert_eq!(f.calls().iter().filter(|c| *c == op).count(), 1, "{op} {mode}: never tried again");
        }

        // The key was there for each of Git's calls, and is nowhere now.
        assert!(std::fs::read_to_string(f.ctl.join("keys")).unwrap().lines().count() >= 4);
        f.heal();
        drop(f.fetch(&alpha).await.unwrap());
        drop(f.fetch(&bravo).await.unwrap());
        let kept: Vec<PathBuf> = files_in(&f.work()).into_iter().chain(files_in(&f.cache())).collect();
        assert!(kept.len() == 4, "{kept:?}");
        for path in &kept {
            let bytes = std::fs::read(path).unwrap();
            for key in ["ghp_tokenAlpha123", "ghp_tokenBravo456"] {
                assert!(!path.display().to_string().contains(key) && !String::from_utf8_lossy(&bytes).contains(key), "{}", path.display());
            }
        }
        // Nor in what a cached tarball holds, unpacked.
        let tars: Vec<&PathBuf> = kept.iter().filter(|p| p.extension().is_some_and(|e| e == "tar")).collect();
        assert_eq!(tars.len(), 2, "{kept:?}");
        for (n, tar) in tars.into_iter().enumerate() {
            let out = f.root.join(format!("unpacked-{n}"));
            std::fs::create_dir_all(&out).unwrap();
            assert!(std::process::Command::new("tar").arg("-xf").arg(tar).arg("-C").arg(&out).status().unwrap().success());
            let unpacked = files_in(&out);
            assert!(unpacked.iter().any(|p| p.ends_with("HEAD")), "{unpacked:?}");
            for path in unpacked {
                let bytes = std::fs::read(&path).unwrap();
                for key in ["ghp_tokenAlpha123", "ghp_tokenBravo456"] {
                    assert!(!String::from_utf8_lossy(&bytes).contains(key), "{}", path.display());
                }
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&f.cache()), 0o700);
            for path in &kept {
                assert_eq!(mode(path), 0o600, "{}", path.display());
            }
        }
    }

    /// The hub starting keeps only whole, recent entries of its cache, within
    /// its size; writing one keeps the cache within it too, the new one kept.
    #[test]
    fn the_cache_keeps_only_whole_recent_entries_within_its_size() {
        let root = scratch("sweep");
        let (work, cache) = (root.join("seeding"), root.join("seeding-cache"));
        std::fs::create_dir_all(work.join("pill-seed-abc")).unwrap();
        std::fs::write(work.join("pill-seed-abc").join("key"), "ghp_left").unwrap();
        std::fs::create_dir_all(cache.join("stray")).unwrap();
        let key = |c: char| c.to_string().repeat(64);
        let put = |k: &str, bytes: usize, age: Duration| {
            std::fs::write(cache.join(format!("{k}.tar")), vec![b'x'; bytes]).unwrap();
            std::fs::write(cache.join(format!("{k}.meta")), "pill-seed-cache v2\n").unwrap();
            set_age(&cache.join(format!("{k}.meta")), age);
        };
        put(&key('a'), 10, Duration::ZERO);
        put(&key('b'), 10, CACHE_MAX_AGE + Duration::from_secs(60));
        std::fs::write(cache.join(format!("{}.tar", key('9'))), "alone").unwrap();
        std::fs::write(cache.join(format!("{}.meta", key('d'))), "alone").unwrap();
        std::fs::write(cache.join(format!("{}.tar.tmp-123abc", key('a'))), "half").unwrap();
        std::fs::write(cache.join("junk"), "junk").unwrap();
        // An older hub's whole entry: gzipped, described as v1.
        std::fs::write(cache.join(format!("{}.tgz", key('b'))), "old").unwrap();
        std::fs::write(cache.join(format!("{}.tgz", key('c'))), "old").unwrap();
        std::fs::write(cache.join(format!("{}.meta", key('c'))), "pill-seed-cache v1\n").unwrap();
        sweep(&work);
        assert!(std::fs::read_dir(&work).unwrap().next().is_none(), "no clone nor key left");
        let mut left: Vec<String> = std::fs::read_dir(&cache).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, [format!("{}.meta", key('a')), format!("{}.tar", key('a'))]);

        // Within its size, the least recently current first, never the one
        // just written; a half-written file of another is left to it.
        put(&key('e'), 10, Duration::from_secs(7200));
        put(&key('f'), 10, Duration::from_secs(3600));
        std::fs::write(cache.join(format!("{}.tar.tmp-456def", key('f'))), "half").unwrap();
        prune_cache(&cache, 15, Some(&key('e')), false);
        for (k, kept) in [('a', false), ('e', true), ('f', false)] {
            assert_eq!(cache.join(format!("{}.tar", key(k))).exists(), kept, "{k}");
        }
        assert!(cache.join(format!("{}.tar.tmp-456def", key('f'))).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The thread's own repository ([`seeds_of_for`]): its claimed item's,
    /// by its path, its address or its name alone, else the project's
    /// first; required, and first. The others follow in the project's
    /// order, none required. [`seeds_of`] is as it was.
    #[test]
    fn a_threads_own_repository_is_required_and_goes_first() {
        let mut w = World::new("required");
        w.keys.put_secret("git:kept", "ghp_keptValue1", 1).unwrap();
        let app = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "app-user", "sign_in": { "kind": "app", "secret_ref": "git:kept" } }));
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        let repos = serde_json::json!([
            { "repo": "acme/site", "git_account": app },
            { "repo": "acme/api", "git_account": app },
            { "repo": "acme/docs", "git_account": app }
        ]);
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": repos }));
        let project_id: ProjectId = project.parse().unwrap();
        let dirs = |seeds: &[Seed]| seeds.iter().map(|seed| (seed.dir.clone(), seed.required)).collect::<Vec<_>>();

        let legacy = seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap();
        assert_eq!(dirs(&legacy), vec![("site".to_owned(), false), ("api".to_owned(), false), ("docs".to_owned(), false)], "as it was");
        let primary = seeds_of_for(&w.store, &w.keys, &project_id, &in_sandbox(), None).unwrap();
        assert_eq!(dirs(&primary), vec![("site".to_owned(), true), ("api".to_owned(), false), ("docs".to_owned(), false)], "the project's first");
        for named in ["acme/docs", "https://github.com/Acme/Docs.git", "docs", " acme/docs/ "] {
            let seeds = seeds_of_for(&w.store, &w.keys, &project_id, &in_sandbox(), Some(named)).unwrap();
            assert_eq!(dirs(&seeds), vec![("docs".to_owned(), true), ("site".to_owned(), false), ("api".to_owned(), false)], "{named}");
            assert_eq!(seeds[0].token.as_deref(), Some("ghp_keptValue1"));
        }
        for unknown in ["acme/elsewhere", "", "   "] {
            assert_eq!(dirs(&seeds_of_for(&w.store, &w.keys, &project_id, &in_sandbox(), Some(unknown)).unwrap())[0], ("site".to_owned(), true), "{unknown:?}");
        }
        assert!(format!("{:?}", primary[0]).contains("required: true"));
        assert!(!format!("{:?}", primary[0]).contains("ghp_keptValue1"), "never its key");

        // A project with no repository needs none.
        let bare = w.run("project.create", serde_json::json!({ "name": "Bare" }));
        assert!(seeds_of_for(&w.store, &w.keys, &bare.parse().unwrap(), &in_sandbox(), None).unwrap().is_empty());
    }

    #[test]
    fn a_repository_is_told_by_its_path_its_address_or_its_name() {
        assert!(repo_matches("pill-tech/pill", "pill-tech/pill"));
        assert!(repo_matches("pill-tech/pill", "https://github.com/pill-tech/pill.git"));
        assert!(repo_matches("https://github.com/pill-tech/pill", "Pill-Tech/Pill/"));
        assert!(repo_matches("pill-tech/pill", "pill"));
        assert!(!repo_matches("pill-tech/pill-link", "pill"));
        assert!(!repo_matches("pill-tech/pill", "pill-tech/pill-link"));
        assert!(!repo_matches("pill-tech/pill", ""));
    }

    /// A required repository that cannot be seeded (its address on another
    /// forge than its account's, its account gone) is an error naming it,
    /// never left out quietly; the same one, not required, is left out as
    /// before.
    #[test]
    fn a_required_repository_that_cannot_be_seeded_is_said_never_skipped() {
        let mut w = World::new("misconfigured");
        w.keys.put_secret("git:kept", "ghp_keptValue1", 1).unwrap();
        let app = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "app-user", "sign_in": { "kind": "app", "secret_ref": "git:kept" } }));
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        let repos = serde_json::json!([
            { "repo": "https://elsewhere.invalid/acme/site", "git_account": app },
            { "repo": "acme/api", "git_account": app }
        ]);
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": repos }));
        let project_id: ProjectId = project.parse().unwrap();

        let why = seeds_of_for(&w.store, &w.keys, &project_id, &in_sandbox(), None).unwrap_err();
        assert!(why.contains("https://elsewhere.invalid/acme/site") && why.contains("not on its forge"), "{why}");
        assert!(!why.contains("ghp_keptValue1"));
        assert_eq!(seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap().len(), 1, "left out where not required");
        let api = seeds_of_for(&w.store, &w.keys, &project_id, &in_sandbox(), Some("acme/api")).unwrap();
        assert_eq!(api.iter().map(|seed| (seed.dir.as_str(), seed.required)).collect::<Vec<_>>(), vec![("api", true)], "the other left out");

        // Its Git account gone from the record.
        let db = rusqlite::Connection::open(w.dir.join("record.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        db.execute("DELETE FROM r_git_account WHERE id = ?1", [&app]).unwrap();
        let why = seeds_of_for(&w.store, &w.keys, &project_id, &in_sandbox(), Some("acme/api")).unwrap_err();
        assert!(why.contains("acme/api") && why.contains("Git account is gone"), "{why}");
        assert!(seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap().is_empty());
    }

    /// A stand-in provider whose `exec` runs its command for real in a
    /// folder of the sandbox's own (`boxes/<id>`, its `home` the user's),
    /// noting each kind it ran (`execs`: `prepare`, `receive`, `checkout`
    /// or `other`); `<kind>.fails` beside it: the next that many of that
    /// kind fail before they run (exit 1), or, where `<kind>.exit` is there,
    /// end with that exit and only `<kind>.says` on stdout. Each `receive`'s
    /// name is noted too (`pieces`): one of the piece `receive.slow` names
    /// runs a second late (or `receive.slow.for` seconds); the first of the
    /// piece `receive.drop` names fails, and every one a line of
    /// `receive.bad` (a pattern) matches, saying `receive.error` on stdout
    /// where that is there.
    const SEEDING_PLUGIN: &str = r#"#!/bin/sh
here=$(dirname "$0"); c="$1"; shift
case "$c" in
exec) shift; id="$1"; shift
  box="$here/boxes/$id"; mkdir -p "$box/home"
  kind=other
  case "$*" in *"base64 -d"*) kind=receive ;; *"is there already"*) kind=checkout ;; *"pwd -P"*) kind=prepare ;; esac
  echo "$kind" >> "$here/execs"
  n="$here/$kind.fails"
  if [ -f "$n" ] && [ "$(cat "$n")" -gt 0 ]; then echo $(( $(cat "$n") - 1 )) > "$n"; cat > /dev/null; if [ -f "$here/$kind.exit" ]; then cat "$here/$kind.says"; exit "$(cat "$here/$kind.exit")"; fi; echo "the sandbox dropped it" >&2; exit 1; fi
  if [ "$kind" = receive ]; then
    for a in "$@"; do piece="$a"; done
    echo "$piece" >> "$here/pieces"
    drop() { cat > /dev/null; if [ -f "$here/receive.error" ]; then cat "$here/receive.error"; else echo "the sandbox dropped it" >&2; fi; exit 1; }
    if [ -f "$here/receive.slow" ]; then case "$piece" in *"$(cat "$here/receive.slow")") sleep "$(cat "$here/receive.slow.for" 2>/dev/null || echo 1)" ;; esac; fi
    # Read once: gone by then (dropped already), it names no piece.
    d="$(cat "$here/receive.drop" 2>/dev/null)"
    if [ -n "$d" ]; then case "$piece" in *"$d") rm -f "$here/receive.drop"; drop ;; esac; fi
    bad=0
    if [ -f "$here/receive.bad" ]; then while read -r p; do case "$piece" in $p) bad=1 ;; esac; done < "$here/receive.bad"; fi
    if [ "$bad" -eq 1 ]; then drop; fi
  fi
  cd "$box" && HOME="$box/home" "$@" ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;

    /// What a provider's plugin says where its machine was not reached.
    const UNREACHED: &str = r#"{"error":{"code":"unavailable","message":"home-sandboxd at 100.75.104.72:7420 did not accept a connection within 350 ms"}}"#;

    /// A provider whose plugin is `program`.
    pub(crate) fn mock_provider(program: &Path) -> SandboxProvider {
        SandboxProvider {
            reach: Default::default(),
            id: pill_proto::SandboxProviderId::parse("sbx_01JD0000000000000000000003").unwrap(),
            name: "Mock".into(),
            kind: pill_proto::SandboxKind::Custom,
            plugin: program.display().to_string(),
            credential: None,
            fields: pill_proto::SandboxFields::default(),
            count: None,
            checked_at: None,
            added_at: 0,
            use_for_heavy_jobs: true,
            package: None,
            setup_url: None,
            tier: None,
            capabilities: Default::default(),
            resources: Default::default(),
            sizing: Default::default(),
            default_image: None,
        }
    }

    struct Seeding {
        forge: Remote,
        here: PathBuf,
        sandboxes: Sandboxes,
        provider: SandboxProvider,
    }

    impl Seeding {
        fn new(name: &str) -> Seeding {
            let forge = Remote::new(name);
            let here = forge.root.join("plugin");
            std::fs::create_dir_all(&here).unwrap();
            let program = here.join("pill-sandbox-mock");
            exec_ready_script(&program, SEEDING_PLUGIN);
            let keys = std::sync::Arc::new(Keys::open(&forge.root.join("keys.db"), &forge.root.join("local.key")).unwrap());
            let provider = mock_provider(&program);
            Seeding { forge, here, sandboxes: Sandboxes::new(keys), provider }
        }

        fn fail(&self, kind: &str, times: u32) {
            std::fs::write(self.here.join(format!("{kind}.fails")), times.to_string()).unwrap();
        }

        /// The next `times` of `kind` end with `exit` and `says` on stdout,
        /// nothing on stderr.
        fn answer(&self, kind: &str, times: u32, exit: i32, says: &str) {
            std::fs::write(self.here.join(format!("{kind}.exit")), exit.to_string()).unwrap();
            std::fs::write(self.here.join(format!("{kind}.says")), says).unwrap();
            self.fail(kind, times);
        }

        fn execs(&self, kind: &str) -> usize {
            std::fs::read_to_string(self.here.join("execs")).unwrap_or_default().lines().filter(|line| *line == kind).count()
        }

        /// How often the sandbox was sent a piece whose name ends so.
        fn sent(&self, piece: &str) -> usize {
            std::fs::read_to_string(self.here.join("pieces")).unwrap_or_default().lines().filter(|line| line.ends_with(piece)).count()
        }

        /// A repository of five pieces of [`PIECE`], and its large file.
        fn large(&self) -> Vec<u8> {
            let blob = noise(PIECE * 4 + 12_345);
            std::fs::write(self.forge.src.join("blob"), &blob).unwrap();
            self.forge.commit("large\n");
            ok(git(&self.forge.src, &["add", "blob"]));
            ok(git(&self.forge.src, &["commit", "-q", "-m", "blob"]));
            blob
        }

        fn workspace(&self) -> PathBuf {
            self.forge.root.join("ws")
        }

        /// What the sandbox has received and not yet let go of: each file's
        /// name, in order.
        fn received(&self) -> Vec<String> {
            let seed = self.here.join("boxes").join("sb-1").join("home").join(".pill").join("seed");
            assert!(seed.is_dir(), "where the sandbox receives");
            let mut names: Vec<String> = files_in(&seed).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        }

        async fn seed(&self, seeds: &[Seed]) -> Result<String, SeedError> {
            self.seed_within(seeds, Duration::from_secs(60), self.forge.limits.clone).await
        }

        /// [`Seeding::seed`], with `total` for all of it and `clone` for
        /// each clone on the hub.
        async fn seed_within(&self, seeds: &[Seed], total: Duration, clone: Duration) -> Result<String, SeedError> {
            let fast = SendRetry { backoffs: &[Duration::ZERO; 2], piece_backoffs: &[Duration::ZERO; 3] };
            let limits = SeedLimits { total, clone, ..self.forge.limits.clone() };
            seed_with(&self.sandboxes, &self.provider, "sb-1", &self.workspace().display().to_string(), seeds, &limits, fast).await
        }
    }

    fn required(url: &str, dir: &str, token: Option<&str>) -> Seed {
        Seed { url: url.into(), dir: dir.into(), required: true, ..seed_of(token) }
    }

    /// The required repository is seeded first; another whose forge fails is
    /// left out and the seeding still succeeds. The required one failing on the
    /// hub (its clone) is the hub's failure, said with the repository named
    /// and its key hidden, and nothing else is cloned after it.
    #[tokio::test]
    async fn a_required_repository_failing_fails_the_seeding_and_another_never_does() {
        let s = Seeding::new("seed-required");
        let at = s.seed(&[Seed { url: "file:///nowhere/api.git".into(), dir: "api".into(), ..seed_of(None) }, required(URL, "site", Some("ghp_tokenSecret123"))]).await.unwrap();
        assert_eq!(std::fs::canonicalize(&at).unwrap(), std::fs::canonicalize(s.workspace()).unwrap());
        assert_eq!(std::fs::read_to_string(s.workspace().join("site").join("README.md")).unwrap(), "hello\n", "the required one is checked out");
        assert!(!s.workspace().join("api").exists(), "the other left out");

        let s = Seeding::new("seed-required-fails");
        let fail = s.seed(&[required("file:///nowhere/site.git", "site", Some("ghp_tokenSecret123")), Seed { dir: "api".into(), ..seed_of(None) }]).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Hub, "{fail:?}");
        assert!(fail.why.starts_with("file:///nowhere/site.git could not be seeded: "), "{}", fail.why);
        assert!(!fail.why.contains("ghp_tokenSecret123"));
        assert_eq!(s.execs("receive"), 0, "nothing sent after the required one failed");
        assert!(s.forge.calls().iter().filter(|call| *call == "clone").count() <= 1, "the other is never cloned for nothing");
    }

    /// What the sandbox drops on the way (a piece, a checkout) is sent and
    /// checked out again from the one clone the hub made, never cloned
    /// again; failing every attempt, it is the sandbox's failure.
    #[tokio::test]
    async fn a_send_or_checkout_the_sandbox_drops_is_tried_again_from_the_one_clone() {
        let s = Seeding::new("seed-again");
        s.fail("receive", 1);
        s.fail("checkout", 1);
        s.seed(&[required(URL, ".", None)]).await.unwrap();
        assert_eq!(std::fs::read_to_string(s.workspace().join("README.md")).unwrap(), "hello\n");
        assert_eq!((s.execs("receive"), s.execs("checkout")), (3, 2), "sent three times, checked out twice");
        assert_eq!(s.forge.calls().iter().filter(|call| *call == "clone").count(), 1, "cloned on the hub once");

        let s = Seeding::new("seed-never");
        s.fail("receive", 99);
        let fail = s.seed(&[required(URL, ".", None)]).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox, "{fail:?}");
        assert!(fail.why.contains("could not be sent") && fail.why.contains("the sandbox dropped it"), "{}", fail.why);
        assert_eq!((s.execs("receive"), s.execs("checkout")), (12, 0), "three attempts in all, its one piece four times in each");
    }

    /// A clone of many pieces goes a few at once, and is checked out whole
    /// though they land out of order; one dropped on the way is sent again
    /// alone, from the one clone. No piece is left.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_large_clone_goes_in_pieces_at_once_and_is_checked_out_whole() {
        for dropped in [None, Some("p000002")] {
            let s = Seeding::new("seed-large");
            let blob = s.large();
            std::fs::write(s.here.join("receive.slow"), "p000000").unwrap();
            if let Some(piece) = dropped {
                std::fs::write(s.here.join("receive.drop"), piece).unwrap();
            }
            s.seed(&[required(URL, ".", None)]).await.unwrap();
            assert!(std::fs::read(s.workspace().join("blob")).unwrap() == blob, "whole, in order");
            assert_eq!(ok(git(&s.workspace(), &["rev-parse", "HEAD"])), s.forge.head());
            let pieces = std::fs::metadata(s.forge.entry(&required(URL, ".", None)).tar()).unwrap().len().div_ceil(PIECE as u64) as usize;
            assert_eq!(pieces, 5);
            assert_eq!((s.execs("receive"), s.execs("checkout")), (if dropped.is_some() { 6 } else { 5 }, 1), "{dropped:?}");
            assert_eq!(s.sent(".p000002"), if dropped.is_some() { 2 } else { 1 }, "the one dropped alone is sent again");
            assert_eq!(s.received(), Vec::<String>::new(), "{dropped:?}");
            assert_eq!(s.forge.calls().iter().filter(|call| *call == "clone").count(), 1, "cloned on the hub once");
        }
    }

    /// Pieces go no more than [`SEND_CONCURRENCY`] at once; one that fails
    /// begins no other, and those on their way have landed by the time it is
    /// said, so [`DISCARD`] leaves nothing. A clone of one piece goes under
    /// its own name.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_piece_that_fails_begins_no_other_and_leaves_none_behind() {
        let s = Seeding::new("seed-pieces");
        let packed = s.forge.root.join("packed");
        let bytes = noise(200 * 100);
        std::fs::write(&packed, &bytes).unwrap();
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        let any = seed_of(None);
        let send = |name: &'static str, most| send_in_pieces(&s.sandboxes, &s.provider, "sb-1", &any, &packed, name, until, most, &[]);
        let (sandboxes, provider) = (&s.sandboxes, &s.provider);
        let discard = |name: &'static str| async move { sandboxes.exec_in(provider, "sb-1", &["sh", "-c", DISCARD, "pill", name], None, Duration::from_secs(5)).await.unwrap() };
        let seed = s.here.join("boxes").join("sb-1").join("home").join(".pill").join("seed");

        // Every one failing (no folder can be made to receive in): the
        // first few alone were begun.
        std::fs::create_dir_all(seed.parent().unwrap()).unwrap();
        std::fs::write(&seed, "in the way").unwrap();
        let fail = send("x.tar", 200).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox);
        assert!(fail.why.contains("could not be sent"), "{}", fail.why);
        assert_eq!(s.execs("receive"), SEND_CONCURRENCY);
        std::fs::remove_file(&seed).unwrap();

        // One failing while the first is slow on its way: that one landed.
        std::fs::write(s.here.join("receive.slow"), "p000000").unwrap();
        std::fs::write(s.here.join("receive.drop"), "p000003").unwrap();
        assert!(send("y.tar", 200).await.is_err());
        let landed = s.received();
        assert!(landed.contains(&"y.tar.p000000".to_owned()) && !landed.contains(&"y.tar.p000003".to_owned()), "{landed:?}");
        assert!(!landed.contains(&"y.tar.p000099".to_owned()), "not all were begun: {landed:?}");
        assert_eq!(discard("y.tar").await.0, Some(0));
        assert_eq!(s.received(), Vec::<String>::new());

        // Again, under a new name: every piece, each its own bytes.
        send("z.tar", 200).await.unwrap();
        let names: Vec<String> = (0..100).map(|n| format!("z.tar.p{n:06}")).collect();
        assert_eq!(s.received(), names, "a whole number of pieces has no empty last one");
        assert_eq!(names.iter().flat_map(|name| std::fs::read(seed.join(name)).unwrap()).collect::<Vec<u8>>(), bytes);
        discard("z.tar").await;

        // One piece: whole, as itself.
        send("one.tar", bytes.len()).await.unwrap();
        assert_eq!(s.received(), ["one.tar"]);
        assert_eq!(std::fs::read(seed.join("one.tar")).unwrap(), bytes);
        discard("one.tar").await;
        assert_eq!(s.received(), Vec::<String>::new());
    }

    /// A provider not reached for one piece: that piece alone is sent again,
    /// in place, and the clone checked out whole, nothing removed or sent
    /// twice for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_piece_the_provider_was_not_reached_for_is_sent_again_in_place() {
        let s = Seeding::new("seed-piece-again");
        let blob = s.large();
        std::fs::write(s.here.join("receive.error"), UNREACHED).unwrap();
        std::fs::write(s.here.join("receive.drop"), "p000003").unwrap();
        s.seed(&[required(URL, ".", None)]).await.unwrap();
        assert!(std::fs::read(s.workspace().join("blob")).unwrap() == blob, "whole, in order");
        let sent: Vec<usize> = (0..5).map(|n| s.sent(&format!(".p{n:06}"))).collect();
        assert_eq!(sent, [1, 1, 1, 2, 1]);
        assert_eq!((s.execs("receive"), s.execs("checkout"), s.execs("other")), (6, 1, 0), "nothing discarded");
        assert_eq!(s.received(), Vec::<String>::new());
    }

    /// A piece that fails every try ends the send: one on its way then lands
    /// but is not tried again, one waiting to be tried again stops waiting,
    /// and nothing is left once what was sent is removed.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_piece_that_fails_for_good_stops_the_others_trying() {
        let s = Seeding::new("seed-piece-never");
        let packed = s.forge.root.join("packed");
        std::fs::write(&packed, noise(200 * 5)).unwrap();
        std::fs::write(s.here.join("receive.error"), UNREACHED).unwrap();
        std::fs::write(s.here.join("receive.slow"), "p000001").unwrap();
        std::fs::write(s.here.join("receive.slow.for"), "2").unwrap();
        let any = seed_of(None);
        let (sandboxes, provider, packed, any) = (&s.sandboxes, &s.provider, &packed, &any);
        let send = |name: &'static str, within: Duration, waits: &'static [Duration]| async move { send_in_pieces(sandboxes, provider, "sb-1", any, packed, name, tokio::time::Instant::now() + within, 200, waits).await };
        let discarded = |name: &'static str| async move {
            assert_eq!(sandboxes.exec_in(provider, "sb-1", &["sh", "-c", DISCARD, "pill", name], None, Duration::from_secs(5)).await.unwrap().0, Some(0));
        };

        // The first fails twice while the second, slow, is on its way: that
        // one had landed by the time it was said.
        std::fs::write(s.here.join("receive.bad"), "*.p000000\n").unwrap();
        let fail = send("x.tar", Duration::from_secs(60), &[Duration::ZERO]).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox);
        assert!(fail.why.contains("did not accept a connection within 350 ms"), "{}", fail.why);
        assert_eq!((s.sent("x.tar.p000000"), s.sent("x.tar.p000001")), (2, 1));
        assert!(s.received().contains(&"x.tar.p000001".to_owned()), "{:?}", s.received());
        discarded("x.tar").await;
        assert_eq!(s.received(), Vec::<String>::new());

        // So does the second, which then fails too: never tried again.
        std::fs::write(s.here.join("receive.bad"), "*.p000000\n*.p000001\n").unwrap();
        send("y.tar", Duration::from_secs(60), &[Duration::ZERO]).await.unwrap_err();
        assert_eq!((s.sent("y.tar.p000000"), s.sent("y.tar.p000001")), (2, 1));

        // The first waits to be tried again; the second, failing two
        // seconds later, has no time left to wait so, and ends the first's wait.
        const LONG: &[Duration] = &[Duration::from_secs(12)];
        let began = std::time::Instant::now();
        send("z.tar", Duration::from_secs(15), LONG).await.unwrap_err();
        assert!(began.elapsed() < Duration::from_secs(10), "waited on: {:?}", began.elapsed());
        assert_eq!((s.sent("z.tar.p000000"), s.sent("z.tar.p000001")), (1, 1));
        discarded("y.tar").await;
        discarded("z.tar").await;
        assert_eq!(s.received(), Vec::<String>::new());
    }

    /// Another repository, cloned well, that the way to the sandbox fails is
    /// never left out: the seeding fails, as the sandbox's, with the
    /// repository named and its key hidden, in words a start is tried again
    /// for.
    #[tokio::test]
    async fn another_repository_the_sandbox_fails_is_never_left_out() {
        let s = Seeding::new("seed-other-dropped");
        let key = "aKeyOfNoKnownShape42";
        std::fs::write(s.here.join("receive.error"), UNREACHED.replace("did not", &format!("({key}) did not"))).unwrap();
        std::fs::write(s.here.join("receive.bad"), "repo-1-*\n").unwrap();
        let other = "https://forge.invalid/acme/snapshots.git";
        let fail = s.seed(&[required(URL, "site", None), Seed { url: other.into(), dir: "snapshots".into(), ..seed_of(Some(key)) }]).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox, "{fail:?}");
        assert!(fail.why.starts_with(&format!("{other} could not be seeded: ")), "{}", fail.why);
        assert!(fail.why.contains("([redacted]) did not accept a connection within 350 ms") && !fail.why.contains(key), "{}", fail.why);
        assert!(crate::runner::sandbox_says_transient(&fail.why.to_lowercase()), "read as one that may pass: {}", fail.why);
        assert!(s.workspace().join("site").join("README.md").is_file(), "the required one went first");
        assert_eq!((s.execs("receive"), s.execs("checkout")), (13, 1), "the required one once, the other every try");
        assert_eq!(s.received(), Vec::<String>::new());

        // Its checkout failing, with no refusal, is no other.
        let s = Seeding::new("seed-other-checkout");
        s.fail("checkout", 99);
        let fail = s.seed(&[Seed { dir: "api".into(), ..seed_of(None) }]).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox, "{fail:?}");
        assert!(fail.why.contains("its checkout failed"), "{}", fail.why);
    }

    /// Another repository that would fail anywhere (its forge has none such)
    /// or whose folder is taken by something else is left out, and the
    /// seeding still succeeds.
    #[tokio::test]
    async fn another_repository_gone_or_with_its_folder_taken_is_left_out() {
        let s = Seeding::new("seed-other-left-out");
        std::fs::create_dir_all(s.workspace().join("taken")).unwrap();
        std::fs::write(s.workspace().join("taken").join("mine"), "kept").unwrap();
        let gone = Seed { url: "file:///nowhere/api.git".into(), dir: "api".into(), ..seed_of(None) };
        let taken = Seed { dir: "taken".into(), ..seed_of(None) };
        let at = s.seed(&[required(URL, "site", None), gone, taken]).await.unwrap();
        assert_eq!(std::fs::canonicalize(&at).unwrap(), std::fs::canonicalize(s.workspace()).unwrap());
        assert!(s.workspace().join("site").join("README.md").is_file());
        assert!(!s.workspace().join("api").exists());
        assert_eq!(files_in(&s.workspace().join("taken")), [s.workspace().join("taken").join("mine")], "left as it was");
        assert_eq!((s.execs("receive"), s.execs("checkout")), (2, 2), "refused once, never tried again");
        assert_eq!(s.received(), Vec::<String>::new());
    }

    /// The seeding's time running out is never the repository's failure:
    /// another one it had none left for, or whose clone it cut short, fails
    /// the seeding, as one that may pass. A clone past the time one clone
    /// may take, with the seeding's own left, is still left out.
    #[tokio::test]
    async fn another_repository_the_seeding_had_no_time_for_is_never_left_out() {
        let other = "https://forge.invalid/acme/snapshots.git";
        let seeds = [Seed { url: other.into(), dir: "snapshots".into(), ..seed_of(None) }];
        let out_of_time = |fail: SeedError| {
            assert_eq!(fail.kind, SeedFailKind::Sandbox, "{fail:?}");
            assert!(fail.why.starts_with(&format!("{other} could not be seeded: ")) && fail.why.contains("timed out"), "{}", fail.why);
            assert!(crate::runner::sandbox_says_transient(&fail.why.to_lowercase()), "{}", fail.why);
        };

        // None left to begin with.
        let s = Seeding::new("seed-other-no-time");
        out_of_time(s.seed_within(&seeds, Duration::ZERO, Duration::from_secs(60)).await.unwrap_err());
        assert_eq!(s.forge.calls(), Vec::<String>::new(), "never cloned");

        // Its clone cut by it.
        let s = Seeding::new("seed-other-cut");
        std::fs::write(s.forge.ctl.join("clone.sleep"), "60").unwrap();
        out_of_time(s.seed_within(&seeds, Duration::from_secs(5), Duration::from_secs(60)).await.unwrap_err());
        assert_eq!(s.forge.calls(), ["clone"]);
        assert_eq!(s.execs("receive"), 0);

        // Its clone past its own time alone.
        let s = Seeding::new("seed-other-slow");
        std::fs::write(s.forge.ctl.join("clone.sleep"), "60").unwrap();
        s.seed_within(&seeds, Duration::from_secs(120), Duration::from_secs(3)).await.unwrap();
        assert_eq!(s.forge.calls(), ["clone"]);
        assert!(!s.workspace().join("snapshots").exists(), "left out");
    }

    /// A piece the hub cannot read again to send again fails as it did on
    /// its way, the sandbox's failure: never the hub's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_piece_that_cannot_be_read_again_fails_as_it_did_on_its_way() {
        let s = Seeding::new("seed-piece-unread");
        let packed = s.forge.root.join("packed");
        std::fs::write(&packed, noise(200)).unwrap();
        std::fs::write(s.here.join("receive.error"), UNREACHED).unwrap();
        std::fs::write(s.here.join("receive.bad"), "*\n").unwrap();
        let any = seed_of(None);
        let until = tokio::time::Instant::now() + Duration::from_secs(60);
        let gone = async {
            while s.sent("x.tar") == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            std::fs::remove_file(&packed).unwrap();
        };
        let waits = [Duration::from_secs(2)];
        let (sent, ()) = tokio::join!(send_in_pieces(&s.sandboxes, &s.provider, "sb-1", &any, &packed, "x.tar", until, 200, &waits), gone);
        let fail = sent.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox, "{fail:?}");
        assert!(fail.why.contains("did not accept a connection within 350 ms"), "{}", fail.why);
        assert_eq!(s.sent("x.tar"), 1);
    }

    /// A piece still being read again when another fails for good is not
    /// sent again.
    #[test]
    fn a_piece_read_again_after_another_failed_for_good_is_not_sent() {
        // One thread for files, so that reading is held up at will.
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).max_blocking_threads(1).enable_all().build().unwrap();
        runtime.block_on(async {
            let s = Seeding::new("seed-piece-late");
            let packed = s.forge.root.join("packed");
            std::fs::write(&packed, noise(200 * 2)).unwrap();
            std::fs::write(s.here.join("receive.bad"), "*\n").unwrap();
            std::fs::write(s.here.join("receive.slow"), "p000001").unwrap();
            std::fs::write(s.here.join("receive.slow.for"), "3").unwrap();
            let any = seed_of(None);
            // The first may be sent again after its wait; the second, three
            // seconds later, has no time left to be, and fails for good.
            let until = tokio::time::Instant::now() + Duration::from_millis(5900);
            let held = async {
                // Both were read before the first was sent.
                while s.sent("") == 0 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                let let_go = until - Duration::from_millis(400);
                tokio::task::spawn_blocking(move || std::thread::sleep(let_go.saturating_duration_since(tokio::time::Instant::now()))).await.unwrap();
            };
            let waits = [Duration::from_secs(1)];
            let (sent, ()) = tokio::join!(send_in_pieces(&s.sandboxes, &s.provider, "sb-1", &any, &packed, "x.tar", until, 200, &waits), held);
            assert_eq!(sent.unwrap_err().kind, SeedFailKind::Sandbox);
            assert_eq!((s.sent("x.tar.p000000"), s.sent("x.tar.p000001")), (1, 1));
        });
    }

    /// Exit 3 is the checkout's refusal alone: never Git's own, of a remote
    /// there already; nor said for good once an earlier try got as far as
    /// its checkout, so another repository is not left out for it.
    #[tokio::test]
    async fn only_a_first_checkouts_own_refusal_is_for_good() {
        let root = scratch("exit-3");
        let (src, home, w) = (root.join("src"), root.join("home"), root.join("w"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&w).unwrap();
        ok(git(&src, &["init", "-q"]));
        ok(git(&src, &["commit", "-q", "--allow-empty", "-m", "one"]));
        packed(&root, &src, &home, "r.tar");
        // Its remote with two addresses: Git will neither set nor add it.
        let bare = root.join("r.tar.git");
        ok(git(&bare, &["config", "--add", "remote.origin.url", "https://forge.invalid/other.git"]));
        assert!(std::process::Command::new("tar").arg("-cf").arg(home.join(".pill").join("seed").join("r.tar")).arg("-C").arg(&bare).arg(".").status().unwrap().success());
        let ran = checkout(&home, &w, "r", "r.tar");
        assert!(String::from_utf8_lossy(&ran.stderr).contains("already exists"), "{}", String::from_utf8_lossy(&ran.stderr));
        assert_eq!(ran.status.code(), Some(1));
        assert!(!w.join("r").exists(), "nothing of it left");
        let _ = std::fs::remove_dir_all(&root);

        let s = Seeding::new("seed-refused-later");
        std::fs::create_dir_all(s.workspace().join("api")).unwrap();
        s.fail("checkout", 1);
        let fail = s.seed(&[Seed { dir: "api".into(), ..seed_of(None) }]).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox, "{fail:?}");
        assert!(fail.why.contains("is there already"), "{}", fail.why);
        assert_eq!(s.execs("checkout"), 3, "every attempt");
    }

    /// A checkout refused for good (the workspace not empty) is never tried
    /// again; a workspace that cannot be made is the sandbox's failure.
    #[tokio::test]
    async fn a_checkout_refused_for_good_is_never_tried_again() {
        let s = Seeding::new("seed-refused");
        std::fs::create_dir_all(s.workspace()).unwrap();
        std::fs::write(s.workspace().join("there"), "already").unwrap();
        let fail = s.seed(&[required(URL, ".", None)]).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox);
        assert!(fail.why.contains("the workspace is not empty"), "{}", fail.why);
        assert_eq!(s.execs("checkout"), 1);

        let s = Seeding::new("seed-no-workspace");
        s.fail("prepare", 1);
        let fail = s.seed(&[required(URL, ".", None)]).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox);
        assert!(fail.why.contains("its workspace could not be made"), "{}", fail.why);
    }

    /// A plugin's own error (JSON on stdout, nothing on stderr) is why a
    /// clone could not be sent, with nothing secret in it; a send that says
    /// nothing at all is said by its exit, never by nothing.
    #[tokio::test]
    async fn a_send_that_fails_says_the_plugins_error_or_its_exit() {
        let s = Seeding::new("seed-send-plugin");
        s.answer("receive", 99, 1, r#"{"error":{"code":"rate_limited","message":"429 Too Many Requests"}}"#);
        let fail = s.seed(&[required(URL, ".", None)]).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox);
        assert!(fail.why.ends_with("its clone could not be sent: rate_limited: 429 Too Many Requests"), "{}", fail.why);
        assert!(crate::runner::sandbox_says_transient(&fail.why.to_lowercase()), "read as one that may pass: {}", fail.why);

        let s = Seeding::new("seed-send-secret");
        s.answer("receive", 99, 1, r#"{"error":{"code":"network","message":"PUT https://box.example/up?_token=abc123 as ghp_tokenSecret123"}}"#);
        let fail = s.seed(&[required(URL, ".", Some("ghp_tokenSecret123"))]).await.unwrap_err();
        assert!(fail.why.contains("its clone could not be sent: network: PUT https://box.example/up?_token=[redacted]"), "{}", fail.why);
        assert!(!fail.why.contains("abc123") && !fail.why.contains("ghp_tokenSecret123"), "{}", fail.why);

        let s = Seeding::new("seed-send-silent");
        s.answer("receive", 99, 1, "");
        let fail = s.seed(&[required(URL, ".", None)]).await.unwrap_err();
        assert!(fail.why.ends_with("its clone could not be sent: it exited 1"), "{}", fail.why);
    }

    /// So is a workspace's that could not be made; one said made with no
    /// path to it says so, with what it printed.
    #[tokio::test]
    async fn a_workspace_that_cannot_be_made_says_the_plugins_error_or_that_no_path_came() {
        for (name, exit, says, why) in [
            ("plugin", 1, r#"{"error":{"code":"unavailable","message":"502 from the provider"}}"#, "its workspace could not be made: unavailable: 502 from the provider"),
            ("silent", 1, "", "its workspace could not be made: it exited 1"),
            ("no-path", 0, "", "its workspace could not be made: it printed no workspace path"),
            ("no-path-said", 0, "ready ?_token=abc123\n", "its workspace could not be made: it printed no workspace path (stdout: ready ?_token=[redacted])"),
        ] {
            let s = Seeding::new(&format!("seed-prepare-{name}"));
            s.answer("prepare", 1, exit, says);
            assert_eq!(s.seed(&[required(URL, ".", None)]).await.unwrap_err(), SeedError::sandbox(why.into()), "{name}");
        }
    }

    /// A plugin's own error is never the checkout's refusal, though it exits
    /// 3 as that does: said as the plugin's, and tried again.
    #[tokio::test]
    async fn a_checkout_the_plugin_failed_with_exit_3_is_tried_again() {
        let error = r#"{"error":{"code":"unavailable","message":"the sandbox is waking"}}"#;
        let s = Seeding::new("seed-checkout-plugin");
        s.answer("checkout", 1, 3, error);
        s.seed(&[required(URL, ".", None)]).await.unwrap();
        assert_eq!(s.execs("checkout"), 2, "tried again, and made");

        let s = Seeding::new("seed-checkout-plugin-never");
        s.answer("checkout", 99, 3, error);
        let fail = s.seed(&[required(URL, ".", None)]).await.unwrap_err();
        assert!(fail.why.ends_with("its checkout failed: unavailable: the sandbox is waking"), "{}", fail.why);
        assert_eq!(s.execs("checkout"), 3, "three attempts in all");

        let s = Seeding::new("seed-checkout-silent");
        s.answer("checkout", 99, 1, "");
        let fail = s.seed(&[required(URL, ".", None)]).await.unwrap_err();
        assert!(fail.why.ends_with("its checkout failed: it exited 1"), "{}", fail.why);
    }

    /// Every way a seeding runs out of time is said so, in words a sandbox
    /// start is tried again for; past its deadline it is not sent again.
    #[tokio::test]
    async fn a_seeding_out_of_time_reads_as_one_that_may_pass() {
        let timed_out = |why: &str| {
            assert!(why.contains("ran out of time") && why.contains("timed out"), "{why}");
            assert!(crate::runner::sandbox_says_transient(why), "{why}");
        };
        let s = Seeding::new("seed-out-of-time");
        let limits = SeedLimits { total: Duration::ZERO, ..s.forge.limits.clone() };
        let fail = seed_with(&s.sandboxes, &s.provider, "sb-1", &s.workspace().display().to_string(), &[required(URL, ".", None)], &limits, SendRetry::PROD).await.unwrap_err();
        assert!(fail.why.ends_with(SEEDING_TIMED_OUT), "{}", fail.why);
        timed_out(&fail.why);

        let seed = seed_of(None);
        let cloned = clone_on_hub_with(&seed, &s.forge.limits, Duration::from_secs(20), FAST).await.unwrap();
        match send_and_check_out(&s.sandboxes, &s.provider, "sb-1", "/nowhere", &seed, 0, &cloned, ("", ""), tokio::time::Instant::now(), &PIECE_BACKOFFS, &mut false).await {
            Err(Attempt::Final(fail)) => assert_eq!(fail, SeedError::sandbox(SEEDING_TIMED_OUT.into())),
            Err(Attempt::Again(fail) | Attempt::Refused(fail)) => panic!("not said as out of time: {fail}"),
            Ok(()) => panic!("sent past its deadline"),
        }

        // No time for its clone, and its wait for one cut.
        let s = Seeding::new("seed-clone-out-of-time");
        timed_out(&clone_on_hub_with(&seed, &s.forge.limits, Duration::ZERO, FAST).await.err().unwrap());
        s.forge.hold("clone");
        let why = clone_on_hub_with(&seed, &s.forge.limits, Duration::from_secs(1), FAST).await.err().unwrap();
        assert_eq!(why, "its clone was not done in the 1 s this seeding had left (timed out)");
        assert!(crate::runner::sandbox_says_transient(&why), "{why}");

        // Its clone cut while it ran, with an older commit cached: said by
        // the whole seeding, in words a start is tried again for too.
        let s = Seeding::new("seed-clone-cut");
        drop(s.forge.fetch(&seed).await.unwrap());
        s.forge.commit("again\n");
        std::fs::write(s.forge.ctl.join("clone.sleep"), "30").unwrap();
        let limits = SeedLimits { clone: Duration::from_secs(3), ..s.forge.limits.clone() };
        let fail = seed_with(&s.sandboxes, &s.provider, "sb-1", &s.workspace().display().to_string(), &[required(URL, ".", None)], &limits, SendRetry::PROD).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Hub);
        assert!(fail.why.contains("its clone took longer than") && fail.why.ends_with("s (timed out)"), "{}", fail.why);
        assert!(crate::runner::sandbox_says_transient(&fail.why), "{}", fail.why);
        assert_eq!(s.execs("receive"), 0, "the older commit is never sent");
    }

    /// A clone that cannot be put in the cache leaves nothing half written
    /// there, and no description of it.
    #[tokio::test]
    async fn a_clone_that_cannot_be_cached_leaves_nothing_half_written() {
        let f = Remote::new("uncached");
        let entry = f.entry(&seed_of(None));
        let packed = f.root.join("packed");
        std::fs::write(&packed, "a clone").unwrap();
        // A folder in the way of its tarball.
        std::fs::create_dir_all(entry.tar().join("in-the-way")).unwrap();
        let why = entry.publish(&packed, &HeadRef { oid: f.head(), symref: None }).await.unwrap_err();
        assert!(why.starts_with("caching its clone: "), "{why}");
        assert!(files_in(&entry.dir).is_empty(), "{:?}", files_in(&entry.dir));
        assert_eq!(std::fs::read_to_string(&packed).unwrap(), "a clone", "what is sent is kept");
    }

    /// A required repository whose address holds a user and key is said
    /// with neither: its key never reaches a reason.
    #[test]
    fn a_required_repositorys_key_in_its_address_is_never_said() {
        let mut w = World::new("credential");
        w.keys.put_secret("git:kept", "ghp_keptValue1", 1).unwrap();
        let app = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "app-user", "sign_in": { "kind": "app", "secret_ref": "git:kept" } }));
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": app }] }));
        let db = rusqlite::Connection::open(w.dir.join("record.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        // The last three: a key with an unencoded `/` (which ends the
        // authority early and would otherwise pass as a path), or a quote.
        for leaked in ["https://x-access-token:ghp_LEAK@github.com/acme/site", "x-access-token:ghp_LEAK@github.com/acme/site", "https://x-access-token:ghp_LE/AK@github.com/acme/site", "https://x-access-token:ghp_LE'AK@github.com/acme/site", "https://x-access-token:ghp_LE\"AK@github.com/acme/site"] {
            db.execute("UPDATE r_project SET body = json_set(body, '$.settings.repos[0].repo', ?1) WHERE id = ?2", rusqlite::params![leaked, project]).unwrap();
            let why = seeds_of_for(&w.store, &w.keys, &project.parse().unwrap(), &in_sandbox(), None).unwrap_err();
            assert!(!why.contains("ghp_LEAK") && !why.contains("ghp_LE") && !why.contains("AK@") && !why.contains("x-access-token"), "{why}");
            assert!(why.contains("github.com/acme/site") && why.contains("cannot be seeded"), "{why}");
        }
    }

    #[test]
    fn an_address_is_said_with_no_user_or_key_in_it() {
        assert_eq!(shown_repo("https://x-access-token:ghp_LEAK@github.com/acme/site"), "https://github.com/acme/site");
        assert_eq!(shown_repo("user:ghp_LEAK@github.com/acme/site"), "github.com/acme/site");
        assert_eq!(shown_repo("git@github.com:acme/site.git"), "github.com:acme/site.git");
        assert_eq!(shown_repo(" acme/site "), "acme/site");
        let said = without_url_userinfo("fatal: could not read https://u:ghp_LEAK@github.com/acme/site.git (and `https://other@host.invalid/x`); https://plain.invalid/y");
        assert_eq!(said, "fatal: could not read https://github.com/acme/site.git (and `https://host.invalid/x`); https://plain.invalid/y");
        assert!(repo_matches("pill-tech/pill", "git@github.com:pill-tech/pill.git"), "an SCP-like address");
        assert!(repo_matches("pill-tech/pill", "x:ghp_LEAK@github.com/pill-tech/pill"));
        assert!(!repo_key("x-access-token:ghp_LEAK@github.com/acme/site").contains("ghp_leak"));
        assert!(repo_url(&account(Forge::Github, "github.com", None, "u"), "u:ghp_LEAK@github.com/acme/site").unwrap_err().find("ghp_LEAK").is_none());
        // A key with an unencoded `/` in it ends the authority early: all up
        // to its last `@` still goes, and it is never taken for a path.
        assert_eq!(shown_repo("https://user:pa/ss@github.com/acme/site"), "https://github.com/acme/site");
        assert_eq!(shown_repo("https://u:a/b@c/LEAK@github.com/acme/site.git"), "https://github.com/acme/site.git");
        // A key with a quote or backtick in it (sub-delims an address may
        // hold) goes whole too: one address is never cut at a quote.
        for keyed in ["https://u:it's@github.com/acme/site", "https://u:k\"q@github.com/acme/site", "https://u:k`q@github.com/acme/site"] {
            assert_eq!(shown_repo(keyed), "https://github.com/acme/site", "{keyed}");
        }
        let said = without_url_userinfo("fatal: https://user:pa/ss@github.com/acme/site.git failed; 'https://u:x/y?z@host.invalid/r' and \"https://plain.invalid/p\"");
        assert_eq!(said, "fatal: https://github.com/acme/site.git failed; 'https://host.invalid/r' and \"https://plain.invalid/p\"");
        let hub = account(Forge::Github, "github.com", None, "u");
        let why = repo_url(&hub, "https://user:pa/ss@github.com/acme/site").unwrap_err();
        assert!(!why.contains("pa/ss") && !why.contains("user:"), "{why}");
    }

    /// A CLI's token failure is asked once more only when it failed for a
    /// while and quickly; never one that took its whole wait, nor a
    /// refusal.
    #[test]
    fn only_a_quick_failure_for_a_while_asks_a_cli_again() {
        let wait = Duration::from_secs(15);
        assert!(token_worth_asking_again("gh on the laptop: connection reset by peer", Duration::from_millis(200), wait));
        assert!(!token_worth_asking_again("gh on the laptop timed out while retrieving a token", wait, wait), "its whole wait spent");
        assert!(!token_worth_asking_again("gh on the laptop is signed in as mallory, not octo", Duration::from_millis(200), wait), "a refusal");
        assert!(!token_worth_asking_again("gh on the laptop is offline; connect the laptop", Duration::from_millis(5), wait));
    }

    /// A checkout an earlier try is still making (marked) is never taken
    /// for one made: the try fails, and the mark is gone once one is whole.
    #[test]
    fn a_checkout_still_being_made_is_never_taken_for_one_made() {
        let root = scratch("seeding-mark");
        let (src, home, w) = (root.join("src"), root.join("home"), root.join("w"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(w.join("site").join(".git")).unwrap();
        ok(git(&src, &["init", "-q"]));
        std::fs::write(src.join("README.md"), "hello\n").unwrap();
        ok(git(&src, &["add", "README.md"]));
        ok(git(&src, &["commit", "-q", "-m", "first"]));
        std::fs::write(w.join("site").join(".git").join(".pill-seeding"), "").unwrap();
        packed(&root, &src, &home, "one.tgz");
        let ran = checkout(&home, &w, "site", "one.tgz");
        assert!(!ran.status.success());
        assert!(String::from_utf8_lossy(&ran.stderr).contains("an earlier checkout of it is still being made"));
        assert!(w.join("site").join(".git").join(".pill-seeding").exists(), "never undone under the earlier try");
        // Whole: no mark left, and a checkout there already is left as it is.
        std::fs::remove_dir_all(w.join("site")).unwrap();
        packed(&root, &src, &home, "two.tgz");
        let ran = checkout(&home, &w, "site", "two.tgz");
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        assert!(!w.join("site").join(".git").join(".pill-seeding").exists());
        packed(&root, &src, &home, "three.tgz");
        assert_eq!(String::from_utf8_lossy(&checkout(&home, &w, "site", "three.tgz").stdout).trim(), "already");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A branch handed off from another checkout (as a bundle on the seeded
    /// commit, as `branch_publish` makes one and `branch_fetch` takes it)
    /// lands on a seeded (shallow) checkout and is checked out there.
    #[test]
    fn a_handed_off_branch_lands_on_a_seeded_checkout() {
        let root = scratch("seeded-handoff");
        let (src, home, w, other) = (root.join("src"), root.join("home"), root.join("w"), root.join("other"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&w).unwrap();
        ok(git(&src, &["init", "-q"]));
        std::fs::write(src.join("README.md"), "hello\n").unwrap();
        ok(git(&src, &["add", "README.md"]));
        ok(git(&src, &["commit", "-q", "-m", "first"]));
        std::fs::write(src.join("README.md"), "hello again\n").unwrap();
        ok(git(&src, &["commit", "-qam", "second"]));
        packed(&root, &src, &home, "one.tgz");
        assert!(checkout(&home, &w, ".", "one.tgz").status.success());
        let base = ok(git(&w, &["rev-parse", "HEAD"]));
        assert_eq!(base, ok(git(&src, &["rev-parse", "HEAD"])));
        assert_eq!(ok(git(&w, &["rev-parse", "--is-shallow-repository"])), "true");
        // Another checkout's branch on the same commit, bundled as a handoff.
        ok(git(&root, &["clone", "-q", &format!("file://{}", src.display()), other.to_str().unwrap()]));
        ok(git(&other, &["checkout", "-qb", "feat/x"]));
        std::fs::write(other.join("NEW.md"), "new\n").unwrap();
        ok(git(&other, &["add", "NEW.md"]));
        ok(git(&other, &["commit", "-qm", "feat"]));
        let tip = ok(git(&other, &["rev-parse", "HEAD"]));
        let bundle = root.join("feat.bundle");
        ok(git(&other, &["bundle", "create", bundle.to_str().unwrap(), &format!("{base}..feat/x")]));
        ok(git(&w, &["bundle", "verify", bundle.to_str().unwrap()]));
        ok(git(&w, &["fetch", "-q", bundle.to_str().unwrap(), "feat/x:refs/pill/handoffs/feat/x"]));
        ok(git(&w, &["checkout", "-qb", "feat/x", "refs/pill/handoffs/feat/x"]));
        assert_eq!(ok(git(&w, &["rev-parse", "HEAD"])), tip);
        assert_eq!(std::fs::read_to_string(w.join("NEW.md")).unwrap(), "new\n");
        assert_eq!(ok(git(&w, &["remote", "get-url", "origin"])), "https://forge.invalid/acme/site.git");
        let _ = std::fs::remove_dir_all(&root);
    }

}
