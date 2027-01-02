//! A thread's fresh sandbox seeded with its project's repositories (Wave
//! S3, `auto_clone_repo`).
//!
//! - **Only the owner's project work.** A thread of a project with
//!   repositories gets them in its sandbox's workspace. A contact's
//!   conversation, a thread outside any project, or a project with none:
//!   an empty workspace.
//! - **No key ever leaves the hub.** Each repository is cloned on the hub,
//!   shallow and bare, into a folder only the hub's user reads, removed
//!   once it is sent ([`Cloned`]). A bare mirror of it (never its key) is
//!   also kept beside that folder, in `<work>-cache` (only the hub's
//!   user's), by its address and the key it was cloned with (or none), so it
//!   is never sent for another key or none: sent from again while its
//!   forge's `HEAD` is the same, brought forward by what is new alone once
//!   that moves on ([`fetch_into_mirror`]), and sent from for up to a day
//!   while the forge fails for a while (never once it refuses, which drops
//!   it, nor because the hub ran out of time to fetch it). Sent from for as
//!   long too where its account's or profile's own machine is away and cannot
//!   be asked for the key ([`Asked::Away`], [`WhoseClone`]): never for a
//!   machine revoked, a key refused, or another account, login or machine
//!   than it was cloned with. One found broken is cloned afresh; one that
//!   keeps too many commits is made anew here, of those last used alone
//!   ([`CacheEntry::thin`]). All of it is packed only for a sandbox that needs all
//!   of it ([`Cloned::pack`]), and that kept beside the mirror. None is kept
//!   past 7 days unused, nor past 4 GiB in all.
//!   Its forge is asked, and it is cloned, by one task for all that seed it
//!   at once ([`join_refresh`]), with a clone's whole time of its own: a
//!   seeding out of its own time stops waiting, and never the task. That is
//!   begun as a thread's sandbox is, not once it runs ([`fetch_ahead`]).
//!   Its account's key reaches Git there alone: through a one-shot `GIT_ASKPASS` that reads it from a file in
//!   that folder, answers only the forge's own address, and with redirects
//!   off. Never on a command line. The sandbox is sent the clone (a
//!   tarball of the bare repository: in one call where its provider's plugin
//!   unpacks an archive there ([`send_whole`]), else in pieces over `exec`'s
//!   stdin) and makes its checkout from it: no key is in what it is sent, what it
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
//!   repository already there is left as it is (but for one this put there,
//!   below), and seeding keeps to a time and a size ([`SeedLimits`]). A repository the thread does not
//!   need that the hub or its forge fails (gone, refused, too large), or
//!   whose folder is taken, is said (its key hidden) and left out, and the
//!   thread starts in its workspace anyway. One the sandbox or the way to
//!   it fails, or the seeding's own time ends before, is never left out:
//!   the seeding fails, to be made afresh.
//! - **Only what is new, where most is there.** A sandbox whose disk came
//!   with a checkout seeded before (a warm base's) and untouched since
//!   ([`PREPARE`]) is sent nothing where that is the forge's `HEAD`, else
//!   what changed since alone ([`delta_on_hub`], [`UPDATE`]), worked out on
//!   the hub with nothing more asked of the forge where its mirror knows of
//!   that commit; where that
//!   cannot be, its whole clone, in place of the one there. What changed in
//!   several is sent together, and checked out in one call ([`Together`]).
//!   One with
//!   anything of anyone's own in it is never touched, and sent nothing.
//!   One it cannot tell of in time is looked at again, longer
//!   ([`look_again`]), and only then replaced.

use std::path::{Path, PathBuf};
use std::time::Duration;

use pill_proto::{
    CapabilityTier, EffectiveIntegrationAccess, EffectiveRuntime, Forge, GitAccount, GitAccountId, GitSignIn, IntegrationConnectionRow, IntegrationPlace, IntegrationProfileId, IntegrationProfileRow, NodeId, Project, ProjectId,
    SandboxProvider, SandboxProviderId, ThreadId, WORKSPACE_KEY,
};
use pill_record::{SqliteStore, StoreError};

use crate::keys::Keys;
use crate::sandbox_bin::{exec_failed, plugin_error};
use crate::sandboxes::{redact_token, PluginError, Sandboxes, TarCompression, TarUpload};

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
    /// What asking its account's or profile's machine for its key came to
    /// ([`resolve_cli_tokens`], which alone sets it): whether what was
    /// cloned with that key before may be sent while the machine is away.
    pub asked: Asked,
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
/// that is not plainly one, nor for a login Git would read as an option
/// (`-` first: it is given to `git config` as it is). In the sandbox, [`CHECKOUT`] takes the checkout's
/// `HEAD` author instead where it is the same account's no-reply address in
/// another form (GitHub's `<id>+<login>@`, GitLab's `<id>-<login>@`).
pub fn identity_of(account: &GitAccount) -> Option<GitIdentity> {
    let login = account.login.trim();
    let host = account.host.trim().to_ascii_lowercase();
    let plain = |text: &str, also: &[char]| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || also.contains(&c));
    if !plain(login, &['-', '_', '.']) || login.starts_with('-') || !plain(&host, &['-', '.']) || host.starts_with(['.', '-']) || !host.contains('.') {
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
            .field("asked", &self.asked)
            .field("token_note", &self.token_note)
            .field("no_ai_attribution", &self.no_ai_attribution)
            .field("identity", &self.identity)
            .field("required", &self.required)
            .finish()
    }
}

/// A forge profile's machine, to be asked for the profile's own Git token
/// ([`crate::git::Forges::profile_token`]).
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// Who it is signed in as there.
    pub login: String,
}

/// A CLI account's machine, to be asked for its tool's sign-in
/// ([`crate::git::Forges::cli_token`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliAsk {
    pub account: GitAccountId,
    pub node: NodeId,
    pub program: String,
    pub host: String,
    pub login: String,
}

/// Whose key a repository is reached with, where a machine is asked for it:
/// a forge profile's, a CLI account's, or a profile's whose Git settings
/// name a CLI too. All that says which key that is, its machine and login
/// among it: with any of it changed, it is another's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub profile: Option<ProfileAsk>,
    pub cli: Option<CliAsk>,
}

impl Principal {
    /// Who `seed`'s key is still to be asked of, if anyone.
    fn of(seed: &Seed) -> Option<Principal> {
        let cli = seed.cli_account.as_ref().and_then(|account| match &account.sign_in {
            GitSignIn::Cli { node, program } => {
                Some(CliAsk { account: account.id.clone(), node: node.clone(), program: program.trim().to_owned(), host: account.host.trim().to_owned(), login: account.login.trim().to_owned() })
            }
            GitSignIn::App { .. } => None,
        });
        let profile = seed.profile_ask.clone();
        (profile.is_some() || cli.is_some()).then_some(Principal { profile, cli })
    }
}

/// What asking a [`Seed`]'s machine for its key came to. Only one the
/// project may use is ever asked for ([`seeds_of_for`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Asked {
    /// No machine was asked, or its forge failed it for a while: nothing is
    /// told of its key.
    #[default]
    Unknown,
    /// It gave the key.
    Given(Principal),
    /// It gave none for being away for a while, and was paired, not revoked,
    /// both before it was asked and after: a clone made with that one's key
    /// may be sent for up to [`CACHE_STALE_MAX`].
    Away(Principal),
    /// It gave none for good: revoked, not paired, signed out, signed in as
    /// someone else.
    Refused(Principal),
}

impl Asked {
    fn who(&self) -> Option<&Principal> {
        match self {
            Asked::Unknown => None,
            Asked::Given(who) | Asked::Away(who) | Asked::Refused(who) => Some(who),
        }
    }
}

/// Why a machine gave no key, the worst last: of several asked for one
/// repository, the worst is what is told of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum NotGiven {
    /// Away, silent, restarting or stopping, or no time left to ask it.
    Away,
    /// It answered, but its forge or network failed it for a while.
    Failing,
    /// For good, or not known to be otherwise.
    Refused,
}

impl NotGiven {
    /// Of a CLI account's own note ([`crate::git::Forges::cli_token`]),
    /// `cli` being its tool as that names it ([`cli_named`]) and `name` its
    /// machine. Away only where the note is, whole, one the hub itself
    /// writes of a machine it could not reach: never for words the tool or
    /// its forge wrote, nor for how the machine is named.
    fn by_cli(why: &str, cli: &str, name: &str, host: &str) -> NotGiven {
        let unreached = [
            format!("{cli} on {name} is offline; connect {name} or {SIGN_IN_OTHERWISE}"),
            format!("{cli} on {name} timed out while retrieving a token"),
            no_time_to_ask(name, host),
        ];
        if unreached.iter().any(|said| said == why) {
            return NotGiven::Away;
        }
        // What the tool or its forge wrote, without the words before it: a
        // machine named `timed out` never reads as what went wrong. Any
        // other note is the hub's own refusal (revoked, signed out, signed
        // in as someone else, too old).
        let Some(said) = why.strip_prefix(&format!("{cli} on {name} ")) else { return NotGiven::Refused };
        if let Some(error) = said.strip_prefix(&format!("could not give a token for {host}: ")) {
            return NotGiven::by_error(error);
        }
        let Some((_, failing)) = said.strip_prefix(&format!("cannot sign in to {host}")).and_then(|rest| rest.split_once(" (")) else { return NotGiven::Refused };
        let failing = failing.strip_suffix(&format!("; sign in again there or {SIGN_IN_OTHERWISE}")).unwrap_or(failing);
        match failing.split_once(')') {
            Some(("timeout", error)) => NotGiven::by_error(&format!("timed out {error}")),
            Some(("error", error)) => NotGiven::by_error(error),
            _ => NotGiven::Refused,
        }
    }

    /// Of a forge profile's machine ([`crate::git::Forges::profile_token`]),
    /// named `name`: as [`NotGiven::by_cli`], never away for a reason the
    /// machine gave (told first, so its name is never read as one), but for
    /// one: that it is restarting or stopping, whole in Pill's own words
    /// ([`pill_proto::integrations_exec::refused_for_restart`]). It never ran
    /// the ask then, and is as good as away.
    fn by_profile(why: &str, ask: &ProfileAsk, name: &str) -> NotGiven {
        if let Some(reason) = why.strip_prefix(&format!("{name} gave no token for {} profile {}: ", ask.integration_id, ask.slug)) {
            return if profile_tool_timed_out(reason, &ask.integration_id) { NotGiven::Failing } else { NotGiven::by_error(reason) };
        }
        let unreached = why == crate::files::MACHINE_WENT_AWAY
            || why == crate::files::MACHINE_DID_NOT_ANSWER
            || why == no_time_to_ask(name, &ask.host)
            || why.strip_suffix(" is away").is_some_and(|who| who.trim() == name || who == ask.node.as_str())
            || pill_proto::integrations_exec::refused_for_restart(why);
        if unreached {
            return NotGiven::Away;
        }
        // Any other that names the machine is the hub's own refusal.
        if why.contains(name) {
            NotGiven::Refused
        } else {
            NotGiven::by_error(why)
        }
    }

    /// Of what a tool, its forge or the way to it said alone.
    fn by_error(error: &str) -> NotGiven {
        if crate::git::is_transient_cli_error(error) {
            NotGiven::Failing
        } else {
            NotGiven::Refused
        }
    }
}

/// What the notes of a CLI account's machine say may be done instead.
const SIGN_IN_OTHERWISE: &str = "switch this Git account to an app/token sign-in";

/// Whether `reason` is, whole, what a node says of a forge profile's tool
/// (`gh`, `glab`) that hung past the node's own wait for it, shorter than the
/// hub's (`GIT_TOKEN_WAIT` in the node's `integrations.rs`): nothing is told
/// of the key.
fn profile_tool_timed_out(reason: &str, integration: &str) -> bool {
    match integration {
        "github" => reason == "gh did not answer within 10 s",
        "gitlab" => reason == "glab did not answer within 10 s",
        _ => false,
    }
}

/// The note of a machine never asked, for want of time.
fn no_time_to_ask(name: &str, host: &str) -> String {
    format!("there was no time left to ask {name} for a token for {host}")
}

/// A CLI account's tool, as the notes of it name it
/// ([`crate::git::Forges::cli_token`]).
fn cli_named(forges: &crate::git::Forges, account: &GitAccount) -> String {
    match &account.sign_in {
        GitSignIn::Cli { program, .. } if !program.trim().is_empty() => program.trim().to_owned(),
        _ => crate::git::forge_of(forges.clis(), account).map_or_else(|| "its CLI".to_owned(), |forge| forge.cli.clone()),
    }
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
    /// When the sandbox to seed was asked for: a read of the forge since then
    /// is new enough for it, for [`SINCE_MOST`]. None: only one since the seeding needs it is.
    pub since: Option<tokio::time::Instant>,
}

/// How many times as long as a thread's a warm base's seeding may take
/// ([`SeedLimits::for_warm_base`]).
const WARM_BASE_TIMES: u32 = 4;

impl SeedLimits {
    /// For a warm base's staging sandbox, which no thread waits for: a
    /// repository too large to be sent whole in a thread's time over a slow
    /// line is what a base spares every thread after. By default 20 minutes
    /// in all, which leaves the rest of what staging may live
    /// ([`crate::sandbox_warm::STAGING_TTL_S`]) to its start and its save.
    pub fn for_warm_base(&self) -> SeedLimits {
        SeedLimits { total: self.total * WARM_BASE_TIMES, clone: self.clone * WARM_BASE_TIMES, since: None, ..self.clone() }
    }

    /// When a seeding that needs a clone `now` counts as come, for how new a
    /// read of the forge answers it.
    fn came(&self, now: tokio::time::Instant) -> tokio::time::Instant {
        self.since.map_or(now, |since| since.min(now).max(now.checked_sub(SINCE_MOST).unwrap_or(now)))
    }
}

impl Default for SeedLimits {
    fn default() -> SeedLimits {
        SeedLimits { total: Duration::from_secs(300), clone: Duration::from_secs(180), most_bytes: 1024 * 1024 * 1024, git: "git".into(), work: None, since: None }
    }
}

/// How many repositories one seeding clones and sends at once: one whose
/// changes another sends with its own is none of them ([`Together`]).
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

/// How long before a seeding came its sandbox may have been asked for
/// ([`SeedLimits::since`]) and that count instead: one made slowly is still
/// not started at a commit the forge left long since.
const SINCE_MOST: Duration = Duration::from_secs(15);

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

/// How Git says a forge answered 403: a refusal, but where the forge says
/// it is its rate limit ([`is_rate_limit_error`]).
const FORBIDDEN: &str = "returned error: 403";

pub(crate) use pill_git_handoff::is_rate_limit_error;

/// Whether Git's failure is the forge or the network failing for a while
/// (a 5xx, a 429, a dropped or refused connection, a timeout): worth
/// another attempt, or a cached clone. A refusal (401, 403, 404, a key
/// refused, no such repository, a redirect) never is: it is never retried
/// and never answered from the cache. But a 403 the forge says is its rate
/// limit (`is_rate_limit_error`) refuses nothing by itself.
pub fn is_transient_git_error(said: &str) -> bool {
    // One line of words, ending in a space (so `curl 6 ` is never `curl
    // 60`'s start), with no address in it: a repository or host named
    // `url-redirector` or `503-demo` never reads as what went wrong.
    let words: Vec<&str> = said.split_whitespace().filter(|word| !word.contains("://")).collect();
    let said = format!("{} ", words.join(" ").to_ascii_lowercase());
    let rate_limited = is_rate_limit_error(&said);
    const PERMANENT: &[&str] = &[
        "returned error: 401",
        FORBIDDEN,
        "returned error: 404",
        "authentication failed",
        "invalid username or token",
        "invalid username or password",
        "repository not found",
        "access denied",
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
    !PERMANENT.iter().any(|p| said.contains(p) && !(rate_limited && *p == FORBIDDEN)) && TRANSIENT.iter().any(|t| said.contains(t))
}

/// One piece of a clone sent to the sandbox: 2 MiB, under 3 MiB in base64,
/// well within what a plugin takes on stdin.
pub const PIECE: usize = 2 * 1024 * 1024;

/// How many pieces of one clone are on their way to the sandbox at once: no
/// more of it than that is ever in the hub's memory. Each is a process of
/// the provider's plugin too, so with [`SEED_CONCURRENCY`] one sandbox's
/// seeding runs 32 at most.
pub const SEND_CONCURRENCY: usize = 8;

/// `stop`, which ends a process and all it started, as [`CHECKOUT`] and
/// [`UPDATE_ALL`] need it.
macro_rules! stop {
    () => {
        r#"# Ends process $1 and all it started: held first, so it starts no other.
stop() {
  kill -STOP "$1" 2>/dev/null || return 0
  for child in $(grep -l "^PPid:[[:space:]]*$1\$" /proc/[0-9]*/status 2>/dev/null); do
    child="${child#/proc/}"
    stop "${child%/status}"
  done
  kill -KILL "$1" 2>/dev/null || true
}
"#
    };
}

/// The person's identity (`$gname`, `$gmail`) set in the checkout `g` runs
/// Git in, as [`CHECKOUT`] says.
macro_rules! identity {
    () => {
        r#"if [ -n "$gname" ] && [ -n "$gmail" ] && { ! g config --get user.name >/dev/null 2>&1 || ! g config --get user.email >/dev/null 2>&1; }; then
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
"#
    };
}

/// Makes the workspace (`$1`), or the user's own where that cannot be
/// made, and says where it is, last. Before that, what seeding it can be
/// spared: `pill-zstd` where the sandbox can unpack that; `pill-home` and
/// where Pill's own folder is, where there is something to seed and what it
/// is sent can be received there (made as [`RECEIVE`] makes it, for an
/// archive unpacked there: [`send_whole`]); and how each
/// repository asked of (its folder, its address, and the person's name and
/// email or two empty ones, by fours after `$2`)
/// stands there. Nothing for one that is not there, else its commit (`-`
/// where not known) and its folder, after:
///
/// - `pill-have`, then the commit and `named`: seeded there before
///   ([`CHECKOUT`]'s mark, `.git/pill-seeded`), with nothing of anyone's own
///   since. The person's identity is set here where Git has none for it, as
///   [`CHECKOUT`] sets it, so one that is at the forge's commit already takes
///   no call of its own. `named` is 0 where Git has no `user.name` and
///   `user.email` for it all the same, 2 where the email was set here (taken
///   from the commit it is at now: [`UPDATE`]'s `$9`), else 1.
/// - `pill-kept`: not seeded there, or with something of someone's own.
/// - `pill-unsure`: seeded there, and which of the two could not be told:
///   Git failed, or had no time left; its mark could not be read, or is
///   empty; or an earlier checkout of it never ended.
///
/// Nothing of one's own: `HEAD` is the commit seeded, no other branch,
/// stash or worktree is there, its remote is the address asked of, and Git
/// finds nothing changed nor untracked (what it ignores aside).
///
/// With `$2` after `sealed:` ([`look_within`]), they are in a sandbox just
/// started from a base [`SEAL`] held to their commits, file by file, and no
/// one has worked in it: neither its branches nor its files are gone through,
/// which reads the whole of each from a disk with nothing of it in memory.
/// All the rest is held to still: no checkout of it cut off, no worktree, its
/// `HEAD` the commit seeded, its remote the address asked of.
///
/// Such a base holds its project's skills too, as they were when it was made
/// ([`crate::sandbox_warm::bake_skills`]), and the thread may be given fewer:
/// one was deleted, switched off or narrowed since, or its work reaches where
/// some may not. So `sealed:` is followed by the names of those it is given
/// now, with a space between each (empty: none), and every other bundle in the
/// node's cache of them is removed before anything else is done, each said
/// (`pill-pruned`, its name). One that cannot be removed fails all of this: no
/// thread starts beside a skill it may not have. [`KEEP_SKILLS`] in their
/// place leaves the cache alone.
///
/// All are looked at side by side, eight at once (a workspace of many is
/// never as many `git status` on one disk), each saying its own line, and are
/// given `$2` seconds together (by `timeout`, where the sandbox has it), so a
/// slow disk never keeps the workspace from being said: one whose turn comes
/// too late is said as one that could not be told of. Those are counted from
/// when the skills are gone through: however long that takes, the looks have
/// theirs. Both are within what this call is given in all ([`PREPARE_WITHIN`]),
/// which skills slow to remove leave less of.
pub const PREPARE: &str = concat!(
    r#"set -eu
w="$1"; shift
if ! mkdir -p "$w" 2>/dev/null || ! [ -w "$w" ]; then
  w="$HOME/workspace"
  mkdir -p "$w"
fi
cd "$w"
w="$(pwd -P)"
for_s=0; sealed=0; skills=-
if [ "$#" -gt 0 ]; then
  case "$1" in sealed:*) sealed=1 ;; esac
  for_s="${1#sealed:}"; shift
  if [ "$sealed" -eq 1 ]; then skills="$1"; shift; fi
fi
if [ "$skills" != - ]; then
  c="${PILL_NODE_DATA:-$HOME/.pill/node}/skill_cache"
  for x in "$c"/sha256-* "$c"/.stage-warm-*; do
    if [ ! -e "$x" ] && [ ! -L "$x" ]; then continue; fi
    case " $skills " in *" ${x##*/} "*) continue ;; esac
    rm -rf "$x" 2>/dev/null || { chmod -R u+rwX "$x" 2>/dev/null || true; rm -rf "$x" || true; }
    if [ -e "$x" ] || [ -L "$x" ]; then
      echo "a skill it may not have could not be removed" >&2
      exit 1
    fi
    echo "pill-pruned ${x##*/}"
  done
fi
end=$(($(date +%s) + for_s))
if command -v zstd >/dev/null 2>&1; then echo "pill-zstd"; fi
own="${PILL_SANDBOX_HOME:-${HOME:+$HOME/.pill}}"
if [ "$#" -gt 0 ] && [ -n "$own" ] && (umask 077; mkdir -p "$own/seed") 2>/dev/null; then echo "pill-home $own"; fi
bound=0
if command -v timeout >/dev/null 2>&1; then bound=1; fi
# 124: no time left, as `timeout` says it.
g() {
  left=$((end - $(date +%s)))
  if [ "$left" -le 0 ]; then return 124; fi
  set -- git -c safe.directory="$d" -C "$d" "$@"
  if [ "$bound" -eq 1 ]; then set -- timeout "$left" "$@"; fi
  "$@" 2>/dev/null
}
look() {
  is=kept
  if [ -e "$d/.git/.pill-seeding" ]; then h=-; is=unsure; return 0; fi
  h="$(g rev-parse --verify -q HEAD)" || h=-
  if [ ! -f "$d/.git/pill-seeded" ] || [ -e "$d/.git/worktrees" ]; then return 0; fi
  # Not read, or empty (its write was cut): which it was cannot be told.
  was="$(cat "$d/.git/pill-seeded" 2>/dev/null || true)"
  if [ -z "$was" ]; then is=unsure; return 0; fi
  if [ "$h" = - ]; then h="$was"; is=unsure; return 0; fi
  if [ "$h" != "$was" ]; then return 0; fi
  # Exit 1 is Git's own word that there is none.
  rc=0; url="$(g config --get remote.origin.url)" || rc=$?
  if [ "$rc" -gt 1 ]; then is=unsure; return 0; fi
  if [ "$url" != "$1" ]; then return 0; fi
  if [ "$sealed" -ne 1 ]; then
    refs="$(g for-each-ref --format='%(objectname)' refs/heads refs/stash)" || { is=unsure; return 0; }
    if printf '%s\n' "$refs" | grep -v '^$' | grep -qvx "$h"; then return 0; fi
    changed="$(g status --porcelain)" || { is=unsure; return 0; }
    if [ -n "$changed" ]; then return 0; fi
  fi
  is=have; named=1; gname="$2"; gmail="$3"
  if ! g config --get user.email >/dev/null; then named=2; elif g config --get user.name >/dev/null; then return 0; fi
"#,
    identity!(),
    r#"  if ! g config --get user.name >/dev/null || ! g config --get user.email >/dev/null; then named=0; fi
}
# One that could not be looked at at all is said as one that could not be
# told of: never as one that is not there.
pids=""; at_once=0
while [ "$#" -ge 4 ]; do
  if [ "$1" = "." ]; then d="$w"; else d="$w/$1"; fi
  if [ -e "$d/.git" ]; then
    # The one begun longest ago makes room for the next.
    if [ "$at_once" -ge 8 ]; then
      wait "${pids%% *}" || true
      pids="${pids#* }"; at_once=$((at_once - 1))
    fi
    {
      (
        look "$2" "$3" "$4"
        if [ "$is" = have ]; then echo "pill-have $h $named $1"; else echo "pill-$is $h $1"; fi
      ) || echo "pill-unsure - $1"
    } &
    pids="$pids$! "; at_once=$((at_once + 1))
  fi
  shift 4
done
# One killed says nothing, and costs the others nothing.
for pid in $pids; do wait "$pid" || true; done
echo "$w"
"#
);

/// Writes what is on stdin (base64) as `$1`, in a folder only the sandbox
/// user reads: a whole clone, or one piece of it (`<clone>.p000000` and on,
/// [`send_in_pieces`]). Written over, never added to, so one run twice is the same.
pub const RECEIVE: &str = r#"set -eu
umask 077
d="${PILL_SANDBOX_HOME:-$HOME/.pill}/seed"
mkdir -p "$d"
base64 -d > "$d/$1"
"#;

/// Makes the checkout of `$3` in `$2` under the workspace `$1` from the
/// clone received as `$4` (a tarball of a bare repository, gzipped where it
/// is named `.tgz`, by zstd where `.tar.zst`), whole, in pieces (`$4.p000000` and on, in order,
/// never joined on disk), or as [`STAGED`] in a folder of that name
/// ([`send_whole`]): unpacked as the sandbox user's own whoever packed
/// it, its remote the plain address, its branch tracking the remote's. What was received is removed on any
/// exit, and a checkout that fails leaves nothing of itself: it is moved
/// aside whole (`<it>.pill-gone.$4`, beside it, so in one step) before it is
/// deleted, so one killed as it cleans up never leaves a `.git` that lost
/// its mark; the next try deletes what one left aside. It is begun the same
/// way: marked aside (`<it>.pill-new.$4`), then put in place, before what it
/// takes the place of is deleted. A checkout
/// already there is left as it is; one still being made (by an earlier try
/// whose `exec` was cut, marked `.git/.pill-seeding` until it is whole)
/// fails ([`STILL_MADE`]), never taken for one made. Stopped by a signal it
/// can clean up after, it ends as a shell says that signal (128 and it), so
/// it reads as cut off, not as failed of its own (the `)` on a line of its
/// own in those traps is for bash 5.2 as `sh`, which without one loses a
/// signal that waits as it comes to a `$(...)`; most shells exit before they
/// read that line, but zsh as `sh` reads the whole trap as it is set and
/// refuses it, so there it is set on one line). Where Git has no `user.name` or
/// `user.email` for it, each missing one is set in the repository alone to
/// the person's identity `$5`/`$6` ([`identity_of`]); the email to its
/// `HEAD`'s author's instead where that is the same no-reply address, or it
/// in the forge's `<id>+` form (GitHub, GitLab) or `<id>-` form (GitLab
/// alone), digits alone before the login. `HEAD`'s author's name is never
/// taken: only `$5` was checked to be no AI tool's. Never one set already,
/// none at all without `$5` and `$6`, and best effort: the checkout is made
/// before, and a failure to set it never undoes it.
///
/// With `$7` 1, the checkout there is one [`PREPARE`] found with nothing of
/// anyone's own: its `.git` is replaced by the clone's, and its files made
/// the clone's (what Git ignores is kept); or one it could not tell of. The
/// commit checked out is noted in `.git/pill-seeded`, for a disk kept as it
/// is now ([`PREPARE`]).
///
/// Its mark names what makes it (`checkout`, or `update` for [`UPDATE`]), its
/// process and the name of what it was sent, which is in that process's own
/// command line: so a process that only has its number (the mark was on the
/// disk the sandbox came with) is never taken for it. With `$7` 1, one whose
/// maker is gone is replaced as any other, and an [`UPDATE`] still running
/// (its `exec` was cut) is ended first, with all it started. A checkout still
/// running is not.
pub const CHECKOUT: &str = concat!(
    r#"set -eu
w="$1"; dir="$2"; url="$3"; name="$4"; gname="${5:-}"; gmail="${6:-}"; again="${7:-0}"
b="${PILL_SANDBOX_HOME:-$HOME/.pill}/seed/$name"
ok=0; made=0
if [ "$dir" = "." ]; then dest="$w"; mine="$w/.git"; else dest="$w/$dir"; mine="$dest"; fi
if [ "$again" = 1 ]; then mine="$dest/.git"; fi
finish() {
  rm -rf "$b" "$b".p* || true
  if [ "$ok" -ne 1 ] && [ "$made" -eq 1 ]; then
    # Not moved, it stays, marked: never deleted in place.
    if [ -e "$mine" ] && mv -f "$mine" "$mine.pill-gone.$name"; then rm -rf "$mine.pill-gone.$name" || true; fi
    rm -rf "$mine.pill-new.$name" || true
  fi
}
trap finish EXIT
trap 'exit 129
)' HUP 2>/dev/null || trap 'exit 129' HUP
trap 'exit 130
)' INT 2>/dev/null || trap 'exit 130' INT
trap 'exit 143
)' TERM 2>/dev/null || trap 'exit 143' TERM
# What an earlier try, killed as it cleaned up, left aside.
rm -rf "$mine".pill-gone.* "$mine".pill-new.* || true
# Whether process $1 runs, and was sent $2: never for no process, or
# nothing sent, or one whose command line cannot be read.
runs() {
  case "$1" in ''|*[!0-9]*) return 1 ;; esac
  if ! { [ -n "$2" ] && [ "$1" -gt 0 ]; } 2>/dev/null; then return 1; fi
  if [ -r /proc/self/cmdline ]; then
    [ -r "/proc/$1/cmdline" ] || return 1
    tr '\0' '\n' 2>/dev/null < "/proc/$1/cmdline" | grep -qxF -e "$2"
  else
    kill -0 "$1" 2>/dev/null
  fi
}
"#,
    stop!(),
    r#"if [ -e "$dest/.git" ]; then
  if [ -e "$dest/.git/.pill-seeding" ]; then
    by="$(cat "$dest/.git/.pill-seeding" 2>/dev/null || true)"
    what="${by%%:*}"; sent="${by#*:}"; pid="${sent%%:*}"; sent="${sent#*:}"
    free=0
    if [ "$again" = 1 ]; then
      case "$what" in
        update) free=1; if runs "$pid" "$sent"; then stop "$pid"; fi ;;
        checkout) if ! runs "$pid" "$sent"; then free=1; fi ;;
      esac
    fi
    if [ "$free" -ne 1 ]; then
      ok=1
      echo "an earlier checkout of it is still being made" >&2
      exit 1
    fi
  fi
  if [ "$again" != 1 ]; then
    ok=1
    echo "already"
    exit 0
  fi
fi
if [ "$again" != 1 ] && [ "$dir" = "." ] && [ -n "$(ls -A "$w" 2>/dev/null)" ]; then
  echo "the workspace is not empty" >&2
  exit 3
fi
if [ "$again" != 1 ] && [ -e "$mine" ]; then
  echo "$mine is there already" >&2
  exit 3
fi
made=1
# Made aside with its mark in it, then put in place in one step, and only
# then is what was there deleted: killed at any point, no `.git` is ever
# there without its mark but one that is whole.
new="$mine.pill-new.$name"
if [ "$mine" = "$dest" ]; then at="$new/.git"; else at="$new"; mkdir -p "$dest"; fi
mkdir -p "$at"
echo "checkout:$$:$name" > "$at/.pill-seeding"
if [ -e "$mine" ]; then mv -f "$mine" "$mine.pill-gone.$name"; fi
mv -f "$new" "$mine"
rm -rf "$mine.pill-gone.$name"
unpack() {
  case "$name" in
    *.tgz) tar -xozf "$1" -C "$dest/.git" ;;
    *.tar.zst) zstd -dcq "$1" | tar -xof - -C "$dest/.git" ;;
    *) tar -xof "$1" -C "$dest/.git" ;;
  esac
}
if [ -d "$b" ]; then
  unpack "$b/clone"
elif [ -f "$b" ]; then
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
  if [ "$again" = 1 ]; then g clean -fdq; fi
  br="$(g symbolic-ref --short -q HEAD 2>/dev/null || true)"
  if [ -n "$br" ]; then
    g update-ref "refs/remotes/origin/$br" HEAD
    g config "branch.$br.remote" origin
    g config "branch.$br.merge" "refs/heads/$br"
  fi
  g rev-parse --verify HEAD > "$dest/.git/pill-seeded"
fi
rm -f "$dest/.git/.pill-seeding"
ok=1
"#,
    identity!(),
    r#"echo "cloned"
"#
);

/// Brings the checkout of `$2` in the workspace `$1`, found by [`PREPARE`]
/// at `$4` with nothing of anyone's own, to `$5` on the branch `$6` (none:
/// detached), from what changed since, received as `$3` (a Git bundle, as
/// [`CHECKOUT`] finds a clone). Without `$3` it is there already. Then the person's
/// identity (`$7`, `$8`) is set as [`CHECKOUT`] sets it. With `$9` 1, the email
/// Git has for it is the one [`PREPARE`] set a moment ago, by the commit it was
/// at: set again, by the one it is at now.
///
/// It is marked as being made while it is changed, as [`CHECKOUT`]'s is:
/// one that fails takes its mark back; one killed leaves it, and is never
/// taken for one made. Either way a whole clone may take its place, one that
/// still runs ended first.
pub const UPDATE: &str = concat!(
    r#"set -eu
w="$1"; dir="$2"; name="$3"; base="$4"; head="$5"; br="$6"; gname="${7:-}"; gmail="${8:-}"
b="${PILL_SANDBOX_HOME:-$HOME/.pill}/seed/$name"
if [ "$dir" = "." ]; then dest="$w"; else dest="$w/$dir"; fi
mark="$dest/.git/.pill-seeding"; made=0
finish() {
  if [ -n "$name" ]; then rm -rf "$b" "$b".p* || true; fi
  if [ "$made" -eq 1 ]; then rm -f "$mark"; fi
}
trap finish EXIT
trap 'exit 129
)' HUP 2>/dev/null || trap 'exit 129' HUP
trap 'exit 130
)' INT 2>/dev/null || trap 'exit 130' INT
trap 'exit 143
)' TERM 2>/dev/null || trap 'exit 143' TERM
g() { git -c safe.directory="$dest" -C "$dest" "$@"; }
if [ -n "$name" ]; then
  if [ -e "$mark" ] || [ "$(cat "$dest/.git/pill-seeded")" != "$base" ] || [ "$(g rev-parse --verify HEAD)" != "$base" ]; then
    echo "it is no longer at the commit it was seeded with" >&2
    exit 1
  fi
  made=1
  echo "update:$$:$name" > "$mark"
  from="$b"
  if [ -d "$b" ]; then from="$b/clone"; elif [ ! -f "$b" ]; then cat "$b".p* > "$b"; fi
  # Shallow at its new commit too, as a whole clone of it is.
  if ! grep -qx "$head" "$dest/.git/shallow" 2>/dev/null; then echo "$head" >> "$dest/.git/shallow"; fi
  g fetch --quiet --no-tags "$from" HEAD
  g rev-parse --verify -q "$head^{commit}" >/dev/null
  old="$(g symbolic-ref -q HEAD || true)"
  if [ -n "$br" ]; then
    g update-ref "refs/heads/$br" "$head"
    g symbolic-ref HEAD "refs/heads/$br"
    if [ -n "$old" ] && [ "$old" != "refs/heads/$br" ]; then g update-ref -d "$old"; fi
  else
    g update-ref --no-deref HEAD "$head"
    if [ -n "$old" ]; then g update-ref -d "$old"; fi
  fi
  g reset --hard -q "$head"
  if [ -n "$br" ]; then
    g update-ref "refs/remotes/origin/$br" "$head"
    g config "branch.$br.remote" origin
    g config "branch.$br.merge" "refs/heads/$br"
  fi
  echo "$head" > "$dest/.git/pill-seeded"
  if [ "${9:-}" = 1 ]; then g config --local --unset user.email || true; fi
fi
"#,
    identity!(),
    r#"if [ "$made" -eq 1 ]; then rm -f "$mark"; made=0; fi
echo "updated"
"#
);

/// Brings several checkouts forward in one call, from what changed in each
/// sent as one archive, received as `$2` ([`CHECKOUT`] says how one is found
/// and unpacked): what changed in the first of them under the name `0`, in the
/// second `1`, and on. `$3` is [`UPDATE`], run for each of them at once, in a
/// shell of its own, as it would be alone: its mark, what it leaves when it
/// fails or is killed, and how one that still runs is known and ended
/// ([`CHECKOUT`]) are the same, what it was sent being named `$2.d/<n>`. After
/// `$3`, what `UPDATE` takes for each, by sevens: its folder, the commit it is
/// at, the one it is brought to, its branch, the name, the email, and whether
/// that is set again.
///
/// Each says how it ended, as it does: `pill-update`, its number, its exit,
/// and for one that failed the end of what it said. One that says nothing was
/// not brought forward. That one fails is nothing to the others, nor to the
/// exit of this. What was received is removed on any exit. Stopped by a signal
/// it can clean up after, it first ends every `UPDATE` still running, with all
/// it started, so none goes on by itself: each leaves its mark, as one killed
/// does.
const UPDATE_ALL: &str = concat!(
    r#"set -eu
w="$1"; name="$2"; update="$3"; shift 3
b="${PILL_SANDBOX_HOME:-$HOME/.pill}/seed/$name"; all="$b.d"; updating=0
"#,
    stop!(),
    r#"finish() {
  if [ "$updating" -eq 1 ]; then
    trap '' HUP INT TERM
    # Its own children, found as they are now: none begun as the signal came
    # is missed.
    for child in $(grep -l "^PPid:[[:space:]]*$$\$" /proc/[0-9]*/status 2>/dev/null); do
      child="${child#/proc/}"
      stop "${child%/status}"
    done
    wait || true
  fi
  rm -rf "$b" "$b".p* "$all" || true
}
trap finish EXIT
trap 'exit 129
)' HUP 2>/dev/null || trap 'exit 129' HUP
trap 'exit 130
)' INT 2>/dev/null || trap 'exit 130' INT
trap 'exit 143
)' TERM 2>/dev/null || trap 'exit 143' TERM
mask="$(umask)"
umask 077
rm -rf "$all"
mkdir -p "$all"
unpack() {
  case "$name" in
    *.tgz) tar -xozf "$1" -C "$all" ;;
    *.tar.zst) zstd -dcq "$1" | tar -xof - -C "$all" ;;
    *) tar -xof "$1" -C "$all" ;;
  esac
}
if [ -d "$b" ]; then
  unpack "$b/clone"
elif [ -f "$b" ]; then
  unpack "$b"
else
  cat "$b".p* | unpack -
fi
rm -rf "$b" "$b".p*
umask "$mask"
n=0; updating=1
while [ "$#" -ge 7 ]; do
  (
    c=0
    sh -c "$update" pill "$w" "$1" "$name.d/$n" "$2" "$3" "$4" "$5" "$6" "$7" > "$all/$n.said" 2>&1 || c=$?
    said=""
    if [ "$c" -ne 0 ]; then said="$(tail -c 600 "$all/$n.said" 2>/dev/null | tr '\n\r' '  ' || true)"; fi
    printf '%s\n' "pill-update $n $c $said"
  ) < /dev/null &
  n=$((n + 1))
  shift 7
done
wait
updating=0
"#
);

/// Takes the checkout `$2` the sandbox came with out of the workspace `$1`:
/// moved aside whole first, so none is left in part.
const TAKE_OUT: &str = r#"set -eu
if [ "$2" = "." ]; then
  rm -rf "$1/.git.pill-out"
  if [ -e "$1/.git" ]; then mv -f "$1/.git" "$1/.git.pill-out"; fi
  find "$1" -mindepth 1 -maxdepth 1 -exec rm -rf {} +
else
  rm -rf "$1/$2.pill-out"
  if [ -e "$1/$2" ]; then mv -f "$1/$2" "$1/$2.pill-out"; fi
  rm -rf "$1/$2.pill-out"
fi
"#;

/// Readies the workspace `$1` to be saved in a warm base, with the checkouts
/// just seeded in it (each a folder, its address, and 1 where it must be
/// there, by threes after): nothing received is left, nor anything set aside,
/// nor any person's identity. Fails where one is not whole, its remote is
/// not that plain address, or Git was told of any key, person, header, other
/// remote or address for it: such a base is never saved.
///
/// Each one's files are held against its commit by their contents, through an
/// index made anew: the checkout's own knows them by their times, which a disk
/// saved and started again may not keep. One that differs is written again:
/// one that differs still is as its commit and its attributes have it (a file
/// kept with line ends they say to change), so as whole as any. This is what
/// lets a sandbox made from it take them as they are, unread ([`PREPARE`]).
///
/// One that need not be there, and has no commit yet, is said too
/// (`pill-empty`, its folder): there is nothing of it to hold whole, but it is
/// held to all the rest. One that is not there at all is said apart
/// (`pill-absent`, its folder): why it was left out may be over soon.
const SEAL: &str = r#"set -eu
w="$1"; shift
rm -rf "${PILL_SANDBOX_HOME:-$HOME/.pill}/seed"
while [ "$#" -ge 3 ]; do
  if [ "$1" = "." ]; then d="$w"; else d="$w/$1"; fi
  g() { git -c safe.directory="$d" -C "$d" "$@"; }
  if [ ! -e "$d/.git" ]; then
    if [ "$3" = 1 ]; then echo "$1 is not there" >&2; exit 1; fi
    echo "pill-absent $1"
    shift 3
    continue
  fi
  empty=0
  if [ "$3" != 1 ] && [ ! -e "$d/.git/pill-seeded" ] && ! g rev-parse --verify -q HEAD >/dev/null 2>&1 && refs="$(g for-each-ref)" && [ -z "$refs" ]; then empty=1; fi
  if [ -e "$d/.git/.pill-seeding" ] || { [ "$empty" = 0 ] && [ ! -s "$d/.git/pill-seeded" ]; }; then echo "$1 is not whole" >&2; exit 1; fi
  rm -rf "$d"/.git.pill-gone.* "$d"/.git.pill-new.* "$d".pill-gone.* "$d".pill-new.*
  rm -f "$d/.git/FETCH_HEAD"
  g config --local --unset-all user.name || true
  g config --local --unset-all user.email || true
  if [ "$(g config --local --get-all remote.origin.url)" != "$2" ]; then echo "the remote of $1 is not its plain address" >&2; exit 1; fi
  names="$(g config --local --name-only --list)"
  if printf '%s\n' "$names" | grep -Eiq '^(user|author|committer|credential|http|url|include|includeif)[.]|^core[.](askpass|sshcommand)$|^remote[.].*[.]pushurl$'; then
    echo "Git keeps something of a person's or a key's for $1" >&2
    exit 1
  fi
  if printf '%s\n' "$names" | grep -i '^remote[.]' | grep -iqv '^remote[.]origin[.]'; then echo "Git keeps another remote for $1" >&2; exit 1; fi
  if [ "$empty" = 1 ]; then
    echo "pill-empty $1"
    shift 3
    continue
  fi
  differs() { (
    GIT_INDEX_FILE="$d/.git/pill-index"; export GIT_INDEX_FILE
    rm -f "$GIT_INDEX_FILE"
    g read-tree HEAD && g status --porcelain
  ) }
  now="$(differs)"
  if [ -n "$now" ]; then
    rm -f "$d/.git/index"
    g reset --hard -q
    g clean -fdq
  fi
  rm -f "$d/.git/pill-index"
  shift 3
done
sync 2>/dev/null || true
"#;

/// What a warm base is not made for ([`seed_warm_base`]): with it, each
/// sandbox would be sent as much as without.
pub const NOTHING_SPARED: &str = "none of its repositories would be spared a sandbox made from it";

/// How long [`SEAL`] may take.
pub(crate) const SEAL_WITHIN: Duration = Duration::from_secs(110);

/// What [`CHECKOUT`] says of a checkout an earlier try is still making, or
/// was killed in.
const STILL_MADE: &str = "an earlier checkout of it is still being made";

/// Removes a clone received as `$1`, however it was, when it is not to
/// be checked out, and what [`UPDATE_ALL`] unpacked of it.
const DISCARD: &str = r#"b="${PILL_SANDBOX_HOME:-$HOME/.pill}/seed/$1"; rm -rf "$b" "$b".p* "$b".d"#;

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
/// others. That is the one `preferred_repo` names (its item's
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

/// What is said around the name of a required repository that cannot be
/// seeded ([`seeds_of_for`]), lowercase: `runner::recovery` leaves the name
/// between them out of what it reads, as it does each name said between the
/// words below.
pub(crate) const UNSEEDABLE_REPO: (&str, &str) = ("the project's repository ", " cannot be seeded: ");

/// What is said around the name of a forge profile of no forge's site,
/// lowercase.
pub(crate) const PROFILE_OF_NO_SITE: (&str, &str) = ("its forge profile ", " names no forge site");

/// What is said around the host of the forge a repository's address is not
/// on, lowercase.
pub(crate) const NOT_ON_ITS_FORGE: (&str, &str) = (" is not on its forge (", ")");

/// What a seeding's note says right after a forge profile's name (or a Git
/// account's) it was given no token of, lowercase but for `Git`.
pub(crate) const PROFILE_READ_ONLY: &str = " is read-only here: ";
pub(crate) const PROFILE_NOT_GIVEN: &str = " is not given to this project";
pub(crate) const PROFILE_KEEPS_NONE: &str = " keeps no Git sign-in";

/// A repository as one names it, to tell it among others
/// ([`pill_proto::repo_key`]).
pub(crate) fn repo_key(repo: &str) -> String {
    pill_proto::repo_key(repo)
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
            eprintln!("pill-hub: the repository its item names ({}) is none of project {project}'s; its first is seeded as the thread's own", repo_key(named));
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
        let left_out = |why: String| if required { Err(PlanFail::Required(without_url_userinfo(&format!("{}{}{}{why}", UNSEEDABLE_REPO.0, shown_repo(&link.repo), UNSEEDABLE_REPO.1)))) } else { Ok(()) };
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
                        denied = Some(format!("{} profile {}{PROFILE_READ_ONLY}a push needs it at Standard", profile.integration_id, profile.name.trim()));
                    }
                    None => {
                        denied = Some(format!("{} profile {}{PROFILE_NOT_GIVEN} where this runs, or is not signed in", profile.integration_id, profile.name.trim()));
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
                    left_out(format!("{}{}{}", PROFILE_OF_NO_SITE.0, profile.name.trim(), PROFILE_OF_NO_SITE.1))?;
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
            left_out(format!("{shown}{}{}{}", NOT_ON_ITS_FORGE.0, account.host.trim(), NOT_ON_ITS_FORGE.1))?;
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
        let mut seed = Seed { url, dir, user: user_of(&account), token: None, cli_account: None, profile_ask: None, asked: Asked::Unknown, token_note: None, no_ai_attribution: link.no_ai_attribution, identity, required };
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
                // connection's. So is one of the member's own that an account
                // moved onto: its move leaves it on its connection's machine.
                // One made for an account at its move is asked of the machine
                // it names alone.
                let connection_node = || connections.iter().find(|c| c.integration_id == profile.integration_id).and_then(|c| c.default_node_id.clone());
                let node = profile.node_id.clone().or_else(|| if moved_from.as_ref().is_none_or(|from| pill_record::moved_onto_own(profile, &from.id)) { connection_node() } else { None });
                let forge_kept = pill_proto::integrations_exec::GIT_TOKEN_SECRETS.iter().any(|(id, _)| *id == profile.integration_id);
                if let Some(node) = node.filter(|_| forge_kept) {
                    seed.profile_ask = Some(ProfileAsk { profile: profile.id.clone(), integration_id: profile.integration_id.clone(), slug: profile.slug.clone(), node, host: account.host.clone(), login: account.login.trim().to_owned() });
                }
                // Its Git settings' sign-in: what goes where its machine
                // gives none (or is from before it).
                match profile.git_config.as_ref().and_then(|g| g.sign_in.as_ref()) {
                    Some(GitSignIn::App { secret_ref, .. }) => (seed.token, seed.token_note) = app_token(keys, secret_ref, &named),
                    Some(GitSignIn::Cli { .. }) => seed.cli_account = Some(account.clone()),
                    None if seed.profile_ask.is_none() => seed.token_note = Some(format!("{named}{PROFILE_KEEPS_NONE} on a machine of yours")),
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
///
/// Each asked for says what came of it ([`Asked`]). It is away only where
/// every machine asked for it was, and each was paired and not revoked both
/// before any was asked and after all were: one revoked meanwhile never is,
/// and a key it gave before it was is not used.
pub async fn resolve_cli_tokens(seeds: &mut [Seed], forges: &crate::git::Forges, keys: &Keys, budget: Duration) {
    if seeds.iter().all(|seed| seed.cli_account.is_none() && seed.profile_ask.is_none()) {
        return;
    }
    let until = tokio::time::Instant::now() + budget;
    let paired = keys.nodes();
    let name_of = |node: &NodeId| paired.iter().find(|p| p.id == *node).map(|p| p.name.trim().to_owned()).filter(|name| !name.is_empty()).unwrap_or_else(|| node.to_string());
    // Each machine that gave a seed no key, and why.
    let mut not_given: Vec<Vec<(NodeId, NotGiven)>> = vec![Vec::new(); seeds.len()];
    // The machine that gave a seed its key, and its name.
    let mut gave: Vec<Option<(NodeId, String)>> = vec![None; seeds.len()];
    let mut profiles_asked: std::collections::HashMap<IntegrationProfileId, Result<String, String>> = std::collections::HashMap::new();
    for ((seed, not_given), gave) in seeds.iter_mut().zip(&mut not_given).zip(&mut gave) {
        let who = Principal::of(seed);
        let Some(ask) = seed.profile_ask.take() else { continue };
        // A key its Git settings keep on the hub is in hand already: its
        // machine is not asked as well.
        if seed.token.is_some() {
            continue;
        }
        let name = name_of(&ask.node);
        let got = match profiles_asked.get(&ask.profile) {
            Some(got) => got.clone(),
            None => {
                let left = until.saturating_duration_since(tokio::time::Instant::now());
                // With its CLI still to ask after it, half of what is left at
                // most: a machine slow to answer never takes the fallback's
                // time too.
                let most = if seed.cli_account.is_some() { left / 2 } else { left };
                let got = if most.is_zero() {
                    Err(no_time_to_ask(&name, &ask.host))
                } else {
                    forges.profile_token(&ask.node, &name, &ask.profile, &ask.integration_id, &ask.slug, &ask.host, most.min(crate::git::TOKEN_WAIT)).await
                };
                profiles_asked.insert(ask.profile.clone(), got.clone());
                got
            }
        };
        seed.asked = who.map_or(Asked::Unknown, Asked::Refused);
        if let Err(why) = &got {
            not_given.push((ask.node.clone(), NotGiven::by_profile(why, &ask, &name)));
        }
        match got {
            Ok(token) => {
                *gave = Some((ask.node, name));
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
    for ((seed, not_given), gave) in seeds.iter_mut().zip(&mut not_given).zip(&mut gave) {
        let who = Principal::of(seed);
        let Some(account) = seed.cli_account.take() else { continue };
        let GitSignIn::Cli { node, .. } = &account.sign_in else { continue };
        let name = name_of(node);
        let why_not = |why: &str| NotGiven::by_cli(why, &cli_named(forges, &account), &name, account.host.trim());
        let got = match asked.get(&account.id) {
            Some(got) => got.clone(),
            None => {
                let left = until.saturating_duration_since(tokio::time::Instant::now());
                let got = if left.is_zero() {
                    Err(no_time_to_ask(&name, account.host.trim()))
                } else {
                    let wait = left.min(crate::git::TOKEN_WAIT);
                    let asked_at = tokio::time::Instant::now();
                    match forges.cli_token(&account, &name, wait).await {
                        // Failed for a while, and quickly (never one that
                        // took its whole wait): asked once more, within
                        // what is left.
                        Err(why) if token_worth_asking_again(why_not(&why), asked_at.elapsed(), wait) => {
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
        // A profile's own CLI: the profile's key all the same.
        if seed.asked == Asked::Unknown {
            seed.asked = who.map_or(Asked::Unknown, Asked::Refused);
        }
        if let Err(why) = &got {
            not_given.push((node.clone(), why_not(why)));
        }
        match got {
            Ok(token) => {
                (seed.token, seed.token_note) = (Some(token), None);
                *gave = Some((node.clone(), name));
            }
            Err(why) => (seed.token, seed.token_note) = (None, Some(why)),
        }
    }
    let paired_after = keys.nodes();
    let still_paired = |node: &NodeId| [&paired, &paired_after].iter().all(|all| all.iter().any(|p| p.id == *node && !p.revoked));
    for ((seed, not_given), gave) in seeds.iter_mut().zip(not_given).zip(gave) {
        let Some(who) = seed.asked.who().cloned() else { continue };
        // Revoked since it was asked: what it gave is not used.
        if let Some((_, name)) = gave.filter(|(node, _)| !still_paired(node)) {
            (seed.token, seed.token_note) = (None, Some(format!("{name} was revoked as it gave its token, so that is not used; pair it again")));
            seed.asked = Asked::Refused(who);
            continue;
        }
        let worst = not_given.into_iter().map(|(node, why)| if still_paired(&node) { why } else { NotGiven::Refused }).max();
        seed.asked = match worst {
            _ if seed.token.is_some() => Asked::Given(who),
            Some(NotGiven::Away) => Asked::Away(who),
            Some(NotGiven::Failing) => Asked::Unknown,
            Some(NotGiven::Refused) | None => Asked::Refused(who),
        };
    }
}

/// Whether a CLI's failure to give a token is worth one more ask
/// ([`resolve_cli_tokens`]): its tool answered, its forge or the network
/// failing it for a while ([`NotGiven::Failing`]), before its wait was out.
/// A refusal never is, whatever words come with it or its machine is named:
/// asked again, a machine gone meanwhile would turn it into one away. Nor is
/// one that took its whole wait: that would only spend the seeding's time
/// twice.
fn token_worth_asking_again(why: NotGiven, took: Duration, wait: Duration) -> bool {
    why == NotGiven::Failing && took + MIN_RETRY_HEADROOM < wait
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

/// A repository as the hub has it at its `HEAD`, for the seedings that share
/// it: its folder, only the hub's user's, removed with everything in it (the
/// key's file too) when this is dropped (by the last of them).
pub struct Cloned {
    dir: PathBuf,
    /// Its bare repository: the clone just made, or a copy of the hub's
    /// mirror as it was then ([`CacheEntry::snapshot`]), its objects linked.
    /// Nothing changes it, whatever becomes of the mirror meanwhile.
    bare: PathBuf,
    /// All of it as a tarball (not gzipped: Git's packs are already, see
    /// [`compressed`]), once [`Cloned::pack`] made it: only where a sandbox
    /// needs all of it.
    pub packed: PathBuf,
    made: tokio::sync::OnceCell<()>,
    /// Its `HEAD`, once it is there to send, where it has one.
    head: std::sync::OnceLock<HeadRef>,
    /// About how much of `bare` its `HEAD` alone is ([`Cached::alone`]).
    alone: std::sync::OnceLock<u64>,
    /// Whether `bare` is the clone just made, of its `HEAD` alone.
    fresh: std::sync::atomic::AtomicBool,
    /// Its place in the cache, where it has one.
    cache: Option<CacheEntry>,
    /// Found broken: given to no other seeding ([`KeySlot::last`]).
    broken: std::sync::atomic::AtomicBool,
}

/// Why a repository could not be packed ([`Cloned::pack`]).
enum PackFail {
    /// The hub's copy of it is broken: noted so, and cloned afresh next.
    Broken(String),
    Other(String),
}

impl From<PackFail> for String {
    fn from(fail: PackFail) -> String {
        match fail {
            PackFail::Broken(why) | PackFail::Other(why) => why,
        }
    }
}

/// The most packing a clone may take.
const PACK_WITHIN: Duration = Duration::from_secs(120);

impl Cloned {
    /// An empty folder for one clone, under `limits`' work folder.
    fn new(limits: &SeedLimits, cache: Option<&CacheEntry>) -> Result<Cloned, String> {
        let dir = private_dir(limits.work.as_deref())?;
        Ok(Cloned { bare: dir.join("repo.git"), packed: dir.join("repo.tar"), dir, made: Default::default(), head: Default::default(), alone: Default::default(), fresh: Default::default(), cache: cache.cloned(), broken: Default::default() })
    }

    /// Whether it is the clone just made, as Git left it.
    fn is_fresh(&self) -> bool {
        self.fresh.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Notes the hub's mirror this was copied from as broken, so the next
    /// refresh clones it afresh. Not the clone just made.
    fn note_broken(&self) {
        self.broken.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(cache) = self.cache.as_ref().filter(|_| !self.is_fresh()) {
            cache.note_broken();
        }
    }

    /// Has `packed` there, made once for all that share this, by `until`:
    /// the tarball cached for its `HEAD`, where it is whole; else made now,
    /// of its `HEAD` alone, and cached.
    async fn pack(&self, limits: &SeedLimits, until: tokio::time::Instant) -> Result<(), PackFail> {
        self.made.get_or_try_init(|| self.pack_now(limits, until)).await.map(|_| ())
    }

    async fn pack_now(&self, limits: &SeedLimits, until: tokio::time::Instant) -> Result<(), PackFail> {
        let other = |fail: RunFail| PackFail::Other(fail.into());
        let left = || {
            let left = until.saturating_duration_since(tokio::time::Instant::now()).max(Duration::from_secs(1));
            if left < PACK_WITHIN { (left, Spell::Left("this seeding")) } else { (PACK_WITHIN, Spell::Limit) }
        };
        let kept = self.cache.as_ref().zip(self.head.get());
        if let Some((cache, tar)) = kept.and_then(|(cache, head)| Some((cache, cache.load_tar(head)?))) {
            if tar.bytes > limits.most_bytes {
                return Err(PackFail::Other(too_large(limits)));
            }
            match cache.serve(&tar, self).await {
                Ok(()) => return Ok(()),
                Err(ServeFail::Corrupt) => cache.evict_tar(),
                Err(ServeFail::Local) => {}
            }
        }
        let alone = self.dir.join("alone.git");
        let from = match self.head.get() {
            Some(head) if !self.is_fresh() => {
                self.head_alone(limits, head, &alone, left()).await?;
                &alone
            }
            _ => &self.bare,
        };
        let _ = std::fs::remove_file(&self.packed);
        let quiet = std::process::Stdio::null;
        let mut tar = tokio::process::Command::new("tar");
        tar.arg("-cf").arg(&self.packed).arg("-C").arg(from).arg(".").stdin(quiet()).stdout(quiet()).stderr(quiet());
        let (within, spell) = left();
        let packed = run_within(tar, within, spell, "packing its clone").await.map_err(other)?;
        let _ = std::fs::remove_dir_all(&alone);
        if !packed.status.success() {
            return Err(PackFail::Other("its clone could not be packed".into()));
        }
        if std::fs::metadata(&self.packed).map(|m| m.len()).unwrap_or(u64::MAX) > limits.most_bytes {
            return Err(PackFail::Other(too_large(limits)));
        }
        if let Some((cache, head)) = kept {
            if let Err(why) = cache.publish_tar(&self.packed, head).await {
                eprintln!("pill-hub: a packed clone was not cached: {why}");
            }
        }
        Ok(())
    }

    /// Makes `to` the bare repository a shallow clone of `head` alone would
    /// be, from what the hub has: none of the other commits its mirror keeps,
    /// nor any ref to them. Git checks each object as it packs it, so a
    /// broken mirror is found here, never sent.
    async fn head_alone(&self, limits: &SeedLimits, head: &HeadRef, to: &Path, (within, spell): (Duration, Spell)) -> Result<(), PackFail> {
        let _ = std::fs::remove_dir_all(to);
        std::fs::metadata(self.bare.join("config")).map_err(|e| self.broken(format!("its config: {e}")))?;
        bare_of(&self.bare, to, head, |oid| oid == head.oid).map_err(|e| PackFail::Other(format!("its clone could not be packed: {e}")))?;
        pack_into(limits, &self.dir, &self.bare, to, [&head.oid], (within, spell)).await.map_err(|fail| match fail {
            PackFail::Broken(why) => self.broken(why),
            fail => fail,
        })
    }

    fn broken(&self, why: String) -> PackFail {
        self.note_broken();
        PackFail::Broken(format!("the hub's copy of it is broken: {why}"))
    }
}

/// Makes `to` a bare repository at `head`, as a shallow clone of it is, with
/// what `from`'s config says and no object yet ([`pack_into`]): its history
/// cut where `from`'s is, of the commits `keeps` says.
fn bare_of(from: &Path, to: &Path, head: &HeadRef, keeps: impl Fn(&str) -> bool) -> std::io::Result<()> {
    std::fs::create_dir_all(to.join("objects").join("pack"))?;
    std::fs::create_dir_all(to.join("refs").join("heads"))?;
    std::fs::copy(from.join("config"), to.join("config"))?;
    match &head.symref {
        Some(name) => {
            std::fs::write(to.join("HEAD"), format!("ref: {name}\n"))?;
            std::fs::write(to.join("packed-refs"), format!("# pack-refs with: peeled fully-peeled sorted \n{} {name}\n", head.oid))?;
        }
        None => std::fs::write(to.join("HEAD"), format!("{}\n", head.oid))?,
    }
    // A first commit has no history to be cut.
    let cut: String = std::fs::read_to_string(from.join("shallow")).unwrap_or_default().lines().map(str::trim).filter(|oid| keeps(oid)).map(|oid| format!("{oid}\n")).collect();
    if !cut.is_empty() {
        std::fs::write(to.join("shallow"), cut)?;
    }
    Ok(())
}

/// Packs all of the commits `oids` of the bare repository `from`, and nothing
/// else, into `to` ([`bare_of`]). Git checks each object as it packs it:
/// [`PackFail::Broken`] where `from` does not hold them whole.
async fn pack_into(limits: &SeedLimits, scratch: &Path, from: &Path, to: &Path, oids: impl IntoIterator<Item = &String>, (within, spell): (Duration, Spell)) -> Result<(), PackFail> {
    let other = |e: std::io::Error| PackFail::Other(format!("its clone could not be packed: {e}"));
    let revs = scratch.join("revs-whole");
    std::fs::write(&revs, oids.into_iter().map(|oid| format!("{oid}\n")).collect::<String>()).map_err(other)?;
    let mut pack = hub_git(limits, scratch);
    pack.arg("-C").arg(from).args(["pack-objects", "-q", "--revs", "--delta-base-offset"]).arg(to.join("objects").join("pack").join("pack")).stdin(std::fs::File::open(&revs).map_err(other)?);
    let packed = run_within(pack, within, spell, "packing its clone").await.map_err(|fail| PackFail::Other(fail.into()))?;
    if !packed.status.success() {
        return Err(PackFail::Broken(String::from_utf8_lossy(&packed.stderr).trim().chars().take(300).collect()));
    }
    Ok(())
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
    /// The forge refused: what was cached with this key was dropped.
    Refused,
    /// The forge was not asked: its key's machine is away, so this answers
    /// those alone that have no key for the same reason.
    KeyAway,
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
            Some(SlotOutcome::KeyAway) => return false,
            Some(SlotOutcome::Verified { probe_started }) => probe_started,
            Some(SlotOutcome::Refused) | None => self.started,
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
    /// What the last refresh that asked the forge came to, for as long as
    /// anyone holds it.
    last: std::sync::Mutex<Option<Last>>,
    /// Held while its tarball is put in the cache ([`CacheEntry::publish_tar`]).
    publishing: std::sync::Mutex<()>,
}

impl KeySlot {
    fn running(&self) -> std::sync::MutexGuard<'_, Option<tokio::sync::watch::Receiver<Step>>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Notes what a refresh that asked the forge ([`Refresh::AskForge`]) came
    /// to, in place of the one before it.
    fn landed(&self, landed: &Landed) {
        let read = match landed.outcome {
            Some(SlotOutcome::Verified { probe_started }) => Some(probe_started),
            Some(SlotOutcome::ForgeFailing | SlotOutcome::Refused | SlotOutcome::KeyAway) => None,
            // Cloned just now, and not cached: an empty repository, say.
            None => Some(landed.started),
        };
        let last = landed.got.as_ref().ok().zip(read).map(|(cloned, probe_started)| Last { cloned: std::sync::Arc::downgrade(cloned), probe_started, outcome: landed.outcome });
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = last;
    }

    /// The clone of the last refresh that asked the forge, and what it found
    /// of it ([`Landed::outcome`]), where one still holds it, it is whole, and
    /// it read the forge late enough for a seeding that came at `came`
    /// ([`Landed::answers`]). Whole as far as it was itself read: whether its
    /// mirror was found broken by another copy is for the caller to ask
    /// ([`CacheEntry::is_broken`]).
    fn last_for(&self, came: tokio::time::Instant, retry: Retry) -> Option<(std::sync::Arc<Cloned>, Option<SlotOutcome>)> {
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let last = last.as_ref().filter(|last| came.saturating_duration_since(last.probe_started) <= retry.verified_window)?;
        let cloned = last.cloned.upgrade().filter(|cloned| !cloned.broken.load(std::sync::atomic::Ordering::Relaxed))?;
        Some((cloned, last.outcome))
    }
}

/// A clone the forge was just found at, or brought to, by a read of it begun
/// at `probe_started`. Not one sent for the forge's failing.
struct Last {
    cloned: std::sync::Weak<Cloned>,
    probe_started: tokio::time::Instant,
    outcome: Option<SlotOutcome>,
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
    tokio::task::spawn_blocking(move || digest_now(&path)).await.unwrap_or_else(|e| Err(std::io::Error::other(e)))
}

/// [`digest`], here.
fn digest_now(path: &Path) -> std::io::Result<(u64, String)> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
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

/// What the cache holds of a repository: its mirror's `HEAD`, how long since
/// it was last made or found current, and its size.
struct Cached {
    head: HeadRef,
    age: Duration,
    bytes: u64,
    /// About how much of that its `HEAD` alone is: what it was as it was
    /// cloned, before it kept any other.
    alone: u64,
}

impl Cached {
    /// Whether it may be sent while the forge fails for a while.
    fn stale_ok(&self, limits: &SeedLimits) -> bool {
        self.age <= CACHE_STALE_MAX && self.bytes <= limits.most_bytes
    }
}

/// A mirror's `HEAD` packed whole, as the cache holds it beside the mirror:
/// its size and its digest.
struct CachedTar {
    bytes: u64,
    sha256: String,
}

/// The mirror's note of the `HEAD` it was last brought to, written once all
/// of that is there: a mirror without it is none. Its time is when that was
/// last found current.
const MIRROR_HEAD: &str = "pill-head";

/// In a mirror found broken: cloned afresh, never used again.
const MIRROR_BROKEN: &str = "pill-broken";

/// Where a mirror keeps each `HEAD` it was brought to, so what a sandbox
/// came with is known of, and what a fetch need not bring.
const MIRROR_HEADS: &str = "refs/pill/at";

/// The most of those a mirror keeps: past them it is made anew with the last
/// [`MIRROR_HEADS_KEPT`] alone ([`CacheEntry::thin`]), so it never grows for
/// good.
const MIRROR_HEADS_MOST: usize = 64;
const MIRROR_HEADS_KEPT: usize = 32;

/// How many of the last it keeps instead where it is too large with all of
/// them to be sent ([`SeedLimits::most_bytes`]).
const MIRROR_HEADS_LEAST: usize = 4;

/// Where a mirror notes each commit a sandbox was brought forward from, by an
/// empty file named for it, its time when that was last: a warm base's
/// commit is asked for by every sandbox made from it, long after the forge
/// moved on, so it is kept past newer ones.
const MIRROR_USED: &str = "pill-used";

/// The most of those kept when a mirror is made anew.
const MIRROR_USED_KEPT: usize = 16;

impl CacheEntry {
    /// The cache entry for `seed`, where clones are made in a named folder.
    fn of(limits: &SeedLimits, seed: &Seed) -> Option<CacheEntry> {
        let dir = cache_dir_for(limits.work.as_deref()?)?;
        Some(CacheEntry { dir, key: cache_key(seed) })
    }

    /// Its mirror: a bare repository, its remote's plain address in its
    /// config and never a key. Written by its refresh alone, of which only
    /// one ever runs ([`join_refresh`]).
    fn mirror(&self) -> PathBuf {
        self.dir.join(format!("{}.git", self.key))
    }

    fn mark(&self) -> PathBuf {
        self.mirror().join(MIRROR_HEAD)
    }

    fn tar(&self) -> PathBuf {
        self.dir.join(format!("{}.tar", self.key))
    }

    fn meta(&self) -> PathBuf {
        self.dir.join(format!("{}.meta", self.key))
    }

    /// The mirror cached, if a whole one is.
    fn load(&self) -> Option<Cached> {
        let mirror = self.mirror();
        if self.is_broken() {
            return None;
        }
        let (head, alone) = self.noted()?;
        let age = std::fs::metadata(self.mark()).and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).unwrap_or_default();
        let bytes = size_of(&mirror);
        Some(Cached { head, age, bytes, alone: alone.unwrap_or(bytes) })
    }

    /// What the mirror is noted to hold all of ([`CacheEntry::note_head`]).
    fn noted(&self) -> Option<(HeadRef, Option<u64>)> {
        let text = std::fs::read_to_string(self.mark()).ok()?;
        let mut lines = text.lines();
        if lines.next()? != "pill-seed-mirror v1" {
            return None;
        }
        let head = head_noted(&mut lines)?;
        Some((head, lines.next().and_then(|line| line.strip_prefix("alone ")?.trim().parse().ok())))
    }

    /// Whether the mirror is there, and at `head`.
    fn is_at(&self, head: &HeadRef) -> bool {
        self.noted().is_some_and(|(at, _)| at == *head)
    }

    /// How many commits the mirror was brought to since it was cloned.
    fn heads_kept(&self) -> usize {
        std::fs::read_dir(self.mirror().join(MIRROR_HEADS)).map_or(0, |entries| entries.count())
    }

    /// Notes that a sandbox was brought forward from `oid` now
    /// ([`MIRROR_USED`]). Only a hint: lost, that commit is asked of the forge.
    fn note_used(&self, oid: &str) {
        let used = self.mirror().join(MIRROR_USED);
        if !is_oid(oid) || !self.mark().exists() {
            return;
        }
        let _ = std::fs::create_dir(&used);
        if let Ok(file) = std::fs::File::create(used.join(oid)) {
            let _ = file.set_modified(std::time::SystemTime::now());
        }
    }

    /// Makes the mirror anew from itself, asking the forge nothing: its `HEAD`
    /// (`cached`'s), the last `most` commits it was brought to, and the last a
    /// sandbox was brought forward from ([`MIRROR_USED`]), and nothing else.
    /// Whole before it takes the place of the one there, as a clone's is
    /// ([`CacheEntry::promote`]), and as old as that was. Run by its refresh
    /// alone, in `scratch`, `within` its time. Err: that one is left as it is.
    async fn thin(&self, limits: &SeedLimits, scratch: &Path, cached: &Cached, most: usize, (within, spell): (Duration, Spell)) -> Result<(), String> {
        let mirror = self.mirror();
        let failed = |e: std::io::Error| format!("making its mirror anew: {e}");
        // Newest first.
        let named = |dir: PathBuf| {
            let mut oids: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.file_name().into_string().ok().filter(|name| is_oid(name))?)))
                .collect();
            oids.sort_by(|a, b| b.cmp(a));
            oids
        };
        let brought = named(mirror.join(MIRROR_HEADS));
        // The commit it was cloned at is its branch's still, and in no other
        // note: only what it is known to hold is asked of it.
        let first = read_bare_head(&mirror).map(|head| head.oid);
        let used: Vec<_> = named(mirror.join(MIRROR_USED)).into_iter().filter(|(_, oid)| first.as_ref() == Some(oid) || brought.iter().any(|(_, at)| at == oid)).take(MIRROR_USED_KEPT).collect();
        let mut kept: std::collections::BTreeMap<String, std::time::SystemTime> = brought.into_iter().take(most).map(|(at, oid)| (oid, at)).collect();
        for (at, oid) in &used {
            kept.entry(oid.clone()).or_insert(*at);
        }
        kept.entry(cached.head.oid.clone()).or_insert_with(std::time::SystemTime::now);

        let half = self.dir.join(format!("{}.git.tmp-{}", self.key, crate::keys::random_hex(6)?));
        let made = async {
            bare_of(&mirror, &half, &cached.head, |oid| kept.contains_key(oid)).map_err(failed)?;
            set_mode(&half, 0o700)?;
            pack_into(limits, scratch, &mirror, &half, kept.keys(), (within, spell)).await.map_err(String::from)?;
            for dir in [MIRROR_HEADS, MIRROR_USED] {
                std::fs::create_dir_all(half.join(dir)).map_err(failed)?;
            }
            let put = |path: PathBuf, text: &str, at: std::time::SystemTime| std::fs::write(&path, text).and_then(|()| std::fs::File::options().write(true).open(&path)?.set_modified(at)).map_err(failed);
            for (oid, at) in &kept {
                put(half.join(MIRROR_HEADS).join(oid), &format!("{oid}\n"), *at)?;
            }
            for (at, oid) in &used {
                put(half.join(MIRROR_USED).join(oid), "", *at)?;
            }
            // Not found current by this: as old as it was.
            let found = std::fs::metadata(self.mark()).and_then(|m| m.modified()).map_err(failed)?;
            CacheEntry::note_head(&half, &cached.head, cached.alone)?;
            std::fs::File::options().write(true).open(half.join(MIRROR_HEAD)).and_then(|mark| mark.set_modified(found)).map_err(failed)?;
            let_go(&mirror);
            std::fs::rename(&half, &mirror).map_err(failed)
        }
        .await;
        if made.is_err() {
            let _ = std::fs::remove_dir_all(&half);
        }
        made
    }

    /// Notes that the mirror holds all of `head` now, just found so at its
    /// forge; `alone`: [`Cached::alone`].
    fn note_head(mirror: &Path, head: &HeadRef, alone: u64) -> Result<(), String> {
        let tmp = mirror.join(format!("{MIRROR_HEAD}.tmp"));
        let _ = std::fs::remove_file(&tmp);
        let said = format!("pill-seed-mirror v1\noid {}\nsymref {}\nalone {alone}\n", head.oid, head.symref.as_deref().unwrap_or("-"));
        write_private(&tmp, &said, 0o600).and_then(|()| sync(&tmp)).and_then(|()| std::fs::rename(&tmp, mirror.join(MIRROR_HEAD)).map_err(|e| format!("noting its mirror's HEAD: {e}")))
    }

    /// Notes the mirror as broken. Never deleted here: its refresh may be at
    /// it, and is the one to.
    fn note_broken(&self) {
        let _ = std::fs::write(self.mirror().join(MIRROR_BROKEN), "");
    }

    /// Whether the mirror there was found broken ([`CacheEntry::note_broken`]).
    fn is_broken(&self) -> bool {
        self.mirror().join(MIRROR_BROKEN).exists()
    }

    /// Makes the clone just made, `cloned`, the mirror, in place of the one
    /// there: its objects linked, whole before it is named.
    async fn promote(&self, cloned: &Cloned, head: &HeadRef) -> Result<(), String> {
        private_folder(&self.dir)?;
        let tmp = self.dir.join(format!("{}.git.tmp-{}", self.key, crate::keys::random_hex(6)?));
        let (from, half, to, head) = (cloned.bare.clone(), tmp.clone(), self.mirror(), head.clone());
        let made = tokio::task::spawn_blocking(move || {
            let made = copy_repo(&from, &half).map_err(|e| format!("caching its clone: {e}")).and_then(|()| CacheEntry::note_head(&half, &head, size_of(&half))).and_then(|()| {
                let_go(&to);
                std::fs::rename(&half, &to).map_err(|e| format!("caching its clone: {e}"))
            });
            if made.is_err() {
                let _ = std::fs::remove_dir_all(&half);
            }
            made
        });
        made.await.unwrap_or_else(|e| {
            let _ = std::fs::remove_dir_all(&tmp);
            Err(format!("caching its clone: {e}"))
        })?;
        self.made_current(&cloned.head).await;
        Ok(())
    }

    /// The mirror was just brought to `head`: the tarball of another is let
    /// go, and the cache kept within its size.
    async fn made_current(&self, head: &std::sync::OnceLock<HeadRef>) {
        let (me, head) = (self.clone(), head.get().cloned());
        // Off the hub's async workers: every mirror may be walked.
        let done = tokio::task::spawn_blocking(move || {
            if head.is_none_or(|head| me.load_tar(&head).is_none()) {
                me.evict_tar();
            }
            prune_cache(&me.dir, CACHE_MAX_BYTES, Some(&me.key), false);
        });
        if let Err(e) = done.await {
            eprintln!("pill-hub: the cache of clones could not be kept within its size: {e}");
        }
    }

    /// Gives `cloned` the mirror as it is now, `cached`: a copy of its own,
    /// its objects linked, so neither a prune nor the next refresh takes
    /// anything from under those that send it.
    async fn snapshot(&self, cached: &Cached, cloned: &Cloned) -> Result<(), ServeFail> {
        self.copy_to(cached, cloned).await.map_err(|e| ServeFail::of(&e))
    }

    /// [`CacheEntry::snapshot`], saying why it could not.
    async fn copy_to(&self, cached: &Cached, cloned: &Cloned) -> std::io::Result<()> {
        let (from, to) = (self.mirror(), cloned.bare.clone());
        let copied = tokio::task::spawn_blocking(move || {
            let _ = std::fs::remove_dir_all(&to);
            copy_repo(&from, &to)
        });
        copied.await.unwrap_or_else(|e| Err(std::io::Error::other(e)))?;
        let _ = cloned.head.set(cached.head.clone());
        let _ = cloned.alone.set(cached.alone);
        Ok(())
    }

    /// The tarball cached of `head`, if a whole one is: its description, and
    /// a file of the size it says.
    fn load_tar(&self, head: &HeadRef) -> Option<CachedTar> {
        let text = std::fs::read_to_string(self.meta()).ok()?;
        let mut lines = text.lines();
        if lines.next()? != "pill-seed-cache v2" || head_noted(&mut lines)? != *head {
            return None;
        }
        let bytes: u64 = lines.next()?.strip_prefix("bytes ")?.trim().parse().ok()?;
        let sha256 = lines.next()?.strip_prefix("sha256 ")?.trim().to_ascii_lowercase();
        if bytes == 0 || sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let on_disk = std::fs::metadata(self.tar()).ok().filter(|m| m.is_file()).map(|m| m.len())?;
        (on_disk == bytes).then_some(CachedTar { bytes, sha256 })
    }

    /// Puts the cached tarball where `cloned` sends it from, held in its own
    /// folder first, so pruning the cache meanwhile never takes it away, and
    /// once it is found whole: its size and digest as described.
    async fn serve(&self, tar: &CachedTar, cloned: &Cloned) -> Result<(), ServeFail> {
        let pin = cloned.dir.join("cached.tar");
        let _ = std::fs::remove_file(&pin);
        if std::fs::hard_link(self.tar(), &pin).is_err() {
            std::fs::copy(self.tar(), &pin).map_err(|e| ServeFail::of(&e))?;
            set_mode(&pin, 0o600).map_err(|_| ServeFail::Local)?;
        }
        let whole = match digest(pin.clone()).await {
            Ok((bytes, sha256)) => bytes == tar.bytes && sha256 == tar.sha256,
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

    /// Puts `packed` in the cache as `head`'s tarball, beside its mirror, and
    /// only while that is there and at `head`: the old one's
    /// description gone first, the tarball then its description (with the
    /// tarball's size and digest) each written whole and to disk before they
    /// are named, only the hub's user's. Then the cache is kept within its
    /// size. Off the hub's async workers, and to its end though this is let go.
    async fn publish_tar(&self, packed: &Path, head: &HeadRef) -> Result<(), String> {
        let (me, slot, packed, head) = (self.clone(), cache_slot(&self.dir, &self.key), packed.to_path_buf(), head.clone());
        let done = tokio::task::spawn_blocking(move || me.publish_tar_now(&slot, &packed, &head, || {}));
        done.await.unwrap_or_else(|e| Err(format!("caching its clone: {e}")))
    }

    /// [`CacheEntry::publish_tar`], one at a time for a repository (`slot`).
    /// The mirror may go (its forge refused it) or move on at any moment of
    /// it: it is looked at again after each file is named, and what was put
    /// there taken out again. Whoever lets a mirror go, or moves it on, does
    /// so before it lets go of the tarball: one of the two always finds it.
    /// `meanwhile` runs just before each look: for tests.
    fn publish_tar_now(&self, slot: &KeySlot, packed: &Path, head: &HeadRef, meanwhile: impl Fn()) -> Result<(), String> {
        let _turn = slot.publishing.lock().unwrap_or_else(|e| e.into_inner());
        if !self.is_at(head) {
            return Ok(());
        }
        let (bytes, sha256) = digest_now(packed).map_err(|e| format!("its clone could not be read to cache it: {e}"))?;
        let put = || -> Result<bool, String> {
            let _ = std::fs::remove_file(self.meta());
            let half = self.dir.join(format!("{}.tar.tmp-{}", self.key, crate::keys::random_hex(6)?));
            put_whole(packed, &half, &self.tar()).inspect_err(|_| drop(std::fs::remove_file(&half)))?;
            meanwhile();
            if !self.is_at(head) {
                return Ok(false);
            }
            let meta = format!("pill-seed-cache v2\noid {}\nsymref {}\nbytes {bytes}\nsha256 {sha256}\n", head.oid, head.symref.as_deref().unwrap_or("-"));
            let half = self.dir.join(format!("{}.meta.tmp-{}", self.key, crate::keys::random_hex(6)?));
            let named = write_private(&half, &meta, 0o600).and_then(|()| sync(&half)).and_then(|()| std::fs::rename(&half, self.meta()).map_err(|e| format!("caching its clone: {e}")));
            named.inspect_err(|_| drop(std::fs::remove_file(&half)))?;
            meanwhile();
            Ok(self.is_at(head))
        };
        let kept = put();
        if !matches!(kept, Ok(true)) {
            self.evict_tar();
            return kept.map(|_| ());
        }
        prune_cache(&self.dir, CACHE_MAX_BYTES, Some(&self.key), false);
        Ok(())
    }

    /// Marks the entry current: just found so at its forge.
    fn touch(&self) {
        if let Ok(file) = std::fs::File::options().write(true).open(self.mark()) {
            let _ = file.set_modified(std::time::SystemTime::now());
        }
    }

    fn evict_tar(&self) {
        let _ = std::fs::remove_file(self.meta());
        let _ = std::fs::remove_file(self.tar());
    }

    fn evict(&self) {
        let_go(&self.mirror());
        self.evict_tar();
    }
}

/// The cache's note of which clone an account's or profile's key last reached
/// a repository with ([`Principal`]): the name of its entry, never the key.
/// What was cloned with a key is found by it alone while that key's own
/// machine is away and cannot be asked. Written only once the forge answered
/// to that one's key, gone once either refuses it, and read for
/// [`CACHE_STALE_MAX`]: another's key, though it be the same, never makes it
/// last longer. An account or profile moved to another machine, login, host
/// or folder is another's: it never finds what it reached before.
struct WhoseClone {
    dir: PathBuf,
    name: String,
}

impl WhoseClone {
    /// The note for `seed`'s own account or profile, where a machine was
    /// asked for its key.
    fn of(limits: &SeedLimits, seed: &Seed) -> Option<WhoseClone> {
        use sha2::{Digest, Sha256};
        let Principal { profile, cli } = seed.asked.who()?;
        let dir = cache_dir_for(limits.work.as_deref()?)?;
        // Each with every field, empty for one there is none of: none is
        // ever taken for another's.
        let profile = profile.as_ref().map_or([""; 6], |ask| [ask.profile.as_str(), &ask.integration_id, &ask.slug, ask.node.as_str(), &ask.host, &ask.login]);
        let cli = cli.as_ref().map_or([""; 5], |ask| [ask.account.as_str(), ask.node.as_str(), &ask.program, &ask.host, &ask.login]);
        let mut hash = Sha256::new();
        for field in ["pill-sandbox-seed-whose-v1", &seed.url, &seed.user].into_iter().chain(profile).chain(cli) {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field.as_bytes());
        }
        Some(WhoseClone { dir, name: crate::keys::hex(&hash.finalize()) })
    }

    fn path(&self) -> PathBuf {
        self.dir.join(format!("{}.{WHOSE}", self.name))
    }

    /// Notes what a refresh with this one's key found: `cache` as the clone
    /// it reaches, or none any more.
    fn keep(&self, outcome: Option<SlotOutcome>, cache: &CacheEntry) {
        match outcome {
            Some(SlotOutcome::Verified { .. }) => {
                if let Err(why) = self.point_at(cache) {
                    self.forget();
                    eprintln!("pill-hub: whose a cached clone is could not be noted: {why}");
                }
            }
            Some(SlotOutcome::Refused) => self.forget(),
            Some(SlotOutcome::ForgeFailing | SlotOutcome::KeyAway) | None => {}
        }
    }

    fn point_at(&self, cache: &CacheEntry) -> Result<(), String> {
        let half = self.dir.join(format!("{}.{WHOSE}.tmp-{}", self.name, crate::keys::random_hex(6)?));
        let named = write_private(&half, &format!("{WHOSE_FIRST}\nkey {}\n", cache.key), 0o600).and_then(|()| sync(&half)).and_then(|()| std::fs::rename(&half, self.path()).map_err(|e| format!("{}: {e}", self.path().display())));
        named.inspect_err(|_| drop(std::fs::remove_file(&half)))
    }

    fn forget(&self) {
        let _ = std::fs::remove_file(self.path());
    }

    /// The entry noted, where that was within [`CACHE_STALE_MAX`].
    fn entry(&self) -> Option<CacheEntry> {
        let path = self.path();
        let age = std::fs::metadata(&path).ok()?.modified().ok()?.elapsed().ok()?;
        let text = std::fs::read_to_string(&path).ok()?;
        let mut lines = text.lines();
        let key = (lines.next()? == WHOSE_FIRST).then(|| lines.next()?.strip_prefix("key ")).flatten()?;
        (age <= CACHE_STALE_MAX && is_entry_name(key)).then(|| CacheEntry { dir: self.dir.clone(), key: key.to_owned() })
    }
}

/// The ending of a [`WhoseClone`]'s name, and its first line.
const WHOSE: &str = "whose";
const WHOSE_FIRST: &str = "pill-seed-whose v1";

/// Whether `name` is one the cache gives its entries ([`cache_key`]).
fn is_entry_name(name: &str) -> bool {
    name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The `HEAD` the next two lines of a description name.
fn head_noted<'a>(lines: &mut impl Iterator<Item = &'a str>) -> Option<HeadRef> {
    let oid = lines.next()?.strip_prefix("oid ")?.trim().to_owned();
    let symref = match lines.next()?.strip_prefix("symref ")?.trim() {
        "-" => None,
        name if is_ref_name(name) => Some(name.to_owned()),
        _ => return None,
    };
    is_oid(&oid).then_some(HeadRef { oid, symref })
}

/// Deletes a folder of the cache's, moved aside whole first: it is there
/// whole, or not at all. What is left aside goes as the hub starts.
fn let_go(path: &Path) {
    let Some(name) = path.file_name().map(|name| name.to_string_lossy().into_owned()) else { return };
    let aside = path.with_file_name(format!("{name}.gone-{}", crate::keys::random_hex(6).unwrap_or_default()));
    let at = if std::fs::rename(path, &aside).is_ok() { aside.as_path() } else { path };
    let _ = std::fs::remove_dir_all(at);
}

/// Copies the bare repository `from` to `to`, only the hub's user's: its
/// objects linked (Git never changes one, only adds and deletes), else
/// copied; the rest copied, but the hub's own notes, hooks, locks and what
/// Git half wrote.
fn copy_repo(from: &Path, to: &Path) -> std::io::Result<()> {
    fn copy(from: &Path, to: &Path, objects: bool) -> std::io::Result<()> {
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let name = entry.file_name();
            let said = name.to_string_lossy();
            if said.starts_with("tmp_") || said.ends_with(".lock") {
                continue;
            }
            let (at, into) = (entry.path(), to.join(&name));
            if entry.file_type()?.is_dir() {
                std::fs::create_dir(&into)?;
                copy(&at, &into, objects)?;
            } else if !objects || std::fs::hard_link(&at, &into).is_err() {
                std::fs::copy(&at, &into)?;
            }
        }
        Ok(())
    }
    std::fs::create_dir(to)?;
    set_mode(to, 0o700).map_err(std::io::Error::other)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let said = name.to_string_lossy();
        if said.starts_with("pill-") || said.ends_with(".lock") || matches!(&*said, "hooks" | "logs" | "FETCH_HEAD") {
            continue;
        }
        let (at, into) = (entry.path(), to.join(&name));
        if entry.file_type()?.is_dir() {
            std::fs::create_dir(&into)?;
            copy(&at, &into, said == "objects")?;
        } else {
            std::fs::copy(&at, &into)?;
        }
    }
    Ok(())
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
/// entries first (a mirror and its tarball together), and none older than
/// [`CACHE_MAX_AGE`]; never `keep`, nor
/// one a seeding holds or waits on now ([`live_keys`]). A tarball whose mirror
/// is gone goes, as does a mirror found broken; one of those kept for now
/// counts all the same. A note of whose a clone is ([`WhoseClone`]) goes with
/// that clone, or once it is too old to be read. With `all` (the hub
/// starting, nothing being written), what is not a whole entry goes too: a
/// half-written file, a mirror never finished, a tarball without
/// its description, one an older hub kept, anything else.
fn prune_cache(dir: &Path, most: u64, keep: Option<&str>, all: bool) {
    prune_cache_while(dir, most, keep, all, || ());
}

/// [`prune_cache`]; `meanwhile` is called once what is there is known, before
/// any goes for its age or its size (a test has one begun then).
fn prune_cache_while(dir: &Path, most: u64, keep: Option<&str>, all: bool, meanwhile: impl Fn()) {
    use std::collections::HashMap;
    #[derive(Default)]
    struct Kept {
        /// When its mirror was last current, where that is whole.
        mirror: Option<std::time::SystemTime>,
        tar: Option<u64>,
        meta: bool,
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let live = live_keys(dir);
    let kept = |key: &str| keep == Some(key) || live.contains(key);
    let mut found: HashMap<String, Kept> = HashMap::new();
    let mut whose: Vec<WhoseClone> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let meta = entry.metadata().ok();
        let is_file = meta.as_ref().is_some_and(|m| m.is_file());
        let ours = name.rsplit_once('.').filter(|(key, ext)| is_entry_name(key) && if *ext == "git" { !is_file } else { matches!(*ext, "tar" | "meta" | WHOSE) && is_file });
        match ours {
            Some((key, "git")) => {
                let whole = !path.join(MIRROR_BROKEN).exists();
                found.entry(key.to_owned()).or_default().mirror = std::fs::metadata(path.join(MIRROR_HEAD)).and_then(|m| m.modified()).ok().filter(|_| whole);
            }
            Some((name, WHOSE)) => whose.push(WhoseClone { dir: dir.to_path_buf(), name: name.to_owned() }),
            Some((key, "tar")) => found.entry(key.to_owned()).or_default().tar = meta.map(|m| m.len()),
            Some((key, _)) => found.entry(key.to_owned()).or_default().meta = true,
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
    meanwhile();
    let entry = |key: &str| CacheEntry { dir: dir.to_path_buf(), key: key.to_owned() };
    let mut whole: Vec<(String, u64, std::time::SystemTime)> = Vec::new();
    for (key, is) in found {
        let Some(at) = is.mirror else {
            // Looked at again: one may have been begun since.
            if !kept(&key) && !live_keys(dir).contains(&key) {
                entry(&key).evict();
            } else {
                whole.push((key.clone(), size_of(&entry(&key).mirror()) + is.tar.unwrap_or_default(), std::time::SystemTime::now()));
            }
            continue;
        };
        if at.elapsed().is_ok_and(|age| age > CACHE_MAX_AGE) && !kept(&key) && !live_keys(dir).contains(&key) {
            entry(&key).evict();
            continue;
        }
        let mut tar = is.tar.unwrap_or_default();
        if all && is.tar.is_some() != is.meta && !kept(&key) {
            entry(&key).evict_tar();
            tar = 0;
        }
        let bytes = size_of(&entry(&key).mirror()) + tar;
        whole.push((key, bytes, at));
    }
    let mut total: u64 = whole.iter().map(|(_, bytes, _)| *bytes).sum();
    whole.sort_by_key(|(_, _, at)| *at);
    for (key, bytes, _) in whole {
        if total <= most {
            break;
        }
        // Looked at again here too: whatever began since is never pruned.
        if kept(&key) || live_keys(dir).contains(&key) {
            continue;
        }
        entry(&key).evict();
        total = total.saturating_sub(bytes);
    }
    for note in whose {
        // One whose mirror a refresh is putting in place now is kept.
        if note.entry().is_none_or(|of| !of.mirror().exists() && !kept(&of.key) && !live_keys(dir).contains(&of.key)) {
            note.forget();
        }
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

/// What a time that ran out was, for [`out_of_time`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spell {
    /// A limit of its own: what ran past it is slow.
    Limit,
    /// Only what was left to the one named: no limit, and nothing of how
    /// slow it was.
    Left(&'static str),
}

/// `what` not done `within` its time, said as what that time was
/// (`spell`), with "timed out", as [`SEEDING_TIMED_OUT`] is.
fn out_of_time(what: &str, within: Duration, spell: Spell) -> String {
    match (within.as_secs(), spell) {
        (0, Spell::Limit) => format!("{what} took longer than a fraction of a second (timed out)"),
        (secs, Spell::Limit) => format!("{what} took longer than {secs} s (timed out)"),
        (0, Spell::Left(whose)) => format!("{what} was not done in the fraction of a second {whose} had left (timed out)"),
        (secs, Spell::Left(whose)) => format!("{what} was not done in the {secs} s {whose} had left (timed out)"),
    }
}

/// What the hub says of a clone, or of the fetch that brings a kept one
/// forward, past a limit of its own ([`Spell::Limit`]), lowercase; packing
/// a clone past its own says the first too. Never the check of its forge's
/// `HEAD`, which takes no longer for a large repository: past its limit the
/// forge is slow or hangs, waited out as its other failures for now are.
const CLONE_TOO_SLOW: &[&str] = &["its clone took longer than", "its fetch took longer than"];

/// Whether `said` (lowercase) is a repository's clone past a limit of its
/// own ([`SeedLimits::clone`]). It cannot be told whether the forge is slow
/// for now or the repository always too slow to clone: so a sandbox start
/// that failed so is tried again, but only a few times (`crate::runner`'s
/// recovery), never until its message's time to live as one that ran out of
/// what its seeding had left is ([`Spell::Left`], [`SEEDING_TIMED_OUT`]). It
/// stays the hub's failure ([`SeedFailKind::Hub`]): the hub clones, so no
/// other provider would be any faster.
pub(crate) fn says_clone_too_slow(said: &str) -> bool {
    CLONE_TOO_SLOW.iter().any(|words| said.contains(words))
}

/// Runs a command on the hub in a process group of its own, for at most
/// `within` (`spell`: what that is): every process it started (Git's
/// helpers, `tar`'s) is killed when it ends, runs out of time or is let go,
/// so none outlives it. Out of time is said by [`out_of_time`].
async fn run_within(mut command: tokio::process::Command, within: Duration, spell: Spell, what: &str) -> Result<std::process::Output, RunFail> {
    #[cfg(unix)]
    command.process_group(0);
    command.kill_on_drop(true);
    let child = command.spawn().map_err(|e| RunFail::Local(format!("{what} could not be run on the hub: {e}")))?;
    let _group = crate::sandboxes::Group::of(child.id());
    match tokio::time::timeout(within, child.wait_with_output()).await {
        Ok(ran) => ran.map_err(|e| RunFail::Local(format!("{what}: {e}"))),
        Err(_) => Err(RunFail::TimedOut(out_of_time(what, within, spell))),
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
/// cache, and drops what it held. One with no key for its machine being away
/// ([`Asked::Away`]) is sent what that same account's or profile's key was
/// last sent, if recent enough, its forge not asked ([`sent_while_away`]);
/// with none, it is cloned with no key as any other. Seedings of one
/// repository at once share one refresh of it ([`join_refresh`]): `within`
/// bounds how long this one waits, never the refresh. Where that is less than a clone may take
/// ([`SeedLimits::clone`]), running out of it is said as the time this
/// seeding had left. With no named folder nothing is cached or shared:
/// `within` bounds the clone itself, and its first try running out of it is
/// said as a limit, however short.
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

/// `cause`: why its forge is not what was asked, and what that said.
fn said_stale(seed: &Seed, cached: &Cached, cause: &str) {
    eprintln!("pill-hub: using cached seed for {} (age {}s) {cause}", seed.url, cached.age.as_secs());
}

async fn clone_on_hub_with(seed: &Seed, limits: &SeedLimits, within: Duration, retry: Retry) -> Result<std::sync::Arc<Cloned>, String> {
    let now = tokio::time::Instant::now();
    let came = limits.came(now);
    let deadline = now + within;
    let Some(cache) = CacheEntry::of(limits, seed) else {
        let cloned = Cloned::new(limits, None)?;
        fresh_clone(seed, limits, &cloned, deadline, retry).await.map_err(CloneFail::into_message)?;
        return Ok(std::sync::Arc::new(cloned));
    };
    let whose = WhoseClone::of(limits, seed);
    match (&seed.asked, &whose) {
        (Asked::Away(_), Some(whose)) if seed.token.is_none() => {
            if let Some(cloned) = sent_while_away(seed, limits, whose, deadline, retry).await {
                return Ok(cloned);
            }
        }
        (Asked::Refused(_), Some(whose)) => whose.forget(),
        _ => {}
    }
    // Another's refresh, with the same key: this one's too.
    let keep = |outcome| {
        if let (Asked::Given(_), Some(_), Some(whose)) = (&seed.asked, &seed.token, &whose) {
            whose.keep(outcome, &cache);
        }
    };
    let slot = cache_slot(&cache.dir, &cache.key);
    // Twice at most, but for one that joins those with no key for now: the
    // refresh running as this came may have read the forge too long before;
    // the one after it was begun since.
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Err("seeding ran out of time waiting for its clone (timed out)".into());
        }
        // Never where the mirror was found broken since, by whoever holds a
        // copy of it: another copy may be of the same packs. A refresh makes it anew.
        if let Some((cloned, outcome)) = slot.last_for(came, retry).filter(|_| !cache.is_broken()) {
            keep(outcome);
            return Ok(cloned);
        }
        let mut step = join_refresh(&slot, seed, limits, &cache, retry, Refresh::AskForge);
        let waited = tokio::time::timeout_at(deadline, step.wait_for(|step| matches!(step, Step::Done(_)))).await.map(|done| done.map(|step| step.clone()));
        match waited {
            Ok(Ok(Step::Done(landed))) if landed.answers(came, retry) => {
                keep(landed.outcome);
                return landed.got.map_err(|fail| said_for(seed, &fail));
            }
            Ok(Ok(_)) => {}
            Ok(Err(_)) => return Err("its clone stopped on the hub before it was done".into()),
            Err(_) => {
                let doing = match *step.borrow() {
                    Step::Doing(what) => what,
                    Step::Done(_) => "its clone",
                };
                // Only a wait of a clone's whole time says the clone is slow:
                // a shorter one is what the seeding had left, and no limit.
                let spell = if within < limits.clone { Spell::Left("this seeding") } else { Spell::Limit };
                return Err(out_of_time(doing, within, spell));
            }
        }
    }
}

/// What `whose` key last reached, for `seed`, whose machine is away: where
/// the cache still holds it, recent enough. None: it is to be cloned as with
/// nothing cached. Never read beside a refresh that writes it: this is one
/// of its refreshes ([`Refresh::KeyAway`]), or takes what the one running,
/// with that same key, comes to.
async fn sent_while_away(seed: &Seed, limits: &SeedLimits, whose: &WhoseClone, deadline: tokio::time::Instant, retry: Retry) -> Option<std::sync::Arc<Cloned>> {
    let cache = whose.entry()?;
    cache.load().filter(|cached| cached.stale_ok(limits))?;
    let slot = cache_slot(&cache.dir, &cache.key);
    // Twice at most: one running already, with that key, then this one's own.
    for _ in 0..2 {
        let mut step = join_refresh(&slot, seed, limits, &cache, retry, Refresh::KeyAway);
        let Step::Done(landed) = tokio::time::timeout_at(deadline, step.wait_for(|step| matches!(step, Step::Done(_)))).await.ok()?.ok()?.clone() else { return None };
        match (landed.got, landed.outcome) {
            (Ok(cloned), _) => return Some(cloned),
            (Err(_), Some(SlotOutcome::KeyAway | SlotOutcome::Refused)) => return None,
            // The one running failed: this one's own turn.
            (Err(_), _) => {}
        }
    }
    None
}

/// How a refresh ([`join_refresh`]) goes about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refresh {
    /// The forge is asked, with the seed's key or none ([`check_or_clone`]).
    AskForge,
    /// There is no key to ask with, its machine being away: what is cached
    /// is sent as it is, and nothing asked or changed ([`send_stale`]).
    KeyAway,
}

/// How many repositories are fetched ahead at once for one sandbox.
const AHEAD_AT_ONCE: usize = 8;

/// What was fetched ahead of a seeding ([`fetch_ahead`]), for it to find
/// until this is dropped: each repository's slot, and its clone.
#[derive(Default)]
pub struct Ahead {
    _held: Vec<(std::sync::Arc<KeySlot>, std::sync::Arc<Cloned>)>,
}

/// Has the hub's copy of each of `seeds` brought to its forge's `HEAD` while
/// the sandbox they are for is still being made: asking the forge takes
/// seconds, most of what a sandbox that has nearly everything already waits
/// for. The seeding with these `limits` ([`SeedLimits::since`]) then takes
/// what this found, or joins it where it is not done. One that fails is left
/// for the seeding to try, and to say. Nothing is done where nothing is cached,
/// nor once the seeding has no time left ([`SeedLimits::total`]).
pub async fn fetch_ahead(seeds: &[Seed], limits: &SeedLimits) -> Ahead {
    use futures_util::StreamExt;
    let each: Vec<_> = seeds
        .iter()
        .map(|seed| async move {
            let cache = CacheEntry::of(limits, seed)?;
            let slot = cache_slot(&cache.dir, &cache.key);
            let cloned = clone_on_hub(seed, limits, limits.clone.min(limits.total)).await.ok()?;
            Some((slot, cloned))
        })
        .collect();
    Ahead { _held: futures_util::stream::iter(each).buffer_unordered(AHEAD_AT_ONCE).filter_map(std::future::ready).collect().await }
}

/// The refresh of `cache` running now, else one begun now: a task of its
/// own, with a clone's whole time ([`SeedLimits::clone`]) whoever began it
/// and however little time they had left. It goes on when they stop
/// waiting, so what it clones is cached for whoever comes next: a clone
/// longer than some seedings have left never keeps the cache behind for all.
fn join_refresh(slot: &std::sync::Arc<KeySlot>, seed: &Seed, limits: &SeedLimits, cache: &CacheEntry, retry: Retry, how: Refresh) -> tokio::sync::watch::Receiver<Step> {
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
        let landed = refresh(&seed, &limits, &cache, retry, how, &says).await;
        // Never one sent with its key's machine away: the forge was not asked.
        if how == Refresh::AskForge {
            hold.0.landed(&landed);
        }
        // Let go before it is said: one that finds it too old begins another.
        drop(hold);
        says.send_replace(Step::Done(landed));
    });
    step
}

/// One refresh, by [`join_refresh`]'s task.
async fn refresh(seed: &Seed, limits: &SeedLimits, cache: &CacheEntry, retry: Retry, how: Refresh, says: &tokio::sync::watch::Sender<Step>) -> Landed {
    let started = tokio::time::Instant::now();
    let cloned = match Cloned::new(limits, Some(cache)) {
        Ok(cloned) => cloned,
        Err(why) => return Landed { got: Err(SharedFail::Raw(why)), outcome: (how == Refresh::KeyAway).then_some(SlotOutcome::KeyAway), started },
    };
    let (got, outcome) = match how {
        Refresh::AskForge => check_or_clone(seed, limits, cache, &cloned, started + limits.clone, retry, says).await,
        Refresh::KeyAway => (send_stale(seed, limits, cache, &cloned).await, Some(SlotOutcome::KeyAway)),
    };
    // Here too, for a refresh no seeding waits for any more.
    if let (Asked::Given(_), Some(_), Some(whose)) = (&seed.asked, &seed.token, WhoseClone::of(limits, seed)) {
        whose.keep(outcome, cache);
    }
    Landed { got: got.map(|()| std::sync::Arc::new(cloned)), outcome, started }
}

/// What is cached sent as it is, if recent enough, its forge not asked. An
/// entry that cannot be read is left for a refresh with a key to drop.
async fn send_stale(seed: &Seed, limits: &SeedLimits, cache: &CacheEntry, cloned: &Cloned) -> Result<(), SharedFail> {
    let none = || SharedFail::Raw("nothing recent enough is cached of it".into());
    let cached = cache.load().filter(|cached| cached.stale_ok(limits)).ok_or_else(none)?;
    if let Err(e) = cache.copy_to(&cached, cloned).await {
        eprintln!("pill-hub: the cached seed for {} could not be sent while its key's machine is away: {e}", seed.url);
        return Err(none());
    }
    said_stale(seed, &cached, &format!("with its forge not asked, its key's machine being away: {}", redact_secret(seed.token_note.as_deref().unwrap_or("no key"), &[])));
    Ok(())
}

/// What is cached sent where its forge's `HEAD` is the same, else cloned
/// (and cached) afresh, else (the forge failing for a while, never the hub
/// out of time to clone) what is cached sent if recent enough. What came of
/// it, and what it found of the forge. Run by one refresh at a time
/// ([`join_refresh`]), which says to `says` what it does.
async fn check_or_clone(seed: &Seed, limits: &SeedLimits, cache: &CacheEntry, cloned: &Cloned, deadline: tokio::time::Instant, retry: Retry, says: &tokio::sync::watch::Sender<Step>) -> (Result<(), SharedFail>, Option<SlotOutcome>) {
    let Some(mut cached) = cache.load() else {
        // Nothing cached: cloned, and cached where its `HEAD` is known.
        return match clone_into_cache(seed, limits, cache, cloned, deadline, retry).await {
            Ok(outcome) => (Ok(()), outcome),
            Err(CloneFail::Other(why)) => (Err(SharedFail::Raw(why)), None),
            Err(CloneFail::Git(fail)) if fail.kind == GitFailKind::Transient => {
                (Err(fail.shared), fail.shareable.then_some(SlotOutcome::ForgeFailing))
            }
            Err(CloneFail::Git(fail)) => {
                let refused = fail.kind == GitFailKind::Refused;
                if refused {
                    cache.evict();
                }
                (Err(fail.shared), refused.then_some(SlotOutcome::Refused))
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
            let head = parse_ls_remote(&String::from_utf8_lossy(&out));
            let mut within = cached.bytes <= limits.most_bytes;
            let mut fetch_failed = None;
            // Room made in it here first where it keeps too much, never by
            // bringing all of it over the line again.
            let full = head.as_ref().is_some_and(|head| *head != cached.head) && cache.heads_kept() >= MIRROR_HEADS_MOST;
            if head.is_some() && (full || !within) && cache.heads_kept() > 0 {
                says.send_replace(Step::Doing("making room in its mirror"));
                let left = deadline.saturating_duration_since(tokio::time::Instant::now());
                let time = if left < PACK_WITHIN { (left, Spell::Left("its refresh")) } else { (PACK_WITHIN, Spell::Limit) };
                match cache.thin(limits, &cloned.dir, &cached, if within { MIRROR_HEADS_KEPT } else { MIRROR_HEADS_LEAST }, time).await {
                    Ok(()) => {
                        cached.bytes = size_of(&cache.mirror());
                        within = cached.bytes <= limits.most_bytes;
                    }
                    Err(why) => eprintln!("pill-hub: the hub's copy of {} keeps too much and could not be made anew, so it is cloned afresh: {why}", seed.url),
                }
            }
            // The mirror brought to it, where it is not there already, and
            // sent from: only what is new is asked of the forge.
            if let Some(head) = head.filter(|head| within && (*head == cached.head || cache.heads_kept() < MIRROR_HEADS_MOST)) {
                let moved = head != cached.head;
                let brought = if moved {
                    says.send_replace(Step::Doing("its fetch"));
                    fetch_into_mirror(seed, limits, cache, cloned, &head, deadline, retry).await
                } else {
                    cache.touch();
                    Ok(())
                };
                match brought {
                    Ok(()) => match cache.snapshot(&Cached { head, ..cached }, cloned).await {
                        Ok(()) => {
                            if moved {
                                cache.made_current(&cloned.head).await;
                            }
                            return (Ok(()), Some(SlotOutcome::Verified { probe_started }));
                        }
                        // Gone or broken: dropped; either way cloned afresh.
                        Err(fail) => cache.evict_if(&fail),
                    },
                    // The forge answered, and what is cached is not what it
                    // has: a fetch the hub had no time for is said, never the
                    // old commit sent for it, here or to those that waited.
                    Err(fail) if fail.timed_out => return (Err(fail.shared), None),
                    Err(fail) if fail.kind != GitFailKind::Refused || is_refusal(&fail.shared) => fetch_failed = Some(fail),
                    // Neither the forge failing nor its refusal: the mirror
                    // itself, as far as can be told. Never built on again.
                    Err(fail) => {
                        eprintln!("pill-hub: the hub's copy of {} could not be brought forward, so it is cloned afresh: {}", seed.url, fail.why);
                        cache.evict();
                    }
                }
            }
            match fetch_failed {
                Some(fail) => {
                    // Too old to be sent for the forge's failing, and not to
                    // be brought forward: of no more use, and maybe why.
                    if !stale_ok && fail.kind == GitFailKind::Transient {
                        cache.evict();
                    }
                    fail
                }
                None => {
                    // Empty, too large, or not whole: cloned again.
                    says.send_replace(Step::Doing("its clone"));
                    match clone_into_cache(seed, limits, cache, cloned, deadline, retry).await {
                        Ok(outcome) => return (Ok(()), outcome),
                        Err(CloneFail::Other(why)) => return (Err(SharedFail::Raw(why)), None),
                        Err(CloneFail::Git(fail)) if fail.timed_out => return (Err(fail.shared), None),
                        Err(CloneFail::Git(fail)) => fail,
                    }
                }
            }
        }
        Err(fail) => fail,
    };
    match fail.kind {
        GitFailKind::Local => (Err(fail.shared), None),
        GitFailKind::Refused => {
            // Refused: what was cached with this key is no longer sent.
            cache.evict();
            (Err(fail.shared), Some(SlotOutcome::Refused))
        }
        GitFailKind::Transient => {
            // Only the forge's failure answers whoever waited however long,
            // or sends what is cached: the refresh's own deadline says
            // nothing of the forge.
            let found = fail.shareable.then_some(SlotOutcome::ForgeFailing);
            // Read again: one a clone failed after was dropped is not sent.
            if let Some(cached) = cache.load().filter(|cached| cached.stale_ok(limits) && fail.shareable) {
                match cache.snapshot(&cached, cloned).await {
                    Ok(()) => {
                        said_stale(seed, &cached, &format!("after transient forge error: {}", fail.why));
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
            if let Err(why) = cache.promote(cloned, &head).await {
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

/// Clones `seed` into `cloned`'s folder, shallow and bare. Its `HEAD` where
/// it has one.
async fn fresh_clone(seed: &Seed, limits: &SeedLimits, cloned: &Cloned, deadline: tokio::time::Instant, retry: Retry) -> Result<Option<HeadRef>, CloneFail> {
    let bare = &cloned.bare;
    let mut args = ["clone", "--bare", "--depth=1", "--no-local", "--quiet", "--", seed.url.as_str()].map(std::ffi::OsStr::new).to_vec();
    args.push(bare.as_os_str());
    // A part-made clone is never built on.
    let clear = || {
        let _ = std::fs::remove_dir_all(bare);
    };
    let ask = Ask { deadline, cap: None, deadline_is_cap: false };
    run_git(seed, limits, &cloned.dir, &args, "its clone", ask, retry, clear).await.map_err(CloneFail::Git)?;
    let bytes = size_of(bare);
    if bytes > limits.most_bytes {
        return Err(too_large(limits).into());
    }
    let _ = cloned.alone.set(bytes);
    cloned.fresh.store(true, std::sync::atomic::Ordering::Relaxed);
    let head = read_bare_head(bare);
    if let Some(head) = &head {
        let _ = cloned.head.set(head.clone());
    }
    Ok(head)
}

/// What Git is told of a mirror it fetches into, before `fetch`: no cleaning
/// up of its own (what the mirror keeps is kept), and one pack for each
/// fetch, however small.
const MIRROR_FETCH: [&str; 6] = ["-c", "gc.auto=0", "-c", "maintenance.auto=false", "-c", "fetch.unpackLimit=1"];

/// Brings `cache`'s mirror to `head`, the forge's now: that commit alone is
/// asked of the forge, by its id, and only what the commits the mirror keeps
/// do not have comes. With `seed`'s key as a clone's is ([`run_git`]), the
/// address given for the one call: the mirror's config never changes.
async fn fetch_into_mirror(seed: &Seed, limits: &SeedLimits, cache: &CacheEntry, cloned: &Cloned, head: &HeadRef, deadline: tokio::time::Instant, retry: Retry) -> Result<(), GitFail> {
    let mirror = cache.mirror();
    let refspec = format!("+{0}:{MIRROR_HEADS}/{0}", head.oid);
    let mut args = vec![std::ffi::OsStr::new("-C"), mirror.as_os_str()];
    args.extend(MIRROR_FETCH.map(std::ffi::OsStr::new));
    args.extend(["fetch", "--quiet", "--depth=1", "--no-tags", "--", seed.url.as_str(), refspec.as_str()].map(std::ffi::OsStr::new));
    // What a fetch killed part way left: this is the only one there is.
    let clear = || {
        let _ = std::fs::remove_file(mirror.join("shallow.lock"));
        for entry in std::fs::read_dir(mirror.join("objects").join("pack")).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with("tmp_") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    };
    let ask = Ask { deadline, cap: None, deadline_is_cap: false };
    run_git(seed, limits, &cloned.dir, &args, "its fetch", ask, retry, clear).await?;
    let alone = cache.noted().and_then(|(_, alone)| alone).unwrap_or_else(|| size_of(&mirror));
    CacheEntry::note_head(&mirror, head, alone).map_err(|why| GitFail { why: why.clone(), kind: GitFailKind::Refused, shared: SharedFail::Raw(why), shareable: false, timed_out: false })
}

/// Whether Git's failure is the forge's own refusal (of the key, or of the
/// repository), said so: any other that is not for a while
/// ([`is_transient_git_error`]) may be the hub's own repository's. Told by
/// Git's own words alone, never by a seeding's note on its key.
fn is_refusal(fail: &SharedFail) -> bool {
    matches!(fail, SharedFail::Git(said) if says_refused(said))
}

/// `said` in lowercase, with no address in it: a repository named for an
/// error never reads as one.
fn without_addresses(said: &str) -> String {
    let words: Vec<&str> = said.split_whitespace().filter(|word| !word.contains("://")).collect();
    words.join(" ").to_ascii_lowercase()
}

/// Whether `said` holds the forge's own word that the repository is no more
/// where it was asked for: moved (redirects are off), gone, or withheld by
/// law. No refusal of a key ([`says_refused`]): what is cached of it stays.
fn says_gone(said: &str) -> bool {
    const GONE: [&str; 5] = ["301", "307", "308", "410", "451"];
    let said = without_addresses(said);
    said.split("returned error: ").skip(1).any(|code| GONE.contains(&code.split(|c: char| !c.is_ascii_digit()).next().unwrap_or_default()))
}

/// Whether `said` holds the forge's own word that it refuses the key or the
/// repository: not a 403 it says is its rate limit ([`is_rate_limit_error`]).
fn says_refused(said: &str) -> bool {
    let said = without_addresses(said);
    let rate_limited = is_rate_limit_error(&said);
    const REFUSED: &[&str] = &[
        "returned error: 401",
        FORBIDDEN,
        "returned error: 404",
        "authentication failed",
        "invalid username or token",
        "invalid username or password",
        "access denied",
        // As the forge says it alone: a file the hub or the sandbox may not
        // open is `Permission denied` too, and no refusal of the forge's.
        "remote: permission denied",
        "permission denied (publickey",
        "repository not found",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
    ];
    REFUSED.iter().any(|r| said.contains(r) && !(rate_limited && *r == FORBIDDEN))
}

/// The hub's `git`, with no one's settings and redirects off, its home
/// `dir`: given nothing on stdin, what it says kept.
fn hub_git(limits: &SeedLimits, dir: &Path) -> tokio::process::Command {
    let mut git = tokio::process::Command::new(pill_git_confine::resolved(Path::new(&limits.git)));
    git.env_clear()
        .env("PATH", pill_git_confine::search_path())
        // No one's own Git settings, credential helpers or stores.
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["-c", "credential.helper=", "-c", "http.followRedirects=false"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    git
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
        let mut git = hub_git(limits, dir);
        git.args(args);
        if let (Some(token), Some(origin)) = (&seed.token, origin) {
            let _ = std::fs::remove_file(&key);
            write_private(&key, token, 0o600).map_err(local)?;
            git.env("GIT_ASKPASS", &askpass).env("PILL_GIT_KEY", &key).env("PILL_GIT_USER", &seed.user).env("PILL_GIT_ORIGIN", origin);
        }
        let capped = cap.is_some_and(|cap| cap <= left);
        // What is left to a later try is no limit of Git's.
        let spell = if attempt > 1 && !capped { Spell::Left("its last try") } else { Spell::Limit };
        let ran = run_within(git, cap.map_or(left, |cap| left.min(cap)), spell, what).await;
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

/// The most the hub may take to work out what changed since a commit
/// ([`delta_on_hub`]): past it, the whole clone it has already is sent.
const DELTA_WITHIN: Duration = Duration::from_secs(30);

/// What changed in `seed` from `base`, a commit a sandbox has, to `head`,
/// the one `cloned` is of: a Git bundle in a folder of its own.
///
/// Worked out from what the hub has where its mirror was brought to `base`
/// before, as the one the sandbox's warm base was seeded with was: nothing is
/// asked of the forge. Else `base` is asked of the forge by its id, with
/// `seed`'s own key, into a copy of its own: only what
/// it has that `head` does not comes. `base` is what the sandbox said, so it
/// is never more than an id ([`is_oid`]) of what that key may read; and only
/// what `head` is made of goes into the bundle. Err, for whatever reason:
/// the whole clone is to be sent. A forge that refuses it (no such commit
/// any more) says nothing of the repository, so nothing cached is dropped.
async fn delta_on_hub(seed: &Seed, limits: &SeedLimits, cloned: &Cloned, head: &HeadRef, base: &str, until: tokio::time::Instant) -> Result<Cloned, String> {
    // The bundle written here names SHA-1 commits alone.
    if base.len() != 40 || head.oid.len() != 40 {
        return Err("its commits are not named by SHA-1".into());
    }
    let deadline = until.min(tokio::time::Instant::now() + DELTA_WITHIN);
    let left = || deadline.saturating_duration_since(tokio::time::Instant::now());
    let mut delta = Cloned::new(limits, None)?;
    let mut look = hub_git(limits, &delta.dir);
    look.arg("-C").arg(&cloned.bare).args(["cat-file", "-e", &format!("{base}^{{commit}}")]);
    let known = run_within(look, left(), Spell::Limit, "looking for the sandbox's commit").await?.status.success();
    if let Some(cache) = cloned.cache.as_ref().filter(|_| known) {
        cache.note_used(base);
    }
    let bare = if known { cloned.bare.clone() } else { delta.bare.clone() };
    let within = [std::ffi::OsStr::new("-C"), bare.as_os_str()];
    if !known {
        let (from, to) = (cloned.bare.clone(), bare.clone());
        let copied = tokio::task::spawn_blocking(move || copy_repo(&from, &to)).await;
        copied.unwrap_or_else(|e| Err(std::io::Error::other(e))).map_err(|e| format!("a folder for its clone: {e}"))?;
        let mut fetch = within.to_vec();
        fetch.extend(MIRROR_FETCH.map(std::ffi::OsStr::new));
        fetch.extend(["fetch", "--quiet", "--depth=1", "--no-tags", "--", seed.url.as_str(), base].map(std::ffi::OsStr::new));
        let ask = Ask { deadline, cap: None, deadline_is_cap: true };
        run_git(seed, limits, &delta.dir, &fetch, "its fetch of the sandbox's commit", ask, Retry::PROD, || {}).await.map_err(|fail| fail.why)?;
    }
    // Written here, not by `git bundle`: between two shallow commits that
    // leaves out nothing `base` has. `--shallow` does.
    delta.packed = delta.dir.join("delta.bundle");
    let revs = delta.dir.join("revs");
    write_private(&revs, &format!("{}\n^{base}\n", head.oid), 0o600)?;
    write_private(&delta.packed, &format!("# v2 git bundle\n-{base} \n{} HEAD\n\n", head.oid), 0o600)?;
    let unread = |e: std::io::Error| format!("what changed could not be packed: {e}");
    let mut pack = hub_git(limits, &delta.dir);
    pack.args(within)
        .args(["pack-objects", "-q", "--revs", "--thin", "--shallow", "--delta-base-offset", "--stdout"])
        .stdin(std::fs::File::open(&revs).map_err(unread)?)
        .stdout(std::fs::File::options().append(true).open(&delta.packed).map_err(unread)?);
    let packed = run_within(pack, left(), Spell::Limit, "packing what changed").await?;
    if !packed.status.success() {
        // Not where it is the copy made here that failed.
        if known {
            cloned.note_broken();
        }
        return Err(format!("what changed could not be packed: {}", String::from_utf8_lossy(&packed.stderr).trim().chars().take(300).collect::<String>()));
    }
    if std::fs::metadata(&delta.packed).map_err(unread)?.len() >= cloned.alone.get().copied().unwrap_or_else(|| size_of(&cloned.bare)) {
        return Err("what changed is no smaller than all of it".into());
    }
    let _ = std::fs::remove_dir_all(&delta.bare);
    Ok(delta)
}

/// How much smaller a clone must get to be sent compressed, in hundredths
/// of its size: less is not worth the time it takes.
const COMPRESS_LEAST: u64 = 10;

/// `packed` compressed to send, and the ending its name takes for
/// [`CHECKOUT`] to unpack it: by zstd where the sandbox (`zstd`) and the hub
/// both have it, else gzipped at its fastest. None where it is sent as it
/// is: one piece already, or not [`COMPRESS_LEAST`] smaller for it, as most
/// are, since a clone is nearly all Git's packs, compressed already. That
/// is told from a few samples, so such a clone costs no more than those. Nor
/// is one that would take longer than `within`; nothing half made is left.
async fn compressed(cloned: &Cloned, zstd: bool, within: Duration) -> Option<(PathBuf, &'static str)> {
    let deadline = std::time::Instant::now() + within;
    if within.is_zero() {
        return None;
    }
    let packed = cloned.packed.clone();
    let worth = |from: u64, to: u64| to.saturating_mul(100) <= from.saturating_mul(100 - COMPRESS_LEAST);
    let sampled = tokio::task::spawn_blocking(move || sample_gzipped(&packed)).await.ok()?.ok()??;
    if !worth(sampled.0, sampled.1) {
        return None;
    }
    let to = cloned.dir.join(format!("sent-{}", crate::keys::random_hex(6).ok()?));
    let ending = compress(&cloned.packed, &to, zstd, deadline).await;
    let size = |path: &Path| std::fs::metadata(path).map_or(u64::MAX, |m| m.len());
    match ending {
        Some(ending) if worth(size(&cloned.packed), size(&to)) => Some((to, ending)),
        _ => {
            let _ = std::fs::remove_file(&to);
            None
        }
    }
}

/// `from` compressed into `to` by `deadline`, and its ending; None where it
/// could not be, or not in time ([`compressed`]).
async fn compress(from: &Path, to: &Path, zstd: bool, deadline: std::time::Instant) -> Option<&'static str> {
    if zstd {
        let quiet = std::process::Stdio::null;
        let mut run = tokio::process::Command::new("zstd");
        run.args(["-q", "-1", "-T0", "-f", "-o"]).arg(to).arg("--").arg(from).stdin(quiet()).stdout(quiet()).stderr(quiet());
        match run_within(run, deadline.saturating_duration_since(std::time::Instant::now()), Spell::Limit, "compressing its clone").await {
            Ok(out) if out.status.success() => return Some(".tar.zst"),
            // Gzip is slower: no time for it either.
            Err(RunFail::TimedOut(_)) => return None,
            // Not on this hub: gzipped.
            Ok(_) | Err(RunFail::Local(_)) => {}
        }
    }
    // Let go with this: the thread it runs on cannot be ended.
    let wanted = std::sync::Arc::new(());
    let (from, to, still) = (from.to_path_buf(), to.to_path_buf(), std::sync::Arc::downgrade(&wanted));
    let done = tokio::task::spawn_blocking(move || gzip(&from, &to, || still.strong_count() > 0 && std::time::Instant::now() < deadline)).await;
    done.ok()?.ok()?.then_some(".tgz")
}

/// The size of a few samples of `path` spread over it, and what they come
/// to gzipped at its fastest; None for one sent in one piece ([`PIECE`]).
fn sample_gzipped(path: &Path) -> std::io::Result<Option<(u64, u64)>> {
    use std::io::{Read, Seek, SeekFrom, Write};
    const SAMPLES: u64 = 4;
    const SAMPLE: u64 = 256 * 1024;
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len <= PIECE as u64 {
        return Ok(None);
    }
    let (mut read, mut small) = (0, 0);
    for n in 0..SAMPLES {
        file.seek(SeekFrom::Start((len - SAMPLE) / (SAMPLES - 1) * n))?;
        let mut sample = Vec::new();
        (&mut file).take(SAMPLE).read_to_end(&mut sample)?;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&sample)?;
        read += sample.len() as u64;
        small += gz.finish()?.len() as u64;
    }
    Ok(Some((read, small)))
}

/// `from` gzipped into `to`, at its fastest, while `goes_on` says so (asked
/// at every piece read): whether it was done. What it half made is removed.
fn gzip(from: &Path, to: &Path, goes_on: impl Fn() -> bool) -> std::io::Result<bool> {
    use std::io::{Read, Write};
    let write = || {
        let mut from = std::fs::File::open(from)?;
        let mut gz = flate2::write::GzEncoder::new(std::fs::File::create(to)?, flate2::Compression::fast());
        let mut piece = vec![0u8; 256 * 1024];
        while goes_on() {
            match from.read(&mut piece)? {
                0 => return gz.finish().map(|_| true),
                n => gz.write_all(&piece[..n])?,
            }
        }
        Ok(false)
    };
    let done = write();
    if !matches!(done, Ok(true)) {
        let _ = std::fs::remove_file(to);
    }
    done
}

/// How long one step of making a sandbox took: the time it was under way,
/// however many did it at once (several repositories), and however each
/// ended.
#[derive(Debug, Default)]
pub struct Phase(std::sync::Mutex<Vec<(std::time::Instant, std::time::Instant)>>);

/// A step under way, until it is dropped.
pub struct Span<'a>(&'a Phase, std::time::Instant);

impl Phase {
    /// The step begins now.
    pub fn begin(&self) -> Span<'_> {
        Span(self, std::time::Instant::now())
    }

    /// How long it was under way in all, in milliseconds: time two were at
    /// once is counted once.
    pub fn ms(&self) -> u64 {
        let mut spans = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        spans.sort();
        let mut total = Duration::ZERO;
        let mut until: Option<std::time::Instant> = None;
        for (from, to) in spans {
            let from = until.map_or(from, |until| from.max(until));
            total += to.saturating_duration_since(from);
            until = Some(until.map_or(to, |until| until.max(to)));
        }
        total.as_millis() as u64
    }
}

impl Drop for Span<'_> {
    fn drop(&mut self) {
        self.0 .0.lock().unwrap_or_else(|e| e.into_inner()).push((self.1, std::time::Instant::now()));
    }
}

/// How long each step of a seeding took, and whether any repository was
/// there already and sent only what changed, if anything ([`UPDATE`]).
#[derive(Debug, Default)]
pub struct SeedTimes {
    /// Its workspace made, and what is there already looked at.
    pub prepare: Phase,
    /// On the hub: its forge asked, cloned, or what changed worked out.
    pub clone: Phase,
    /// Of that, what changed worked out ([`delta_on_hub`]).
    pub delta: Phase,
    /// Of that, all of one packed ([`Cloned::pack`]).
    pub pack: Phase,
    /// Sent to the sandbox.
    pub send: Phase,
    /// Checked out there.
    pub checkout: Phase,
    pub delta_hit: std::sync::atomic::AtomicBool,
    /// How many bytes of what changed were sent, for all of those together.
    pub delta_bytes: std::sync::atomic::AtomicU64,
    /// Whether one it came with, or was to come with, was sent whole.
    pub sent_whole: std::sync::atomic::AtomicBool,
    /// The skills it came with that its thread may not have, by the names of
    /// their folders, removed before anything else ([`PREPARE`]).
    pub pruned: std::sync::Mutex<Vec<String>>,
}

/// [`PREPARE`]'s skills, where what a sandbox came with is left alone.
const KEEP_SKILLS: &str = "-";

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
    /// It waited for the hub's bulk uploads, over all providers
    /// ([`crate::sandboxes::BulkWait::Hub`]), until its time was up: another
    /// would keep it waiting as long, and nothing was asked of the sandbox.
    HubBusy,
    /// It waited for its own provider's share of those, held by uploads as
    /// slow as that provider's line ([`crate::sandboxes::BulkWait::Provider`]),
    /// whether or not the hub had another place by then: another provider may
    /// do, and nothing was asked of the sandbox either.
    ShareBusy,
    /// The sandbox (its workspace, what it was sent, its checkout) or the
    /// way to it: a fresh one elsewhere may do.
    Sandbox,
}

impl SeedFailKind {
    /// Whether it only waited for a place to be sent: nothing went, so
    /// nothing is there to remove, and nothing is said against the sandbox or
    /// what it was started from.
    fn is_busy(self) -> bool {
        matches!(self, SeedFailKind::HubBusy | SeedFailKind::ShareBusy)
    }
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

/// `said`, why a script in a sandbox that ended with `code` failed, with its
/// exit added where it was cut off from outside: stopped past its time, or
/// ended by a signal. Those are the exits a sandbox start is tried again for
/// ([`crate::runner::sandbox_says_transient`]), and what says so comes last
/// on stderr, so it is lost where `said` was cut to a length: this is added
/// after that cut. Never beside the plugin's own error (on `out`), which
/// says itself whether it may pass, nor twice.
pub(crate) fn with_cut_exit(said: String, code: Option<i32>, out: &str) -> String {
    let exit = exec_failed(code, "", "");
    if plugin_error(out).is_some() || said.contains(&exit) || !crate::runner::sandbox_says_transient(&exit) {
        return said;
    }
    format!("{said} ({exit})")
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
    /// How long what a sandbox came with is looked at: all its checkouts
    /// together as its workspace is made ([`PREPARE`]), then again one that
    /// could not be told of ([`look_again`]). In whole seconds.
    pub looks: [Duration; 2],
    /// How long what changed in one repository waits, once it is ready, for
    /// what changed in the others, to be sent with it ([`Together`]).
    pub together: Duration,
}

impl SendRetry<'static> {
    pub const PROD: SendRetry<'static> = SendRetry { backoffs: &SEND_BACKOFFS, piece_backoffs: &PIECE_BACKOFFS, looks: LOOKS, together: TOGETHER };
}

/// [`SendRetry::together`]: under what one call to a sandbox takes, so a forge
/// slow with one repository never costs the others more than it spares them.
const TOGETHER: Duration = Duration::from_millis(400);

/// How long what a sandbox came with is looked at ([`SendRetry::PROD`]):
/// each well within the time its call is given ([`PREPARE_WITHIN`],
/// [`LOOK_WITHIN`]). The first shares its call's with the skills taken out
/// before it ([`PREPARE`]), which has the rest of that.
const LOOKS: [Duration; 2] = [Duration::from_secs(25), Duration::from_secs(90)];

/// The most a workspace may take to be made, in all: the skills it may not
/// have taken out, then what it came with looked at ([`LOOKS`]), one after the
/// other in the one call ([`PREPARE`]).
const PREPARE_WITHIN: Duration = Duration::from_secs(60);

/// The most a second look at one checkout may take ([`look_again`]).
const LOOK_WITHIN: Duration = Duration::from_secs(110);

/// The waits before a clone is sent again ([`SendRetry::PROD`]): three
/// attempts in all.
const SEND_BACKOFFS: [Duration; 2] = [Duration::from_millis(500), Duration::from_millis(1500)];

/// The waits before one piece of a clone is sent again
/// ([`SendRetry::PROD`]): four attempts in all.
const PIECE_BACKOFFS: [Duration; 3] = [Duration::from_millis(500), Duration::from_millis(1500), Duration::from_millis(3000)];

/// A seeding past its own deadline. "timed out" is what a sandbox start
/// that may pass is read by (`crate::runner`'s recovery).
const SEEDING_TIMED_OUT: &str = "seeding ran out of time (timed out)";

/// What a clone sent in one call is named, in a folder of its own
/// ([`send_whole`]), as [`CHECKOUT`] and [`UPDATE`] read it.
const STAGED: &str = "clone";

/// Sends `packed` (a clone, or what changed) to the sandbox: the name of its
/// own it was received by, `ending` its end, for [`CHECKOUT`] or [`UPDATE`] to
/// find it. In one call where the sandbox is given archives (`home`,
/// [`Guest::home`]), and in pieces ([`send_in_pieces`]) where that could not
/// be, whatever kept it from it, under another name: nothing of the one that
/// failed is ever read; but not where pieces would fail as it did
/// ([`PluginError::ends_it`]), nor once `until` has passed, waiting for its
/// place among the hub's bulk uploads too ([`bulk_place`]). A clone the hub
/// cannot read is the hub's failure; anything else the sandbox's. Nothing half
/// received is left where it goes on. [`Attempt::Final`] where no other try
/// would do better.
#[allow(clippy::too_many_arguments)]
async fn send(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, seed: &Seed, packed: &Path, n: usize, ending: &str, home: Option<&str>, until: tokio::time::Instant, piece_backoffs: &[Duration]) -> Result<String, Attempt> {
    let named = || crate::keys::random_hex(6).map(|random| format!("repo-{n}-{random}{ending}")).map_err(|why| Attempt::Final(SeedError::hub(why)));
    let out_of_time = || until.saturating_duration_since(tokio::time::Instant::now()).is_zero().then(|| Attempt::Final(SeedError::sandbox(SEEDING_TIMED_OUT.into())));
    if let Some(home) = home {
        if let Some(late) = out_of_time() {
            return Err(late);
        }
        let name = named()?;
        let fail = match send_whole(sandboxes, provider, sandbox, packed, &format!("{home}/seed/{name}"), until).await {
            Ok(Ok(())) => return Ok(name),
            Ok(Err(fail)) => fail,
            Err(busy) => return Err(Attempt::Final(busy)),
        };
        if let Some(late) = out_of_time() {
            return Err(late);
        }
        if fail.ends_it() {
            return Err(Attempt::Final(SeedError::sandbox(format!("its clone could not be sent: {}", fail.said()))));
        }
        let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
        eprintln!("pill-hub: {} could not be sent whole into a thread's sandbox, so it is sent in pieces: {}", seed.url, redact_secret(&fail.message, &hidden));
        if !fail.nothing_unpacked() {
            discard(sandboxes, provider, sandbox, &name).await;
        }
    }
    let name = named()?;
    match send_in_pieces(sandboxes, provider, sandbox, seed, packed, &name, until, PIECE, piece_backoffs).await {
        Ok(()) => Ok(name),
        Err(fail) => {
            if !fail.kind.is_busy() {
                discard(sandboxes, provider, sandbox, &name).await;
            }
            Err(match fail.kind {
                SeedFailKind::Sandbox if fail.why != SEEDING_TIMED_OUT => Attempt::Again(fail),
                _ => Attempt::Final(fail),
            })
        }
    }
}

/// Removes what the sandbox received as `name` ([`DISCARD`]), if it can be.
async fn discard(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, name: &str) {
    let _ = sandboxes.exec_in(provider, sandbox, &["sh", "-c", DISCARD, "pill", name], None, Duration::from_secs(5)).await;
}

/// A place among the hub's bulk uploads ([`crate::sandboxes::BulkUploadLimiter`])
/// for what is sent to `provider`, waited for until `until`. Past that, the
/// seeding is out of time, and which kept it: the hub's uploads to every
/// provider, or those to this one ([`crate::sandboxes::BulkWait`]).
async fn bulk_place(sandboxes: &Sandboxes, provider: &SandboxProvider, until: tokio::time::Instant) -> Result<crate::sandboxes::BulkUploadPermit, SeedError> {
    sandboxes.bulk_uploads().acquire_by(provider.id.as_str(), until).await.map_err(|kept| {
        let kind = match kept {
            crate::sandboxes::BulkWait::Hub => SeedFailKind::HubBusy,
            crate::sandboxes::BulkWait::Provider => SeedFailKind::ShareBusy,
        };
        SeedError { kind, why: SEEDING_TIMED_OUT.into() }
    })
}

/// The turn of a warm base's staging sandbox to be sent a repository larger
/// than one piece ([`crate::sandboxes::BulkUploadLimiter::base_turn`]), waited
/// for until `until`: however slow the lines are that bases are sent over,
/// they have one of the hub's bulk uploads, and threads the others. None
/// where it needs no turn, as for a thread's own sandbox. Past `until`, the
/// hub was busy.
async fn base_turn(sandboxes: &Sandboxes, into: SeedInto, packed: &Path, until: tokio::time::Instant) -> Result<Option<tokio::sync::OwnedSemaphorePermit>, SeedError> {
    if into != SeedInto::Staging || tokio::fs::metadata(packed).await.map_err(unread)?.len() <= PIECE as u64 {
        return Ok(None);
    }
    let turn = tokio::time::timeout_at(until, sandboxes.bulk_uploads().base_turn()).await;
    turn.map(Some).map_err(|_| SeedError { kind: SeedFailKind::HubBusy, why: SEEDING_TIMED_OUT.into() })
}

/// Sends `packed` in one call (v1.7 `upload_tar`), as [`STAGED`] in the folder
/// `dest` of the sandbox: an archive of that one file, as it is, so nothing of
/// a repository (its links, its names) is the plugin's to unpack, but
/// [`CHECKOUT`]'s, as it is for one sent in pieces. One of the hub's bulk
/// uploads ([`bulk_place`]) while it is sent, but where it is no larger than
/// one piece, then given half of what is left until `until` at most: the rest
/// is for the pieces, should it fail. Err: no place came by then, and nothing
/// was sent; within, how it went.
async fn send_whole(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, packed: &Path, dest: &str, until: tokio::time::Instant) -> Result<Result<(), PluginError>, SeedError> {
    let failed = |why: String| PluginError::transport(format!("its clone could not be made an archive: {why}"));
    // In its clone's own folder, removed with it whatever becomes of this.
    let archive = match crate::keys::random_hex(6) {
        Ok(random) => packed.with_file_name(format!("whole-{random}")),
        Err(why) => return Ok(Err(failed(why))),
    };
    let (from, to) = (packed.to_path_buf(), archive.clone());
    let made = tokio::task::spawn_blocking(move || pack_alone(&from, &to)).await.unwrap_or_else(|e| Err(std::io::Error::other(e)));
    // A place only for what there is to send.
    let bulk = match &made {
        Ok(len) if *len > PIECE as u64 => match bulk_place(sandboxes, provider, until).await {
            Ok(place) => Some(place),
            Err(busy) => {
                let _ = tokio::fs::remove_file(&archive).await;
                return Err(busy);
            }
        },
        _ => None,
    };
    let sent = match made {
        // Packed too late to be sent.
        Ok(_) if until <= tokio::time::Instant::now() => Err(PluginError::transport(SEEDING_TIMED_OUT.into())),
        Ok(len) => {
            let within = (until.saturating_duration_since(tokio::time::Instant::now()) / 2).min(crate::sandboxes::upload_budget(len));
            let tar = TarUpload { archive: &archive, dest, compression: TarCompression::None, sha256: None };
            match sandboxes.upload_tar(provider, sandbox, &tar, within).await {
                Ok(done) if done.bytes == len => Ok(()),
                Ok(done) => Err(PluginError::transport(format!("{} of its {len} bytes arrived", done.bytes))),
                Err(fail) => Err(fail),
            }
        }
        Err(e) => Err(failed(e.to_string())),
    };
    drop(bulk);
    let _ = tokio::fs::remove_file(&archive).await;
    Ok(sent)
}

/// Makes `to` an archive of the file `from` alone, as [`STAGED`], for its
/// owner alone to read. Its size.
fn pack_alone(from: &Path, to: &Path) -> std::io::Result<u64> {
    pack_files([(STAGED.to_owned(), from)], to)
}

/// Makes `to` an archive of `files`, each under the name beside it, for its
/// owner alone to read. Its size.
fn pack_files<'a>(files: impl IntoIterator<Item = (String, &'a Path)>, to: &Path) -> std::io::Result<u64> {
    use std::io::Write;
    let mut archive = tar::Builder::new(std::io::BufWriter::with_capacity(256 * 1024, std::fs::File::create(to)?));
    for (name, from) in files {
        let from = std::fs::File::open(from)?;
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_mode(0o600);
        header.set_size(from.metadata()?.len());
        archive.append_data(&mut header, name, from)?;
    }
    archive.into_inner()?.flush()?;
    Ok(std::fs::metadata(to)?.len())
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

/// Sends a packed clone to the sandbox over `exec`'s stdin, as `name`: whole
/// where it is one piece (of `most` bytes), else as `<name>.p000000` and on, a
/// few at once ([`SEND_CONCURRENCY`]), which [`CHECKOUT`] reads in order.
/// Nothing but the clone's own bytes is sent. Each is read only once it may go,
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
///
/// One of the hub's bulk uploads ([`bulk_place`]) from its first piece to its
/// last, but where it is one piece in all.
#[allow(clippy::too_many_arguments)]
async fn send_in_pieces(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, seed: &Seed, packed: &Path, name: &str, until: tokio::time::Instant, most: usize, piece_backoffs: &[Duration]) -> Result<(), SeedError> {
    use futures_util::StreamExt;
    let mut file = tokio::fs::File::open(packed).await.map_err(unread)?;
    let whole = file.metadata().await.map_err(unread)?.len() <= most as u64;
    let _bulk = if whole { None } else { Some(bulk_place(sandboxes, provider, until).await?) };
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
                        Ok((code, out, err)) => format!("its clone could not be sent: {}", with_cut_exit(exec_failed(code, &out, &err), code, &out)),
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
/// All go at once, a few at a time ([`SEED_CONCURRENCY`]), those the
/// thread's work needs ([`Seed::required`]) begun first: one of them that
/// fails (after its tries) ends the seeding at once with why, its key
/// hidden and the repository named, and what the others were doing is let
/// go. One of the others that would fail
/// anywhere (the hub's or its forge's failure) or whose checkout is refused
/// for good is said, its key hidden, and left out; one the sandbox or the
/// way to it failed, or `limits.total` ran out on, ends the seeding with why
/// too, once no required one has failed, so a thread never starts without a
/// repository that is there to be had. A workspace that cannot be
/// made is the sandbox's failure. `times` is told how long each step took.
/// `skills`: the skills the thread is given now, each by the name of its folder
/// in a node's cache. In a sandbox from a warm base with its project's
/// repositories ([`SeedInto::RepoBase`]), those alone are left ([`PREPARE`]);
/// of no matter in any other.
#[allow(clippy::too_many_arguments)]
pub async fn seed(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, workspace: &str, seeds: &[Seed], skills: &[String], limits: &SeedLimits, times: &SeedTimes, into: SeedInto) -> Result<String, SeedError> {
    seed_with(sandboxes, provider, sandbox, workspace, seeds, skills, limits, SendRetry::PROD, times, into).await
}

/// What the sandbox being seeded is, as its seeding needs to know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeedInto {
    /// A thread's, which may hold anything already.
    Thread,
    /// A thread's, just started from a warm base this hub seeded
    /// ([`seed_warm_base`]): no one has worked in it. So its files are not gone
    /// through for anyone's changes ([`look_within`]), and a checkout that is
    /// not as it was seeded all the same is no one's own ([`Found::Own`]):
    /// never left as it came, at an old commit and with its forge not asked,
    /// but replaced. And a repository not in it is one the base lacks.
    RepoBase,
    /// The staging sandbox of a warm base: nothing its forge or the hub only
    /// failed for a while is left out of it, as each sandbox after would be
    /// without.
    Staging,
}

/// What a project's repositories are, and what they are reached with: which
/// warm bases of them may be given its threads
/// ([`crate::sandbox_warm::Warm::repo_base`]). The same for the same project,
/// repositories, folders and accounts alone. Names no key: digests.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RepoScope {
    /// Of the project alone.
    pub project: String,
    /// Of all of it.
    pub all: String,
}

/// The [`RepoScope`] of `project`'s `seeds` as planned ([`seeds_of_for`]),
/// before any key is asked for: whichever its thread needs first, and
/// whoever commits. An account or profile stands for the key it is still to
/// give (its own changes as it signs in again); one kept on the hub is told
/// by its digest. None where there is no repository.
pub fn repo_scope(project: &ProjectId, seeds: &[Seed]) -> Option<RepoScope> {
    use sha2::{Digest, Sha256};
    if seeds.is_empty() {
        return None;
    }
    let digest = |fields: &[&str]| {
        let mut hash = Sha256::new();
        for field in fields {
            hash.update((field.len() as u64).to_be_bytes());
            hash.update(field.as_bytes());
        }
        crate::keys::hex(&hash.finalize())
    };
    let mut repos: Vec<[String; 5]> = seeds
        .iter()
        .map(|seed| {
            let key = seed.token.as_deref().map_or_else(|| "none".to_owned(), |token| digest(&["pill-sandbox-repo-key-v1", token]));
            let cli = seed.cli_account.as_ref().map(|account| digest(&["cli", account.id.as_str(), &account.host, &account.login])).unwrap_or_default();
            let profile = seed.profile_ask.as_ref().map(|ask| digest(&["profile", ask.profile.as_str(), ask.node.as_str(), &ask.host])).unwrap_or_default();
            [seed.dir.clone(), seed.url.clone(), seed.user.clone(), key, format!("{cli}/{profile}")]
        })
        .collect();
    repos.sort();
    let project = digest(&["pill-sandbox-repo-project-v1", project.as_str()]);
    let mut fields = vec!["pill-sandbox-repo-scope-v1", project.as_str()];
    fields.extend(repos.iter().flatten().map(String::as_str));
    Some(RepoScope { all: digest(&fields), project: project.clone() })
}

/// Seeds the staging sandbox of a warm base with a project's repositories
/// ([`seed`]), and readies it to be saved ([`SEAL`]): no person's identity is
/// given any, and no key, received clone or half-made checkout is left. An
/// error for whatever would keep it from being saved: a repository no thread
/// needs that is missing only for a while too ([`SeedInto::Staging`]), or that
/// it would be of no use ([`NOTHING_SPARED`]). `limits`: a warm base's own
/// ([`SeedLimits::for_warm_base`]).
pub async fn seed_warm_base(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, workspace: &str, seeds: &[Seed], limits: &SeedLimits) -> Result<(), String> {
    let nobodys: Vec<Seed> = seeds.iter().map(|seed| Seed { identity: None, ..seed.clone() }).collect();
    let at = seed(sandboxes, provider, sandbox, workspace, &nobodys, &[], limits, &SeedTimes::default(), SeedInto::Staging).await.map_err(|fail| without_url_userinfo(&redact_token(&fail.why)))?;
    seal(sandboxes, provider, sandbox, &at, &nobodys).await
}

/// Runs [`SEAL`] for `seeds` in the workspace `at`. Err([`NOTHING_SPARED`])
/// where each of them is there and has nothing to spare a sandbox; another
/// error where that is so but for those left out, which may be had again soon.
async fn seal(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, at: &str, seeds: &[Seed]) -> Result<(), String> {
    let mut command = vec!["sh", "-c", SEAL, "pill", at];
    command.extend(seeds.iter().flat_map(|seed| [seed.dir.as_str(), seed.url.as_str(), if seed.required { "1" } else { "0" }]));
    match sandboxes.exec_in(provider, sandbox, &command, None, SEAL_WITHIN).await? {
        (Some(0), out, _) => {
            let said = |what: &str, seed: &Seed| out.lines().any(|line| line.strip_prefix(what) == Some(seed.dir.as_str()));
            let absent = |seed: &Seed| said("pill-absent ", seed);
            if seeds.iter().all(|seed| said("pill-empty ", seed) || absent(seed)) {
                return Err(if seeds.iter().any(absent) { "none of its repositories that could be had would be spared a sandbox made from it".into() } else { NOTHING_SPARED.into() });
            }
            Ok(())
        }
        (code, out, err) => Err(format!("its repositories are not fit to be saved: {}", exec_failed(code, &out, &err))),
    }
}

/// A sandbox being seeded, as [`PREPARE`] found it.
struct Guest<'a> {
    /// Its workspace's whole path.
    at: String,
    /// Whether it can unpack zstd.
    zstd: bool,
    /// Pill's own folder in it, where what is sent is received there and its
    /// provider's plugin unpacks an archive in one call ([`send_whole`]).
    home: Option<String>,
    /// The checkouts it came with, by folder.
    found: std::collections::HashMap<String, Found>,
    times: &'a SeedTimes,
    into: SeedInto,
    /// The places its repositories are seeded in, a few at a time.
    places: tokio::sync::Semaphore,
    /// What changed in those to be brought forward.
    together: Together,
}

/// How a checkout a sandbox came with stands ([`PREPARE`]).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    /// Seeded before, with nothing of anyone's own since.
    Clean(Have),
    /// Someone's own, or with something of theirs: at this commit, where known.
    Own(Option<String>),
    /// Seeded before, and which of the two could not be told.
    Unsure(Option<String>),
}

/// A checkout seeded before, with nothing of anyone's own since.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Have {
    oid: String,
    /// Whether Git has a name and an email for it.
    named: bool,
    /// Whether that email was set as it was looked at, by the commit it was
    /// at then: to be set again by the one it is brought to.
    mailed: bool,
}

/// Where what changed in each of a sandbox's repositories is waited for, to be
/// sent in one call and checked out in one more, all side by side
/// ([`send_together`]), rather than in two calls each.
///
/// The first one ready waits ([`SendRetry::together`]) for those that may
/// still come, and sends all that came; one ready after that is the first of
/// the next. One that came alone is sent as it always was. What is sent at
/// once is never more than one call carries ([`in_calls`]), so it waits for no
/// place among the hub's bulk uploads; one that is more by itself is sent
/// alone from the start, and neither waits for the others nor keeps them. So none waits for
/// long for another, and none is held to another's failure: each is told how
/// its own ended.
#[derive(Default)]
struct Together {
    waiting: std::sync::Mutex<Waiting>,
    /// Told whenever one that was to come came, or never will.
    woken: tokio::sync::Notify,
}

#[derive(Default)]
struct Waiting {
    /// How many may come still ([`Coming`]).
    coming: usize,
    ready: Vec<(Delta, tokio::sync::oneshot::Sender<Result<(), Attempt>>)>,
}

impl Together {
    fn waiting(&self) -> std::sync::MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Waits until none is to come any more, or `within` is over.
    async fn all_came(&self, within: Duration) {
        let until = tokio::time::Instant::now() + within;
        while self.waiting().coming > 0 {
            if tokio::time::timeout_at(until, self.woken.notified()).await.is_err() {
                return;
            }
        }
    }
}

/// That what changed in one repository may still come ([`Waiting::coming`]),
/// until this is dropped.
struct Coming<'a>(&'a Together);

impl Drop for Coming<'_> {
    fn drop(&mut self) {
        self.0.waiting().coming -= 1;
        self.0.woken.notify_one();
    }
}

/// What changed in one repository, ready to be sent, and what its [`UPDATE`]
/// takes.
struct Delta {
    seed: Seed,
    /// Its place among the seeds.
    n: usize,
    cloned: Cloned,
    /// The commit the sandbox has, and the one it is brought to.
    base: String,
    head: String,
    /// Empty: none, its `HEAD` is a commit alone.
    branch: String,
    /// [`Have::mailed`].
    mailed: bool,
}

impl Delta {
    /// What [`UPDATE`] takes after its folder and the name it was received by.
    fn to(&self) -> [&str; 6] {
        let (name, mail) = identity_args(&self.seed);
        [&self.base, &self.head, &self.branch, name, mail, if self.mailed { "1" } else { "0" }]
    }
}

/// The name and the email `seed`'s checkout is given where Git has none for
/// it: two empty ones where no one's are.
fn identity_args(seed: &Seed) -> (&str, &str) {
    seed.identity.as_ref().map_or(("", ""), |who| (who.name.as_str(), who.email.as_str()))
}

/// How long what a sandbox came with is looked at, as [`PREPARE`] takes it:
/// one just started from a warm base with its repositories is as that was
/// sealed ([`SEAL`]), so only what tells it was not seeded whole is.
fn look_within(look: Duration, into: SeedInto) -> String {
    format!("{}{}", if into == SeedInto::RepoBase { "sealed:" } else { "" }, look.as_secs())
}

/// What [`PREPARE`] takes for `seed`.
fn look_args(seed: &Seed) -> [&str; 4] {
    let (name, mail) = identity_args(seed);
    [&seed.dir, &seed.url, name, mail]
}

impl<'a> Guest<'a> {
    /// What [`PREPARE`] said; None where it named no workspace.
    fn said(out: &str, times: &'a SeedTimes, into: SeedInto) -> Option<Guest<'a>> {
        let lines = || out.lines().map(str::trim);
        let at = lines().rev().find(|l| l.starts_with('/'))?.to_owned();
        let oid = |said: &str| is_oid(said).then(|| said.to_ascii_lowercase());
        let found = lines()
            .filter_map(|line| {
                let (is, rest) = line.strip_prefix("pill-")?.split_once(' ')?;
                let (at, rest) = rest.split_once(' ')?;
                match is {
                    "have" => {
                        let (named, dir) = rest.split_once(' ')?;
                        Some((dir.to_owned(), Found::Clean(Have { oid: oid(at)?, named: matches!(named, "1" | "2"), mailed: named == "2" })))
                    }
                    "kept" => Some((rest.to_owned(), Found::Own(oid(at)))),
                    "unsure" => Some((rest.to_owned(), Found::Unsure(oid(at)))),
                    _ => None,
                }
            })
            .collect();
        // As it was printed: an archive is unpacked there and nowhere else.
        let home = out.lines().find_map(|line| line.strip_prefix("pill-home ")).map(|home| home.trim_end_matches('/')).filter(|home| !home.is_empty() && crate::sandboxes::tar_dest_ok(home));
        let (places, together) = (tokio::sync::Semaphore::new(SEED_CONCURRENCY), Together::default());
        Some(Guest { at, zstd: lines().any(|line| line == "pill-zstd"), home: home.map(str::to_owned), found, times, into, places, together })
    }
}

#[allow(clippy::too_many_arguments)]
async fn seed_with(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, workspace: &str, seeds: &[Seed], skills: &[String], limits: &SeedLimits, retry: SendRetry<'_>, times: &SeedTimes, into: SeedInto) -> Result<String, SeedError> {
    let until = tokio::time::Instant::now() + limits.total;
    let (look, skills) = (look_within(retry.looks[0], into), skills.join(" "));
    let mut prepare = vec!["sh", "-c", PREPARE, "pill", workspace];
    if into == SeedInto::RepoBase {
        prepare.extend([look.as_str(), skills.as_str()]);
    } else if !seeds.is_empty() {
        prepare.push(&look);
    }
    prepare.extend(seeds.iter().flat_map(look_args));
    let made = {
        let _timed = times.prepare.begin();
        sandboxes.exec_in(provider, sandbox, &prepare, None, PREPARE_WITHIN).await
    };
    let (code, out, err) = made.map_err(|why| SeedError::sandbox(format!("its workspace could not be made: {why}")))?;
    times.pruned.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend(out.lines().filter_map(|line| line.trim().strip_prefix("pill-pruned ")).map(str::to_owned));
    let mut guest = match (code, Guest::said(&out, times, into)) {
        (Some(0), Some(guest)) => guest,
        (Some(0), None) => {
            let beside = |name: &str, text: &str| {
                let said: String = redact_token(text.trim()).chars().take(300).collect();
                if said.is_empty() { said } else { format!(" ({name}: {said})") }
            };
            let (out, err) = (beside("stdout", &out), beside("stderr", &err));
            return Err(SeedError::sandbox(format!("its workspace could not be made: it printed no workspace path{out}{err}")));
        }
        _ => return Err(SeedError::sandbox(format!("its workspace could not be made: {}", with_cut_exit(exec_failed(code, &out, &err), code, &out)))),
    };
    if guest.home.is_some() && !sandboxes.takes_tar(provider).await {
        guest.home = None;
    }
    use futures_util::StreamExt;
    // Each under its own name in the sandbox (its place in `seeds`), all by
    // the one deadline. The required ones begun first; all are here at once,
    // but only a few at work ([`Guest::places`]): one that waits for others'
    // changes has given its place up.
    let (required, optional): (Vec<_>, Vec<_>) = seeds.iter().enumerate().partition(|(_, seed)| seed.required);
    guest.together.waiting().coming = seeds.iter().filter(|seed| matches!(guest.found.get(&seed.dir), Some(Found::Clean(_)))).count();
    let guest = &guest;
    let mut each: futures_util::stream::FuturesUnordered<_> = required
        .into_iter()
        .chain(optional)
        .map(|(n, seed)| {
            let coming = matches!(guest.found.get(&seed.dir), Some(Found::Clean(_))).then(|| Coming(&guest.together));
            (n, seed, coming)
        })
        .map(|(n, seed, coming)| async move {
            let done = match seed.required {
                true => seed_one(sandboxes, provider, sandbox, guest, seed, n, coming, limits, until, retry).await.map_err(|fail| not_seeded(seed, &fail.error)),
                false => seed_or_leave_out(sandboxes, provider, sandbox, guest, seed, n, coming, limits, until, retry).await,
            };
            (seed.required, done)
        })
        .collect();
    let mut failed = None;
    while let Some((required, done)) = each.next().await {
        match done {
            Ok(()) => {}
            // The others are let go with `each`: this sandbox is of no use.
            Err(fail) if required => return Err(fail),
            // Said only once no required one failed; those begun are waited
            // for, as the sandbox may be kept (none was required).
            Err(fail) => drop(failed.get_or_insert(fail)),
        }
    }
    match failed {
        Some(fail) => Err(fail),
        None => Ok(guest.at.clone()),
    }
}

/// `fail` as the seeding says it: `seed` named, its key hidden.
fn not_seeded(seed: &Seed, fail: &SeedError) -> SeedError {
    let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
    SeedError { kind: fail.kind, why: format!("{} could not be seeded: {}", seed.url, redact_secret(&fail.why, &hidden)) }
}

/// Seeds one repository the thread does not need. One that would fail
/// anywhere ([`SeedFailKind::Hub`]), or whose checkout is refused for good,
/// is said, its key hidden, and left out; the sandbox or the way to it
/// failing is the seeding's failure. One left out is not left as the sandbox
/// came with it either, at an old commit and maybe no more the project's to
/// read: it is taken out ([`TAKE_OUT`]), and in one from a base with the
/// project's repositories ([`SeedInto::RepoBase`]) whatever was said of it: one
/// whose look was killed is said as one not there is. Nor is one left out of a warm base
/// ([`SeedInto::Staging`]) but for good ([`left_out_for_good`]): that fails. So is the hub's failure once `until`
/// has passed: the seeding ran out of time, which says nothing of the
/// repository (its clone past [`SeedLimits::clone`] with time left does). One
/// that waited for its place to be sent until then is said as that, for what
/// decides what to blame ([`SeedFailKind::HubBusy`]).
#[allow(clippy::too_many_arguments)]
async fn seed_or_leave_out(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, guest: &Guest<'_>, seed: &Seed, n: usize, coming: Option<Coming<'_>>, limits: &SeedLimits, until: tokio::time::Instant, retry: SendRetry<'_>) -> Result<(), SeedError> {
    let Err(fail) = seed_one(sandboxes, provider, sandbox, guest, seed, n, coming, limits, until, retry).await else { return Ok(()) };
    if fail.error.kind.is_busy() {
        return Err(not_seeded(seed, &fail.error));
    }
    if fail.error.kind == SeedFailKind::Hub && tokio::time::Instant::now() >= until {
        // Said as out of time whatever it was cut in: a start is tried
        // again for that.
        let why = if fail.error.why.contains("timed out") { fail.error.why } else { format!("{SEEDING_TIMED_OUT}: {}", fail.error.why) };
        return Err(not_seeded(seed, &SeedError::sandbox(why)));
    }
    if fail.error.kind == SeedFailKind::Sandbox && !fail.permanent_checkout {
        return Err(not_seeded(seed, &fail.error));
    }
    if guest.into == SeedInto::Staging && !left_out_for_good(seed, &fail, limits) {
        return Err(not_seeded(seed, &fail.error));
    }
    let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
    eprintln!("pill-hub: {} was left out of a thread's sandbox: {}", seed.url, redact_secret(&fail.error.why, &hidden));
    let hubs = match guest.found.get(&seed.dir) {
        Some(Found::Clean(_) | Found::Unsure(_)) => true,
        Some(Found::Own(_)) | None => guest.into == SeedInto::RepoBase,
    };
    if hubs {
        let left = until.saturating_duration_since(tokio::time::Instant::now()).max(Duration::from_secs(5));
        let why = match sandboxes.exec_in(provider, sandbox, &["sh", "-c", TAKE_OUT, "pill", &guest.at, &seed.dir], None, left.min(Duration::from_secs(60))).await {
            Ok((Some(0), _, _)) => return Ok(()),
            Ok((code, out, err)) => with_cut_exit(exec_failed(code, &out, &err), code, &out),
            Err(why) => why,
        };
        return Err(not_seeded(seed, &SeedError::sandbox(format!("the checkout the sandbox came with could not be taken out: {why}"))));
    }
    Ok(())
}

/// Whether `seed`, which failed so, would be left out of every sandbox alike:
/// its forge refuses it or has it no more ([`says_gone`]), it is too large, or
/// its folder is taken. Told by what
/// Git said, never by the seeding's own note on its key.
fn left_out_for_good(seed: &Seed, fail: &SeedOneFail, limits: &SeedLimits) -> bool {
    let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
    let why = match &seed.token_note {
        Some(note) => fail.error.why.replace(&redact_secret(note, &hidden), ""),
        None => fail.error.why.clone(),
    };
    fail.permanent_checkout || why == too_large(limits) || ((says_refused(&why) || says_gone(&why)) && !is_transient_git_error(&why))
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
/// as its checkout, which may have left what is in the way. An attempt that
/// fails on what an earlier one left there says why that one was cut off
/// ([`Attempt::CutOff`]), which may pass, not what was in its way. The clone
/// on the hub is kept until its checkout is done.
///
/// One the sandbox came with is brought forward first ([`bring_forward`]);
/// where that fails, however it does, all of it is sent in its place. One
/// with anything of anyone's own is left as it is, said with its commit, and
/// nothing is cloned or sent for it. One that could not be told of is looked
/// at again as it is cloned; if it still cannot be, all of it is sent in its
/// place, said too: a fresh sandbox is never left at an old commit unsaid.
/// In a sandbox started from a warm base with its repositories, nothing is
/// anyone's own ([`SeedInto::RepoBase`]): what reads so is replaced too. That
/// is not noted as the base being behind ([`SeedTimes::sent_whole`]), which a
/// newer one would be no help for.
///
/// `coming`: it was counted among those whose changes may be sent together
/// ([`Together`]), until it is known whether it has any.
#[allow(clippy::too_many_arguments)]
async fn seed_one(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, guest: &Guest<'_>, seed: &Seed, n: usize, coming: Option<Coming<'_>>, limits: &SeedLimits, until: tokio::time::Instant, retry: SendRetry<'_>) -> Result<(), SeedOneFail> {
    // Never closed.
    let mut place = guest.places.acquire().await.ok();
    let left = until.saturating_duration_since(tokio::time::Instant::now());
    if left.is_zero() {
        return Err(SeedError::hub(SEEDING_TIMED_OUT.into()).into());
    }
    let kept = |at: &Option<String>| {
        eprintln!("pill-hub: {} in a thread's sandbox is left as it came, at {}: it has something of someone's own, or was not seeded there", seed.url, at.as_deref().unwrap_or("a commit not known"));
    };
    let mut found = guest.found.get(&seed.dir).cloned();
    let nobodys = guest.into == SeedInto::RepoBase;
    if let Some(Found::Own(at)) = found.as_ref().filter(|_| !nobodys) {
        kept(at);
        return Ok(());
    }
    let clone = async {
        let _timed = guest.times.clone.begin();
        clone_on_hub(seed, limits, left.min(limits.clone)).await.map_err(SeedError::hub)
    };
    let mut cloned = if let Some(Found::Unsure(at)) = found.clone() {
        let (cloned, looked) = tokio::join!(clone, look_again(sandboxes, provider, sandbox, guest, seed, retry.looks[1], left));
        match &looked {
            Some(Found::Own(at)) if !nobodys => {
                kept(at);
                return Ok(());
            }
            Some(Found::Clean(_) | Found::Own(_)) => {}
            _ => eprintln!("pill-hub: whether {} in a thread's sandbox, at {}, has anything of anyone's own could not be told in time, so all of it is sent in its place", seed.url, at.as_deref().unwrap_or("a commit not known")),
        }
        found = looked.or(found);
        cloned?
    } else {
        clone.await?
    };
    let mut cut_off: Option<SeedError> = None;
    if let Some(Found::Clean(have)) = &found {
        let fail = match bring_forward(sandboxes, provider, sandbox, guest, have, seed, n, coming, &mut place, limits, &cloned, until, retry).await {
            Ok(()) => {
                guest.times.delta_hit.store(true, std::sync::atomic::Ordering::Relaxed);
                return Ok(());
            }
            Err(Attempt::CutOff(fail)) => {
                cut_off = Some(fail.clone());
                fail
            }
            // Nor would all of it be taken there.
            Err(Attempt::Final(fail)) => return Err(fail.into()),
            Err(Attempt::Again(fail) | Attempt::InTheWay(fail) | Attempt::Refused(fail)) => fail,
        };
        let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
        eprintln!("pill-hub: {} in a thread's sandbox could not be brought forward from {}, so all of it is sent: {}", seed.url, have.oid, redact_secret(&fail.why, &hidden));
    }
    let behind = match &found {
        Some(Found::Own(at)) => {
            eprintln!("pill-hub: {} in a warm base, at {}, does not read as it was seeded, so all of it is sent in its place", seed.url, at.as_deref().unwrap_or("a commit not known"));
            false
        }
        Some(_) => true,
        // Not in a base it should be in.
        None => nobodys,
    };
    if behind {
        guest.times.sent_whole.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    // It was cloned in time, so what the sandbox came with took the rest:
    // packing it with none left would fail as the hub's doing, and no other
    // provider be tried.
    if until <= tokio::time::Instant::now() {
        return Err(SeedError::sandbox(SEEDING_TIMED_OUT.into()).into());
    }
    cloned = packed_whole(seed, limits, guest.times, cloned, until).await?;
    let (gname, gmail) = identity_args(seed);
    let mut attempt = 0;
    let mut reached_checkout = false;
    loop {
        // What this try hit, where an earlier one's cut is said instead.
        let mut hit: Option<SeedError> = None;
        let fail = match send_and_check_out(sandboxes, provider, sandbox, guest, seed, n, &cloned, (gname, gmail), until, retry.piece_backoffs, attempt == 0, found.is_some() || nobodys, &mut reached_checkout).await {
            Ok(()) => break,
            Err(Attempt::Final(fail)) => return Err(fail.into()),
            Err(Attempt::Refused(error)) => return Err(SeedOneFail { error, permanent_checkout: true }),
            Err(Attempt::Again(fail)) => fail,
            Err(Attempt::CutOff(fail)) => {
                cut_off = Some(fail.clone());
                fail
            }
            Err(Attempt::InTheWay(fail)) => match cut_off.clone() {
                Some(cut) => {
                    hit = Some(fail);
                    cut
                }
                None => fail,
            },
        };
        let wait = retry.backoffs.get(attempt).copied().filter(|wait| until.saturating_duration_since(tokio::time::Instant::now()) >= *wait + MIN_RETRY_HEADROOM);
        let Some(wait) = wait else {
            // The seeding says the earlier cut alone: this is said here.
            if hit.is_some() {
                eprintln!("pill-hub: {}; not tried again", not_put(seed, &fail, hit.as_ref()));
            }
            return Err(fail.into());
        };
        attempt += 1;
        eprintln!("pill-hub: {}; trying again", not_put(seed, &fail, hit.as_ref()));
        tokio::time::sleep(wait).await;
    }
    // Kept until here: what was sent is checked out.
    drop(cloned);
    Ok(())
}

/// `cloned` with all of it packed to send ([`Cloned::pack`]). Where the hub's
/// copy of it is found broken, it is cloned afresh, once, and that is packed.
async fn packed_whole(seed: &Seed, limits: &SeedLimits, times: &SeedTimes, cloned: std::sync::Arc<Cloned>, until: tokio::time::Instant) -> Result<std::sync::Arc<Cloned>, SeedError> {
    let _timed = (times.clone.begin(), times.pack.begin());
    match cloned.pack(limits, until).await {
        Ok(()) => return Ok(cloned),
        Err(PackFail::Other(why)) => return Err(SeedError::hub(why)),
        Err(PackFail::Broken(why)) => eprintln!("pill-hub: {} is cloned afresh: {why}", seed.url),
    }
    let left = until.saturating_duration_since(tokio::time::Instant::now());
    let again = clone_on_hub(seed, limits, left.min(limits.clone)).await.map_err(SeedError::hub)?;
    again.pack(limits, until).await.map_err(|fail| SeedError::hub(fail.into()))?;
    Ok(again)
}

/// Brings the checkout of `seed` the sandbox came with to `cloned`'s `HEAD`:
/// nothing is sent where it is there already, nor asked of the sandbox, which
/// was given the person's identity as it was looked at ([`PREPARE`]); else
/// only what changed since ([`delta_on_hub`]), with what changed in the others
/// where that is ready too ([`send_together`]). Err: why not, with nothing half
/// received left; [`Attempt::CutOff`] where its [`UPDATE`] was cut off, which
/// may have left part of itself or still run, for what comes after to say so;
/// [`Attempt::Final`] where all of it could not be sent there either.
#[allow(clippy::too_many_arguments)]
async fn bring_forward<'a>(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, guest: &'a Guest<'_>, have: &Have, seed: &Seed, n: usize, coming: Option<Coming<'_>>, place: &mut Option<tokio::sync::SemaphorePermit<'a>>, limits: &SeedLimits, cloned: &Cloned, until: tokio::time::Instant, retry: SendRetry<'_>) -> Result<(), Attempt> {
    let not = |why: String| Attempt::Again(SeedError::sandbox(why));
    let head = cloned.head.get().ok_or_else(|| not("its HEAD is not known".into()))?;
    let branch = head.symref.as_deref().and_then(|name| name.strip_prefix("refs/heads/")).unwrap_or_default();
    if head.oid != have.oid {
        let cloned = {
            let _timed = (guest.times.clone.begin(), guest.times.delta.begin());
            delta_on_hub(seed, limits, cloned, head, &have.oid, until).await.map_err(not)?
        };
        let bytes = std::fs::metadata(&cloned.packed).map_or(0, |m| m.len());
        guest.times.delta_bytes.fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
        let delta = Delta { seed: seed.clone(), n, cloned, base: have.oid.clone(), head: head.oid.clone(), branch: branch.to_owned(), mailed: have.mailed };
        return send_together(sandboxes, provider, sandbox, guest, delta, coming, place, until, retry).await;
    }
    let (gname, gmail) = identity_args(seed);
    if have.named || gname.is_empty() {
        return Ok(());
    }
    // It could not be set as it was looked at: once more.
    drop(coming);
    let left = until.saturating_duration_since(tokio::time::Instant::now()).max(Duration::from_secs(5));
    let _timed = guest.times.checkout.begin();
    let why = match sandboxes.exec_in(provider, sandbox, &["sh", "-c", UPDATE, "pill", &guest.at, &seed.dir, "", &have.oid, &head.oid, branch, gname, gmail], None, left.min(Duration::from_secs(115))).await {
        Ok((Some(0), _, _)) => return Ok(()),
        Ok((code, out, err)) => with_cut_exit(format!("its update failed: {}", exec_failed(code, &out, &err)).chars().take(300).collect(), code, &out),
        Err(why) => format!("its update could not be run: {why}"),
    };
    // It is at `HEAD` all the same: only its identity was not set.
    eprintln!("pill-hub: {} in a thread's sandbox was given no identity: {why}", seed.url);
    Ok(())
}

/// Sends `delta` and brings its checkout forward, with those of the sandbox's
/// other repositories that are ready by then ([`Together`]): how its own went.
/// `place`, its place among those being seeded, is given up while another sends
/// it, and is had again where it failed, for all of it to be sent.
#[allow(clippy::too_many_arguments)]
async fn send_together<'a>(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, guest: &'a Guest<'_>, delta: Delta, coming: Option<Coming<'_>>, place: &mut Option<tokio::sync::SemaphorePermit<'a>>, until: tokio::time::Instant, retry: SendRetry<'_>) -> Result<(), Attempt> {
    use futures_util::StreamExt;
    if in_archive(&delta) + ARCHIVE_END > PIECE as u64 {
        drop(coming);
        return update_alone(sandboxes, provider, sandbox, guest, &delta, until, retry.piece_backoffs).await;
    }
    let together = &guest.together;
    let (tell, mut told) = tokio::sync::oneshot::channel();
    let first = {
        let mut waiting = together.waiting();
        waiting.ready.push((delta, tell));
        waiting.ready.len() == 1
    };
    drop(coming);
    let lost = || Err(Attempt::Again(SeedError::sandbox("what changed in it was not sent".into())));
    if !first {
        *place = None;
        let done = told.await.unwrap_or_else(|_| lost());
        if done.is_err() {
            *place = guest.places.acquire().await.ok();
        }
        return done;
    }
    together.all_came(retry.together.min(until.saturating_duration_since(tokio::time::Instant::now()))).await;
    let calls = in_calls(std::mem::take(&mut together.waiting().ready), |(delta, _)| in_archive(delta));
    // Each told as its own call ends, whatever the others take.
    futures_util::stream::iter(calls)
        .for_each_concurrent(SEED_CONCURRENCY, |call| async move {
            let (deltas, tell): (Vec<Delta>, Vec<_>) = call.into_iter().unzip();
            let done = match deltas.as_slice() {
                [alone] => vec![update_alone(sandboxes, provider, sandbox, guest, alone, until, retry.piece_backoffs).await],
                all => update_all(sandboxes, provider, sandbox, guest, all, until, retry.piece_backoffs).await,
            };
            for (tell, done) in tell.into_iter().zip(done) {
                // One let go of meanwhile listens no more.
                let _ = tell.send(done);
            }
        })
        .await;
    told.try_recv().unwrap_or_else(|_| lost())
}

/// What ends an archive ([`pack_files`]), in bytes.
const ARCHIVE_END: u64 = 1024;

/// What `delta` takes of an archive of several ([`pack_together`]): a header,
/// and its bytes, to a whole block.
fn in_archive(delta: &Delta) -> u64 {
    let bytes = std::fs::metadata(&delta.cloned.packed).map_or(0, |m| m.len());
    512 + bytes.div_ceil(512) * 512
}

/// `ready`, each of `size` in an archive, as the calls they are sent in: the
/// small ones first, as many in each as make an archive no larger than
/// [`PIECE`]. So what is sent of several is one piece, which takes no place
/// among the hub's bulk uploads ([`send_in_pieces`]), and none of the small
/// ones waits, or fails, for what a large one takes.
fn in_calls<T>(ready: Vec<T>, size: impl Fn(&T) -> u64) -> Vec<Vec<T>> {
    let mut sized: Vec<(u64, T)> = ready.into_iter().map(|one| (size(&one), one)).collect();
    sized.sort_by_key(|(size, _)| *size);
    let (mut calls, mut held) = (Vec::<Vec<T>>::new(), 0);
    for (size, one) in sized {
        match calls.last_mut() {
            Some(call) if held + size + ARCHIVE_END <= PIECE as u64 => {
                call.push(one);
                held += size;
            }
            _ => {
                calls.push(vec![one]);
                held = size;
            }
        }
    }
    calls
}

/// Sends what changed in one repository alone, and checks it out ([`UPDATE`]).
async fn update_alone(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, guest: &Guest<'_>, delta: &Delta, until: tokio::time::Instant, piece_backoffs: &[Duration]) -> Result<(), Attempt> {
    let name = send_changes(sandboxes, provider, sandbox, guest, &delta.seed, &delta.cloned.packed, delta.n, ".bundle", until, piece_backoffs).await?;
    let left = until.saturating_duration_since(tokio::time::Instant::now()).max(Duration::from_secs(5));
    let _timed = guest.times.checkout.begin();
    let mut command = vec!["sh", "-c", UPDATE, "pill", &guest.at, &delta.seed.dir, &name];
    command.extend(delta.to());
    let why = match sandboxes.exec_in(provider, sandbox, &command, None, left.min(Duration::from_secs(115))).await {
        Ok((Some(0), _, _)) => return Ok(()),
        Ok((code, out, err)) => with_cut_exit(format!("its update failed: {}", exec_failed(code, &out, &err)).chars().take(300).collect(), code, &out),
        Err(why) => format!("its update could not be run: {why}"),
    };
    discard(sandboxes, provider, sandbox, &name).await;
    Err(not_updated(why))
}

/// Sends what changed in several repositories as one archive, and checks all
/// of it out in one call ([`UPDATE_ALL`]): how each went, in the same order.
async fn update_all(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, guest: &Guest<'_>, deltas: &[Delta], until: tokio::time::Instant, piece_backoffs: &[Duration]) -> Vec<Result<(), Attempt>> {
    let all = |fail: Attempt| vec![Err(fail); deltas.len()];
    let Some(first) = deltas.first() else { return Vec::new() };
    let (archive, ending) = match pack_together(deltas, guest.zstd, until).await {
        Ok(packed) => packed,
        Err(why) => return all(Attempt::Again(SeedError::hub(format!("what changed could not be made an archive: {why}")))),
    };
    // What is said of it names them all; a key is never in what is sent.
    let named = Seed { url: format!("what changed in {}", deltas.iter().map(|delta| delta.seed.url.as_str()).collect::<Vec<_>>().join(", ")), ..first.seed.clone() };
    let name = match send_changes(sandboxes, provider, sandbox, guest, &named, &archive, first.n, ending, until, piece_backoffs).await {
        Ok(name) => name,
        Err(fail) => return all(fail),
    };
    let left = until.saturating_duration_since(tokio::time::Instant::now()).max(Duration::from_secs(5));
    let _timed = guest.times.checkout.begin();
    let mut command = vec!["sh", "-c", UPDATE_ALL, "pill", &guest.at, &name, UPDATE];
    for delta in deltas {
        command.push(&delta.seed.dir);
        command.extend(delta.to());
    }
    let (out, why) = match sandboxes.exec_in(provider, sandbox, &command, None, left.min(Duration::from_secs(115))).await {
        Ok((Some(0), out, _)) => (out, "its update said nothing of how it went".to_owned()),
        Ok((code, out, err)) => {
            // What those that ended said of themselves is not why.
            let rest: String = out.lines().filter(|line| !line.starts_with("pill-update ")).collect::<Vec<_>>().join("\n");
            let why = with_cut_exit(format!("its update failed: {}", exec_failed(code, &rest, &err)).chars().take(300).collect(), code, &rest);
            (out, why)
        }
        Err(why) => (String::new(), format!("its update could not be run: {why}")),
    };
    let done: Vec<Result<(), Attempt>> = (0..deltas.len()).map(|n| updated(&out, n).unwrap_or_else(|| Err(why.clone())).map_err(not_updated)).collect();
    // Removed by the update itself; again, where it was cut off.
    if done.iter().any(Result::is_err) {
        discard(sandboxes, provider, sandbox, &name).await;
    }
    done
}

/// What [`UPDATE_ALL`] said of its `n`th; None where it said nothing of it.
fn updated(out: &str, n: usize) -> Option<Result<(), String>> {
    let said = out.lines().find_map(|line| line.trim_end_matches('\r').strip_prefix("pill-update ")?.strip_prefix(&format!("{n} ")))?;
    let (code, why) = said.split_once(' ').unwrap_or((said, ""));
    let code: i32 = code.parse().ok()?;
    Some(if code == 0 { Ok(()) } else { Err(with_cut_exit(format!("its update failed: {}", exec_failed(Some(code), "", why)).chars().take(300).collect(), Some(code), "")) })
}

/// Why a checkout was not brought forward ([`UPDATE`]), as what comes after
/// takes it.
fn not_updated(why: String) -> Attempt {
    let cut_off = crate::runner::sandbox_says_transient(&why.to_lowercase());
    let fail = SeedError::sandbox(why);
    if cut_off { Attempt::CutOff(fail) } else { Attempt::Again(fail) }
}

/// Sends `packed`, what changed in one repository or in several ([`send`]).
#[allow(clippy::too_many_arguments)]
async fn send_changes(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, guest: &Guest<'_>, seed: &Seed, packed: &Path, n: usize, ending: &str, until: tokio::time::Instant, piece_backoffs: &[Duration]) -> Result<String, Attempt> {
    let _timed = guest.times.send.begin();
    // One piece is one call either way.
    let large = std::fs::metadata(packed).is_ok_and(|m| m.len() > PIECE as u64);
    let home = guest.home.as_deref().filter(|_| large);
    send(sandboxes, provider, sandbox, seed, packed, n, ending, home, until, piece_backoffs).await.map_err(|fail| match fail {
        // What changed alone could not be read here: all of it may be.
        Attempt::Final(fail) if fail.kind == SeedFailKind::Hub => Attempt::Again(fail),
        fail => fail,
    })
}

/// `deltas` as one archive, each named by its place among them, as
/// [`UPDATE_ALL`] finds them, and the ending its name takes: compressed
/// ([`compress`]) where that is in time and any smaller. In the first one's own
/// folder, removed with it whatever becomes of this.
async fn pack_together(deltas: &[Delta], zstd: bool, until: tokio::time::Instant) -> Result<(PathBuf, &'static str), String> {
    let first = deltas.first().ok_or("there is nothing to send")?;
    let plain = first.cloned.dir.join(format!("together-{}", crate::keys::random_hex(6)?));
    let (from, to) = (deltas.iter().map(|delta| delta.cloned.packed.clone()).collect::<Vec<_>>(), plain.clone());
    let made = tokio::task::spawn_blocking(move || pack_files(from.iter().enumerate().map(|(n, from)| (n.to_string(), from.as_path())), &to)).await;
    let len = made.unwrap_or_else(|e| Err(std::io::Error::other(e))).map_err(|e| e.to_string())?;
    let small = plain.with_extension("sent");
    let left = until.saturating_duration_since(tokio::time::Instant::now());
    let ending = compress(&plain, &small, zstd, std::time::Instant::now() + left).await;
    match ending {
        Some(ending) if std::fs::metadata(&small).is_ok_and(|m| m.len() < len) => Ok((small, ending)),
        _ => Ok((plain, ".tar")),
    }
}

/// The checkout of `seed` the sandbox came with, which [`PREPARE`] had no
/// time to tell of beside the others, looked at again alone for `look`,
/// within `left`. None where that said nothing of it.
async fn look_again(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, guest: &Guest<'_>, seed: &Seed, look: Duration, left: Duration) -> Option<Found> {
    let _timed = guest.times.prepare.begin();
    let look = look_within(look.min(left), guest.into);
    let mut command = vec!["sh", "-c", PREPARE, "pill", &guest.at, &look];
    if guest.into == SeedInto::RepoBase {
        command.push(KEEP_SKILLS);
    }
    command.extend(look_args(seed));
    let (_, out, _) = sandboxes.exec_in(provider, sandbox, &command, None, LOOK_WITHIN.min(left)).await.ok().filter(|(code, _, _)| *code == Some(0))?;
    Guest::said(&out, guest.times, guest.into)?.found.remove(&seed.dir)
}

/// What the hub's log says of a try that failed ([`seed_one`]), any key
/// hidden: `fail`, or, where that is an earlier try's cut kept past what
/// this one `hit`, both.
fn not_put(seed: &Seed, fail: &SeedError, hit: Option<&SeedError>) -> String {
    let hidden: Vec<&str> = seed.token.iter().map(String::as_str).collect();
    let why = match hit {
        Some(hit) => format!("{}; an earlier try was cut off: {}", hit.why, fail.why),
        None => fail.why.clone(),
    };
    format!("{} could not be put in a thread's sandbox ({})", seed.url, redact_secret(&why, &hidden))
}

/// One attempt's failure ([`seed_one`]): worth another, not, or its
/// checkout refused for good (never another either).
#[derive(Clone)]
enum Attempt {
    Again(SeedError),
    /// Another: its checkout was cut off (stopped past its time, ended by a
    /// signal, or its call lost), and may have left part of itself, or
    /// still run.
    CutOff(SeedError),
    /// Another: its checkout found what an earlier attempt's left.
    InTheWay(SeedError),
    Final(SeedError),
    Refused(SeedError),
}

/// Sends `cloned` to the sandbox ([`send`]) and checks it out. A checkout that
/// fails leaves nothing of itself ([`CHECKOUT`]). `reached_checkout`: whether an
/// earlier attempt began its checkout, and then whether this one did.
/// `first`: it may be sent compressed ([`compressed`]), and in one call
/// ([`send_whole`]); a try after one that failed never is, so what the sandbox
/// cannot unpack, or did not get as its plugin said, is sent as it is.
/// `again`: it takes the place of the checkout the sandbox came with, or may
/// have: one in a warm base of which nothing was said.
#[allow(clippy::too_many_arguments)]
async fn send_and_check_out(sandboxes: &Sandboxes, provider: &SandboxProvider, sandbox: &str, guest: &Guest<'_>, seed: &Seed, n: usize, cloned: &Cloned, (gname, gmail): (&str, &str), until: tokio::time::Instant, piece_backoffs: &[Duration], first: bool, again: bool, reached_checkout: &mut bool) -> Result<(), Attempt> {
    let sending = guest.times.send.begin();
    let left = until.saturating_duration_since(tokio::time::Instant::now());
    let small = if first { compressed(cloned, guest.zstd, left).await } else { None };
    let (packed, ending) = small.as_ref().map_or((&cloned.packed, ".tar"), |(packed, ending)| (packed, *ending));
    let home = guest.home.as_deref().filter(|_| first);
    let turn = base_turn(sandboxes, guest.into, packed, until).await.map_err(Attempt::Final)?;
    let sent = send(sandboxes, provider, sandbox, seed, packed, n, ending, home, until, piece_backoffs).await;
    drop((turn, sending));
    let name = sent?;
    let left = until.saturating_duration_since(tokio::time::Instant::now()).max(Duration::from_secs(5));
    let earlier = std::mem::replace(reached_checkout, true);
    let again = if again { "1" } else { "0" };
    let checked = {
        let _timed = guest.times.checkout.begin();
        sandboxes.exec_in(provider, sandbox, &["sh", "-c", CHECKOUT, "pill", &guest.at, &seed.dir, &seed.url, &name, gname, gmail, again], None, left.min(Duration::from_secs(115))).await
    };
    match checked {
        Ok((Some(0), _, _)) => Ok(()),
        Ok((code, out, err)) => {
            // Removed by the checkout itself; again, where it never ran.
            discard(sandboxes, provider, sandbox, &name).await;
            // The plugin's own error (its exit may be 3 too) is never the
            // checkout's word.
            let plugins = plugin_error(&out).is_some();
            let both = format!("{} {}", redact_token(err.trim()), redact_token(out.trim()));
            let said = if plugins || both.trim().is_empty() { exec_failed(code, &out, &err) } else { both.trim().to_owned() };
            let why = with_cut_exit(format!("its checkout failed: {said}").chars().take(300).collect(), code, &out);
            // Refused for good: the workspace is not empty, or its folder is
            // there already, and by no earlier checkout of ours.
            let refused = code == Some(3) && !plugins;
            let in_the_way = !plugins && (refused || (code == Some(1) && err.contains(STILL_MADE)));
            let cut_off = crate::runner::sandbox_says_transient(&why.to_lowercase());
            let fail = SeedError::sandbox(why);
            Err(match () {
                _ if refused && !earlier => Attempt::Refused(fail),
                _ if in_the_way => Attempt::InTheWay(fail),
                _ if cut_off => Attempt::CutOff(fail),
                _ => Attempt::Again(fail),
            })
        }
        Err(why) => {
            discard(sandboxes, provider, sandbox, &name).await;
            let why = format!("its checkout could not be run: {why}");
            let cut_off = crate::runner::sandbox_says_transient(&why.to_lowercase());
            Err(if cut_off { Attempt::CutOff(SeedError::sandbox(why)) } else { Attempt::Again(SeedError::sandbox(why)) })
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
            asked: Asked::Unknown,
            token_note: None,
            no_ai_attribution: false,
            identity: None,
            required: false,
        };
        assert!(!format!("{seed:?}").contains("ghp_secretvalue"));
        assert!(format!("{seed:?}").contains("[redacted]"));
        assert_eq!(redact_secret("fatal: ghp_secretvalue at https://x/?_token=abc", &["ghp_secretvalue"]), "fatal: [redacted] at https://x/?_token=[redacted]");
        // What the sandbox runs names no key, no askpass and no store.
        for script in [PREPARE, RECEIVE, CHECKOUT, UPDATE, UPDATE_ALL] {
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

    /// A CLI account moved onto the member's own profile, which names no
    /// machine of its own (its connection names one): the connection's
    /// machine is asked for the profile's kept token, and the account's CLI
    /// (a call to the forge's API each time) never.
    #[tokio::test]
    async fn a_moved_accounts_own_profile_is_asked_of_its_connections_machine() {
        use pill_proto::integrations_exec::{IntegrationResult, SecretString, INTEGRATION_EXEC_FEATURE, INTEGRATION_GIT_TOKEN_FEATURE};
        use pill_proto::wire::HubFrame;
        let mut w = World::new("moved-onto-own");
        let node = w.run("node.pair", serde_json::json!({ "name": "the mac", "public_key": format!("sha256:{}", "5e".repeat(32)) }));
        w.mirror();
        w.run("integration.connect", serde_json::json!({ "integration_id": "github", "default_node": node }));
        let personal = w.run("integration.profile_add", serde_json::json!({ "integration_id": "github", "name": "Personal", "account_label": "octo", "capability_tier": "standard" }));
        let account = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "cli", "node": node, "program": "gh" } }));
        let account_id: GitAccountId = account.parse().unwrap();
        let moved: IntegrationProfileRow = w.store.find(&personal).unwrap().unwrap();
        assert_eq!(moved.git_config.as_ref().and_then(|g| g.legacy_git_account.as_ref()), Some(&account_id), "moved onto the member's own");
        assert!(moved.node_id.is_none() && pill_record::moved_onto_own(&moved, &account_id), "{moved:?}");
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "octo/site", "git_account": account }] }));
        let project: ProjectId = project.parse().unwrap();
        let node_id: pill_proto::NodeId = node.parse().unwrap();
        let connection = w.store.all::<IntegrationConnectionRow>().unwrap().into_iter().find(|c| c.integration_id == "github").unwrap();

        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        let ask = seeds[0].profile_ask.as_ref().expect("its connection's machine is asked");
        assert_eq!((Some(&ask.node), ask.profile.as_str(), &*ask.slug, &*ask.login), (connection.default_node_id.as_ref(), &*personal, "personal", "octo"));
        assert!(seeds[0].cli_account.is_some(), "its CLI is still what goes where that machine gives none: {seeds:?}");

        let outbox = crate::outbox::Outbox::default();
        let files = crate::files::Files::new(outbox.clone(), w.keys.clone());
        let shapes = crate::forges::load(None).unwrap();
        let setup = std::sync::Arc::new(crate::setup::Setup::with_forges(shapes.clone()));
        let forges = crate::git::Forges::new(files.clone(), setup, w.keys.clone(), shapes, Vec::new());
        let (line, mut sent) = outbox.line();
        outbox.put(&node_id, 1, line);
        files.note_features(&node_id, &[INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_GIT_TOKEN_FEATURE.to_owned()], false);
        // The machine, each order it is sent kept: the profile's token is
        // given, and any other order left unanswered.
        let machine = async {
            let (mut asked, mut others) = (0, 0);
            while let Ok(Some(out)) = tokio::time::timeout(Duration::from_secs(1), sent.recv()).await {
                let crate::outbox::Out::Frame(text) = out else { continue };
                match serde_json::from_str::<HubFrame>(&text) {
                    Ok(HubFrame::Integration(order)) => {
                        asked += 1;
                        assert!(matches!(&order.op, pill_proto::integrations_exec::IntegrationOp::ProfileGitToken { integration_id, profile, .. } if integration_id == "github" && profile == "personal"), "{:?}", order.op);
                        let result = IntegrationResult::GitToken { token: SecretString::new("gho_fromTheMachine7") };
                        files.answered(&node_id, pill_proto::wire::NodeFrame::IntegrationAnswer(pill_proto::integrations_exec::IntegrationAnswer { id: order.id, result }));
                    }
                    Ok(HubFrame::ForgeCall(_)) => others += 1,
                    _ => {}
                }
            }
            (asked, others)
        };
        let ((), asked) = tokio::join!(resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(5)), machine);
        assert_eq!(asked, (1, 0), "the profile's token asked once, its CLI never");
        assert!(seeds[0].token.as_deref() == Some("gho_fromTheMachine7") && seeds[0].token_note.is_none() && seeds[0].cli_account.is_none(), "{seeds:?}");
    }

    /// The same profile, which names no machine of its own, where it may not
    /// be used: its connection's machine is never asked in its place. Switched
    /// off, the account goes on with its own CLI alone; taken from the project
    /// by the member, no key goes at all, nor does one once it is off as well.
    #[test]
    fn a_moved_accounts_own_profile_not_to_be_used_is_asked_of_no_machine() {
        let mut w = World::new("moved-onto-own-not-given");
        let node = w.run("node.pair", serde_json::json!({ "name": "the mac", "public_key": format!("sha256:{}", "7a".repeat(32)) }));
        w.mirror();
        let connection = w.run("integration.connect", serde_json::json!({ "integration_id": "github", "default_node": node }));
        let personal = w.run("integration.profile_add", serde_json::json!({ "integration_id": "github", "name": "Personal", "account_label": "octo", "capability_tier": "standard" }));
        let account = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "cli", "node": node, "program": "gh" } }));
        let account_id: GitAccountId = account.parse().unwrap();
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "octo/site", "git_account": account }] }));
        let project_id: ProjectId = project.parse().unwrap();
        let own = |w: &World| {
            let moved: IntegrationProfileRow = w.store.find(&personal).unwrap().unwrap();
            assert!(moved.node_id.is_none() && pill_record::moved_onto_own(&moved, &account_id), "{moved:?}");
        };
        own(&w);
        let given = seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap();
        assert_eq!(given[0].profile_ask.as_ref().map(|ask| ask.node.as_str()), Some(node.as_str()), "given: its connection's machine is asked");

        w.run("integration.update", serde_json::json!({ "connection": connection, "enabled": false }));
        own(&w);
        let off = seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap();
        assert!(off[0].profile_ask.is_none() && off[0].token.is_none() && off[0].token_note.is_none(), "{off:?}");
        assert_eq!(off[0].cli_account.as_ref().map(|a| &a.id), Some(&account_id), "the account's own CLI alone");

        w.run("integration.update", serde_json::json!({ "connection": connection, "enabled": true }));
        w.run("integration.set_access", serde_json::json!({ "place": { "kind": "project", "project": project }, "integration_id": "github", "profiles": [] }));
        for enabled in [true, false] {
            w.run("integration.update", serde_json::json!({ "connection": connection, "enabled": enabled }));
            own(&w);
            let declined = seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap();
            assert!(declined[0].profile_ask.is_none() && declined[0].cli_account.is_none() && declined[0].token.is_none(), "{declined:?}");
            assert!(declined[0].token_note.as_deref().is_some_and(|n| n.ends_with("does not reach this project")), "{declined:?}");
        }
    }

    /// A profile made for an app-token account at its move names no machine:
    /// its connection's is not asked for a key it does not hold.
    #[test]
    fn a_profile_made_for_a_moved_app_account_is_asked_of_no_machine() {
        let mut w = World::new("moved-made");
        let node = w.run("node.pair", serde_json::json!({ "name": "the mac", "public_key": format!("sha256:{}", "6f".repeat(32)) }));
        w.mirror();
        w.keys.put_secret("git:octo", "ghp_accountsOwn8", 1).unwrap();
        w.run("integration.connect", serde_json::json!({ "integration_id": "github", "default_node": node }));
        let account = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "app", "secret_ref": "git:octo" } }));
        let account_id: GitAccountId = account.parse().unwrap();
        let made = moved_to(&w.store.all::<IntegrationProfileRow>().unwrap(), &account_id).expect("a profile made for it");
        assert!(made.node_id.is_none() && !pill_record::moved_onto_own(&made, &account_id), "{made:?}");
        let connection = w.store.all::<IntegrationConnectionRow>().unwrap().into_iter().find(|c| c.integration_id == "github").unwrap();
        assert_eq!(connection.default_node_id.as_ref().map(|n| n.as_str()), Some(node.as_str()));
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "octo/site", "git_account": account }] }));
        let seeds = seeds_of(&w.store, &w.keys, &project.parse().unwrap(), &in_sandbox()).unwrap();
        assert!(seeds[0].profile_ask.is_none() && seeds[0].cli_account.is_none(), "{seeds:?}");
        assert_eq!(seeds[0].token.as_deref(), Some("ghp_accountsOwn8"));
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
                        assert_eq!(order.op, IntegrationOp::ProfileGitToken { integration_id: "github".into(), profile: "personal".into(), host: Some("github.com".into()), checked: Some(false) });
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
        let who = Principal::of(&seeds[0]).unwrap();
        assert!(who.cli.is_none() && who.profile.as_ref().is_some_and(|ask| ask.profile.as_str() == personal && ask.node == node_id && (&*ask.slug, &*ask.login) == ("personal", "octo")), "{who:?}");
        resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(2)).await;
        assert!(seeds.iter().all(|s| s.token.is_none() && s.token_note.as_deref().is_some_and(|n| n.contains("from before"))), "{seeds:?}");
        assert!(seeds.iter().all(|s| s.asked == Asked::Refused(who.clone())), "{seeds:?}");
        assert!(sent.try_recv().is_err(), "nothing sent to a machine from before");

        // Its token, asked once for both repositories.
        files.note_features(&node_id, &[INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_GIT_TOKEN_FEATURE.to_owned()], false);
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        let ((), asked) = tokio::join!(resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(5)), answer_once(&files, &node_id, &mut sent, IntegrationResult::GitToken { token: SecretString::new("gho_fromTheMachine5") }));
        assert_eq!(asked + more_asks(&mut sent), 1, "one ask for both repositories");
        assert!(seeds.iter().all(|s| s.token.as_deref() == Some("gho_fromTheMachine5") && s.token_note.is_none()), "{seeds:?}");
        assert!(seeds.iter().all(|s| s.asked == Asked::Given(who.clone())), "{seeds:?}");

        // Refused: the reason is said, its key never guessed.
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        let ((), asked) = tokio::join!(resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(5)), answer_once(&files, &node_id, &mut sent, IntegrationResult::Refused { reason: "gh in this profile gave no token for github.com".into() }));
        assert_eq!(asked + more_asks(&mut sent), 1);
        assert!(seeds.iter().all(|s| s.token.is_none() && s.token_note.as_deref().is_some_and(|n| n.contains("gave no token"))), "{seeds:?}");
        assert!(seeds.iter().all(|s| s.asked == Asked::Refused(who.clone())), "{seeds:?}");

        // A key its Git settings keep on the hub: the machine is not asked.
        w.keys.put_secret("git:mine", "ghp_keptOnHub6", 1).unwrap();
        w.run("integration.profile_update", serde_json::json!({ "profile": personal, "git": { "forge": "github", "sign_in": { "kind": "app", "secret_ref": "git:mine" } } }));
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(2)).await;
        assert!(sent.try_recv().is_err(), "nothing asked of the machine");
        assert!(seeds.iter().all(|s| s.token.as_deref() == Some("ghp_keptOnHub6") && s.asked == Asked::Unknown), "{seeds:?}");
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
            assert!(seed.token.is_none() && seed.cli_account.is_none() && seed.asked == Asked::Unknown, "{seed:?}");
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

        // Away: asked again for a moment, then said to be offline.
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        let who = Principal::of(&seeds[0]).unwrap();
        assert!(who.profile.is_none() && who.cli.as_ref().is_some_and(|ask| ask.account.as_str() == cli && ask.node.as_str() == node && ask.login == "octo"), "{who:?}");
        resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(5)).await;
        for seed in &seeds {
            assert!(seed.token.is_none() && seed.cli_account.is_none(), "{seed:?}");
            assert_eq!(seed.token_note.as_deref(), Some("gh on the laptop is offline; connect the laptop or switch this Git account to an app/token sign-in"));
            assert_eq!(seed.asked, Asked::Away(who.clone()));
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
            assert_eq!(seed.asked, Asked::Away(who.clone()));
        }

        // No time left: never asked, and said.
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::ZERO).await;
        assert!(sent.try_recv().is_err(), "nothing sent with no time to wait");
        for seed in &seeds {
            assert!(seed.token.is_none() && seed.cli_account.is_none(), "{seed:?}");
            assert_eq!(seed.token_note.as_deref(), Some("there was no time left to ask the laptop for a token for github.com"));
            assert_eq!(seed.asked, Asked::Away(who.clone()));
        }

        // Revoked: never asked.
        let mut nodes = w.store.all::<pill_proto::Node>().unwrap();
        nodes.iter_mut().for_each(|n| n.revoked = true);
        w.keys.mirror(&nodes, &[]);
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        resolve_cli_tokens(&mut seeds, &forges, &w.keys, Duration::from_secs(5)).await;
        assert!(sent.try_recv().is_err(), "nothing sent to a revoked node");
        assert!(seeds.iter().all(|s| s.token_note.as_deref().is_some_and(|n| n.starts_with("the laptop is revoked"))), "{seeds:?}");
        assert!(seeds.iter().all(|s| s.asked == Asked::Refused(who.clone())), "{seeds:?}");

        // Where no CLI can be asked: said, too.
        let mut seeds = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap();
        cli_unasked(&mut seeds, "no CLI can be asked here");
        assert!(seeds.iter().all(|s| s.cli_account.is_none() && s.token_note.as_deref() == Some("no CLI can be asked here")));
        assert!(seeds.iter().all(|s| s.asked == Asked::Unknown), "its machine's pairing not looked at: never away");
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
        let seed = Seed { url: "https://github.com/acme/private.git".into(), dir: ".".into(), user: "octo".into(), token: None, cli_account: None, profile_ask: None, asked: Asked::Unknown, token_note: Some(note.into()), no_ai_attribution: false, identity: None, required: false };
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

    /// `PATH` may lead to the folder the hub runs in: no `ssh` there is git's.
    #[cfg(unix)]
    #[test]
    fn a_helper_planted_where_the_hub_runs_is_never_run() {
        pill_git_confine::testing::with_planted_helpers(module_path!(), "a_helper_planted_where_the_hub_runs_is_never_run", |planted| {
            let limits = SeedLimits { work: Some(planted.dir.join("work")), ..SeedLimits::default() };
            let seed = Seed { url: "ssh://127.0.0.1/x".into(), dir: ".".into(), user: "octo".into(), token: None, cli_account: None, profile_ask: None, asked: Asked::Unknown, token_note: None, no_ai_attribution: false, identity: None, required: false };
            let why = tokio::runtime::Runtime::new().unwrap().block_on(clone_on_hub(&seed, &limits, Duration::from_secs(20))).err().unwrap();
            assert!(why.contains("ssh"), "{why}");
        });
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
        for (host, login) in [("github.com", ""), ("github.com", "a b"), ("github.com", "x\"$(id)"), ("github.com", "o<c>"), ("github.com", "-octo"), ("github.com", "--unset"), (" github.com", " -e "), ("localhost", "octo"), (".github.com", "octo"), ("git hub.com", "octo"), ("", "octo")] {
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

    /// Writes `script`, run by an `sh` its first line names (`#!/bin/sh`,
    /// or a test's own `#!<dir>/tools/sh`), to `path`, executable, with a
    /// guard right after that line that a pre-flight run takes to exit at
    /// once (`$?` stays 0 on a real run), and runs it so until it can be
    /// run ([`exec_ready`]).
    pub(crate) fn exec_ready_script(path: &std::path::Path, script: &str) {
        let (run_by, body) = script.split_once('\n').expect("a stand-in's first line says what runs it");
        assert!(run_by.starts_with("#!") && run_by.ends_with("/sh"), "a stand-in is an sh script: {run_by}");
        std::fs::write(path, format!("{run_by}\n[ -z \"${EXEC_PROBE}\" ] || exit 0\n{body}")).unwrap();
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

    /// A stand-in may name an `sh` of its test's own: its pre-flight runs
    /// nothing of it, and a real run starts it with `$?` at 0.
    #[cfg(unix)]
    #[test]
    fn a_stand_in_run_by_a_tests_own_sh_is_ready_and_its_pre_flight_does_nothing() {
        let dir = scratch("exec-ready");
        let (sh, program, ran) = (dir.join("sh"), dir.join("stand-in"), dir.join("ran"));
        std::os::unix::fs::symlink("/bin/sh", &sh).unwrap();
        exec_ready_script(&program, &format!("#!{}\necho \"$? $1\" >> \"{}\"\n", sh.display(), ran.display()));
        assert!(!ran.exists(), "the pre-flight does nothing");
        assert!(std::process::Command::new(&program).arg("asked").env_remove(EXEC_PROBE).status().unwrap().success());
        assert_eq!(std::fs::read_to_string(&ran).unwrap(), "0 asked\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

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

    /// GitHub answers its rate limits with a 403: waited out, never read as
    /// the key refused, unless another word of a refusal comes with it.
    #[test]
    fn a_403_of_the_rate_limit_is_no_refusal() {
        let refused_with = |said: &str| format!("remote: {said}\nfatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 403");
        for limit in ["API rate limit exceeded for user ID 12951142", "You have exceeded a secondary rate limit"] {
            let said = refused_with(limit);
            assert!(is_transient_git_error(&said) && !says_refused(&said), "{said}");
            for refusal in ["Authentication failed for 'https://github.com/a/b.git/'", "The requested URL returned error: 401", "Repository not found.", "Invalid username or token."] {
                let said = format!("{said}\nfatal: {refusal}");
                assert!(!is_transient_git_error(&said) && says_refused(&said), "{said}");
            }
        }
        // A 403 alone, or of a repository named for the limit: a refusal.
        for said in [
            refused_with("Write access to repository not granted."),
            "fatal: unable to access 'https://github.com/acme/api-rate-limit-exceeded.git/': The requested URL returned error: 403".to_owned(),
            "fatal: unable to access 'https://github.com/acme/secondary-rate-limit.git/': The requested URL returned error: 403".to_owned(),
        ] {
            assert!(!is_transient_git_error(&said) && says_refused(&said), "{said}");
        }
    }

    /// Both ways a forge says its access is denied are a refusal, whatever
    /// passing failure is said beside them. A file the hub or the sandbox may
    /// not open is not tried again either, but is no refusal of the forge's:
    /// the hub's copy is made anew for it, and the repository not left out
    /// for good.
    #[test]
    fn access_denied_by_the_forge_is_told_from_a_file_not_to_be_opened() {
        for denied in ["remote: HTTP Basic: Access denied", "remote: Permission denied", "git@github.com: Permission denied (publickey)."] {
            for said in [denied.to_owned(), format!("{denied}\nfatal: the remote end hung up unexpectedly")] {
                assert!(says_refused(&said) && !is_transient_git_error(&said), "{said}");
            }
        }
        for local in ["fatal: cannot open '/srv/cache/a.git/HEAD': Permission denied", "error: unable to create temporary file: Permission denied", "cat: p0000: Permission denied"] {
            assert!(!says_refused(local) && !is_transient_git_error(local), "{local}");
        }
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
        assert_eq!((SEED_CONCURRENCY, SEND_CONCURRENCY, MAX_GIT_ATTEMPTS), (4, 8, 3));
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
        let seed = |url: &str, user: &str, token: Option<&str>| Seed { url: url.into(), dir: ".".into(), user: user.into(), token: token.map(str::to_owned), cli_account: None, profile_ask: None, asked: Asked::Unknown, token_note: None, no_ai_attribution: false, identity: None, required: false };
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
    /// `<op>.hold` is there (`<op>.held`: it has read it, and waits).
    const FAKE_GIT: &str = r#"#!/bin/sh
ctl="$(dirname "$0")/ctl"
op=""
for a in "$@"; do case "$a" in clone|ls-remote|fetch|pack-objects) op="$a"; break ;; esac; done
[ -z "$op" ] || echo "$op" >> "$ctl/calls"
if [ -n "${PILL_GIT_KEY:-}" ] && [ -f "$PILL_GIT_KEY" ]; then echo "$op" >> "$ctl/keys"; fi
# A prune while the forge is asked: the file named in `ls-remote.rm` goes.
if [ "$op" = ls-remote ] && [ -f "$ctl/ls-remote.rm" ]; then rm -rf "$(cat "$ctl/ls-remote.rm")"; fi
mode="$(cat "$ctl/$op.mode" 2>/dev/null || true)"
left="$(cat "$ctl/$op.times" 2>/dev/null || echo 999)"
if [ -n "$mode" ] && [ "$left" -gt 0 ]; then
  echo $((left - 1)) > "$ctl/$op.times"
  case "$mode" in
    503) echo "fatal: unable to access 'https://forge.invalid/acme/site.git/': The requested URL returned error: 503" >&2 ;;
    401) echo "remote: Invalid username or token." >&2; echo "fatal: Authentication failed for 'https://forge.invalid/acme/site.git/'" >&2 ;;
    [34]??) echo "fatal: unable to access 'https://forge.invalid/acme/site.git/': The requested URL returned error: $mode" >&2 ;;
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
while [ -f "$ctl/$op.hold" ]; do : > "$ctl/$op.held"; sleep 0.05; done
exit $rc
"#;

    const FAST: Retry = Retry { backoffs: &[Duration::ZERO, Duration::ZERO], verified_window: VERIFIED_COALESCE_WINDOW };
    const URL: &str = "https://forge.invalid/acme/site.git";
    /// Time no clone here runs out of, however slow the machine: less than a
    /// clone's whole time ([`SeedLimits::clone`]).
    const PLENTY: Duration = Duration::from_secs(150);

    /// A source repository behind [`FAKE_GIT`], and where the hub clones.
    pub(crate) struct Remote {
        root: PathBuf,
        src: PathBuf,
        ctl: PathBuf,
        pub(crate) limits: SeedLimits,
        n: std::cell::Cell<u32>,
    }

    impl Remote {
        pub(crate) fn new(name: &str) -> Remote {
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

        /// Commits `len` bytes that do not compress.
        pub(crate) fn commit_noise(&self, len: usize) {
            std::fs::write(self.src.join("noise"), noise(len)).unwrap();
            ok(git(&self.src, &["add", "noise"]));
            ok(git(&self.src, &["commit", "-q", "-m", "noise"]));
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
            for op in ["clone", "fetch", "ls-remote"] {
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

        /// Each call to Git that asks the forge anything, since the last asked.
        fn calls(&self) -> Vec<String> {
            let path = self.ctl.join("calls");
            let calls = std::fs::read_to_string(&path).unwrap_or_default().lines().filter(|op| *op != "pack-objects").map(str::to_owned).collect();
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
            clone_on_hub_with(seed, &self.limits, PLENTY, FAST).await
        }

        /// Checks out what was cloned as the sandbox does: its README, and
        /// its commit.
        async fn unpack(&self, cloned: &Cloned) -> (String, String) {
            if let Err(fail) = cloned.pack(&self.limits, tokio::time::Instant::now() + PLENTY).await {
                panic!("not packed: {}", String::from(fail));
            }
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
        Seed { url: URL.into(), dir: ".".into(), user: "octo".into(), token: token.map(str::to_owned), cli_account: None, profile_ask: None, asked: Asked::Unknown, token_note: None, no_ai_attribution: false, identity: None, required: false }
    }

    /// A CLI account's own, the account's id ending in `n`.
    fn cli_principal(n: char) -> Principal {
        let (account, node) = (format!("gac_01ARZ3NDEKTSV4RRFFQ69G5FA{n}").parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap());
        Principal { profile: None, cli: Some(CliAsk { account, node, program: "gh".into(), host: "forge.invalid".into(), login: "octo".into() }) }
    }

    /// A forge profile's own, the profile's id ending in `n`.
    fn profile_principal(n: char) -> Principal {
        let (profile, node) = (format!("ipf_01ARZ3NDEKTSV4RRFFQ69G5FA{n}").parse().unwrap(), "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap());
        Principal { profile: Some(ProfileAsk { profile, integration_id: "github".into(), slug: "personal".into(), node, host: "forge.invalid".into(), login: "octo".into() }), cli: None }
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
        assert_eq!(f.unpack(&cloned).await.0, "hello\n");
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
        let entry = f.entry(&seed);
        assert!(!cloned.packed.exists() && !entry.tar().exists(), "packed only once a sandbox needs all of it");
        assert_eq!(entry.load().unwrap().head, HeadRef { oid: first.clone(), symref: Some("refs/heads/main".into()) });
        assert_eq!(f.unpack(&cloned).await, ("hello\n".to_owned(), first.clone()));
        assert!(entry.tar().is_file() && entry.meta().is_file());
        let meta = std::fs::read_to_string(entry.meta()).unwrap();
        assert!(meta.starts_with(&format!("pill-seed-cache v2\noid {first}\nsymref refs/heads/main\nbytes {}\nsha256 ", std::fs::metadata(entry.tar()).unwrap().len())), "{meta}");
        assert_eq!(entry.load_tar(cloned.head.get().unwrap()).unwrap().sha256, digest(entry.tar()).await.unwrap().1);
        drop(cloned);
        assert!(files_in(&f.work()).is_empty() && std::fs::read_dir(f.work()).unwrap().next().is_none(), "nothing left where clones are made");

        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote"], "the same HEAD: from the cache");
        assert_eq!(f.unpack(&cloned).await, ("hello\n".to_owned(), first.clone()));
        drop(cloned);
        assert!(entry.tar().is_file(), "the cache keeps its own");
        assert!(std::fs::read_dir(f.work()).unwrap().next().is_none());

        f.commit("again\n");
        let second = f.head();
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote", "fetch"], "moved on: only what is new asked for");
        assert!(!entry.tar().exists(), "the old commit's tarball let go, no other made yet");
        assert_eq!(f.unpack(&cloned).await, ("again\n".to_owned(), second.clone()));
        drop(cloned);
        assert!(std::fs::read_to_string(entry.meta()).unwrap().contains(&second) && entry.load().unwrap().head.oid == second);
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote"]);
        assert_eq!(f.unpack(&cloned).await, ("again\n".to_owned(), second));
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
            assert_eq!(f.unpack(&cloned.unwrap()).await, ("hello\n".to_owned(), first.clone()));
        }
        // After them, a new commit is seen at once.
        f.commit("again\n");
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote", "fetch"]);
        assert_eq!(f.unpack(&cloned).await.0, "again\n");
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
            assert_eq!(f.unpack(&cloned.unwrap()).await.0, "hello\n");
        }
        let calls = f.calls();
        assert!(!calls.is_empty() && calls.len() <= 3 && calls.iter().all(|c| c == "ls-remote"), "{calls:?}");
        assert!(before.elapsed() < Duration::from_secs(15), "{:?}", before.elapsed());
        // One after asks again, and is refused at once.
        f.fail("ls-remote", "401", None);
        assert!(f.fetch(&seed).await.is_err());
        assert_eq!(f.calls(), ["ls-remote"]);
        assert!(!f.entry(&seed).mirror().exists() && !f.entry(&seed).meta().exists());
    }

    /// A seeding sends from its own copy of the mirror, whatever becomes of
    /// that meanwhile; a mirror gone, or found broken, is cloned afresh, never
    /// sent; and none is pruned while a seeding holds it.
    #[tokio::test]
    async fn a_mirror_pruned_or_broken_meanwhile_is_cloned_afresh_never_sent() {
        let f = Remote::new("pinned");
        let seed = seed_of(None);
        let first = f.fetch(&seed).await.unwrap();
        f.commit("again\n");
        let second = f.fetch(&seed).await.unwrap();
        let entry = f.entry(&seed);
        entry.evict();
        assert_eq!(f.unpack(&second).await, ("again\n".to_owned(), f.head()), "from its own copy");
        assert_eq!(f.unpack(&first).await.0, "hello\n");
        assert!(files_in(&entry.dir).is_empty(), "nothing cached beside a mirror that is gone: {:?}", files_in(&entry.dir));
        f.calls();

        // Gone while the forge is asked.
        drop(f.fetch(&seed).await.unwrap());
        assert_eq!(f.calls(), ["clone"]);
        std::fs::write(f.ctl.join("ls-remote.rm"), entry.mirror().display().to_string()).unwrap();
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote", "clone"]);
        assert_eq!(f.unpack(&cloned).await.0, "again\n");
        std::fs::remove_file(f.ctl.join("ls-remote.rm")).unwrap();
        assert!(entry.load().is_some());

        // Its packs broken in place (the same size): found as all of it is
        // packed, noted, and cloned afresh by the next.
        let wreck = || {
            entry.evict_tar();
            for pack in files_in(&entry.mirror().join("objects")).into_iter().filter(|p| p.extension().is_some_and(|e| e == "pack")) {
                let len = std::fs::metadata(&pack).unwrap().len() as usize;
                std::fs::remove_file(&pack).unwrap();
                std::fs::write(&pack, vec![b'x'; len]).unwrap();
            }
        };
        wreck();
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote"]);
        assert!(matches!(cloned.pack(&f.limits, tokio::time::Instant::now() + Duration::from_secs(30)).await, Err(PackFail::Broken(_))));
        assert!(entry.load().is_none(), "noted");
        f.fail("clone", "503", None);
        assert!(f.fetch(&seed).await.is_err(), "never sent, even with the forge failing");
        f.heal();
        f.calls();
        assert_eq!(f.unpack(&f.fetch(&seed).await.unwrap()).await.0, "again\n");
        assert_eq!(f.calls(), ["clone"]);

        // Broken so that Git cannot fetch into it (its forge neither failing
        // nor refusing, whatever its key's note says): cloned afresh at once.
        f.commit("third\n");
        std::fs::write(entry.mirror().join("config"), "[core\n").unwrap();
        let noted = Seed { token_note: Some("authentication failed on the laptop".into()), ..seed.clone() };
        assert_eq!(f.unpack(&f.fetch(&noted).await.unwrap()).await.0, "third\n");
        assert_eq!(f.calls(), ["ls-remote", "fetch", "clone"]);
        // What a fetch killed part way left is no such thing.
        f.commit("fourth\n");
        std::fs::write(entry.mirror().join("shallow.lock"), "").unwrap();
        std::fs::write(entry.mirror().join("objects/pack/tmp_pack_x"), "half").unwrap();
        assert_eq!(f.unpack(&f.fetch(&seed).await.unwrap()).await.0, "fourth\n");
        assert_eq!(f.calls(), ["ls-remote", "fetch"]);
        assert!(!entry.mirror().join("objects/pack/tmp_pack_x").exists());

        // Its tarball broken: never sent, made again of the mirror.
        let bytes = std::fs::metadata(entry.tar()).unwrap().len() as usize;
        std::fs::write(entry.tar(), vec![b'x'; bytes]).unwrap();
        assert_eq!(f.unpack(&f.fetch(&seed).await.unwrap()).await.0, "fourth\n");
        assert_eq!(f.calls(), ["ls-remote"]);

        // Held by a seeding: never pruned; let go, it may be.
        let held = cache_slot(&entry.dir, &entry.key);
        prune_cache(&entry.dir, 0, None, false);
        prune_cache(&entry.dir, 0, None, true);
        assert!(entry.load().is_some() && entry.tar().exists(), "held: kept");
        drop(held);
        prune_cache(&entry.dir, 0, None, false);
        assert!(!entry.mirror().exists() && !entry.tar().exists(), "let go: pruned");
    }

    /// Each commit the forge moves on to is fetched into the one mirror,
    /// which keeps those before: what is packed whole is the last alone, as
    /// if just cloned. Past [`MIRROR_HEADS_MOST`], where it cannot be made
    /// anew, or its size, it is cloned afresh. Its config never holds a key.
    #[tokio::test]
    async fn a_mirror_is_brought_forward_and_what_is_sent_is_its_head_alone() {
        let f = Remote::new("mirror");
        let seed = seed_of(Some("ghp_tokenAlpha123"));
        std::fs::write(f.src.join("blob"), noise(400_000)).unwrap();
        ok(git(&f.src, &["add", "blob"]));
        f.commit("one\n");
        let entry = f.entry(&seed);
        drop(f.fetch(&seed).await.unwrap());
        let made = std::fs::metadata(entry.mirror().join("config")).unwrap().modified().unwrap();
        let cold = size_of(&entry.mirror());
        let mut heads = vec![f.head()];
        f.calls();
        for text in ["two\n", "three\n", "four\n"] {
            f.commit(text);
            heads.push(f.head());
            let cloned = f.fetch(&seed).await.unwrap();
            assert_eq!(f.calls(), ["ls-remote", "fetch"], "{text:?}");
            assert_eq!(f.unpack(&cloned).await, (text.to_owned(), f.head()));
            let packed = std::fs::metadata(&cloned.packed).unwrap().len();
            assert!(packed < cold + 100_000, "its HEAD alone: {packed} of {cold}");
            let alone = f.root.join("alone");
            std::fs::create_dir_all(&alone).unwrap();
            assert!(std::process::Command::new("tar").arg("-xf").arg(&cloned.packed).arg("-C").arg(&alone).status().unwrap().success());
            assert_eq!(ok(git(&alone, &["for-each-ref", "--format=%(refname) %(objectname)"])), format!("refs/heads/main {}", f.head()));
            assert_eq!(ok(git(&alone, &["rev-list", "--all", "--count"])), "1");
            ok(git(&alone, &["fsck"]));
            std::fs::remove_dir_all(&alone).unwrap();
        }
        assert_eq!(std::fs::metadata(entry.mirror().join("config")).unwrap().modified().unwrap(), made, "never cloned again");
        assert!(size_of(&entry.mirror()) < cold + 100_000, "only what was new came");
        for head in &heads {
            ok(git(&entry.mirror(), &["cat-file", "-e", &format!("{head}^{{commit}}")]));
        }
        let config = std::fs::read_to_string(entry.mirror().join("config")).unwrap();
        assert!(config.contains("url = ") && !config.contains('@') && !config.contains("ghp_"), "{config}");

        // Back to a commit it was at before, and its branch renamed.
        ok(git(&f.src, &["reset", "-q", "--hard", &heads[1]]));
        ok(git(&f.src, &["branch", "-m", "trunk"]));
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(cloned.head.get(), Some(&HeadRef { oid: heads[1].clone(), symref: Some("refs/heads/trunk".into()) }));
        ok(git(&f.src, &["branch", "-m", "main"]));
        f.calls();

        // Too many kept, and not to be made anew: one is not there.
        for n in 0..MIRROR_HEADS_MOST {
            std::fs::write(entry.mirror().join(MIRROR_HEADS).join(format!("{n:040x}")), &heads[0]).unwrap();
        }
        f.commit("five\n");
        assert_eq!(f.unpack(&f.fetch(&seed).await.unwrap()).await.0, "five\n");
        assert_eq!((f.calls(), entry.heads_kept()), (vec!["ls-remote".to_owned(), "clone".to_owned()], 0));
        // Too large with all it keeps: cloned again, never said to be the
        // repository's own size.
        std::fs::write(entry.mirror().join("objects/pack/more"), noise(300_000)).unwrap();
        let limits = SeedLimits { most_bytes: size_of(&entry.mirror()) - 1, ..f.limits.clone() };
        assert!(clone_on_hub_with(&seed, &limits, Duration::from_secs(30), FAST).await.is_ok());
        assert_eq!(f.calls(), ["ls-remote", "clone"]);
        // Its forge refuses the fetch: dropped, and said.
        f.commit("six\n");
        f.fail("fetch", "403", None);
        assert!(f.fetch(&seed).await.is_err_and(|why| why.contains("403")));
        assert_eq!(f.calls(), ["ls-remote", "fetch"], "never asked again another way");
        assert!(!entry.mirror().exists());
    }

    /// A mirror that keeps too many commits, or too much, is made anew from
    /// itself, and never cloned again: it keeps its last ones, and the one
    /// every sandbox of a warm base is brought forward from however old, and
    /// is whole. It is no newer for it.
    #[tokio::test]
    async fn a_mirror_that_keeps_too_much_is_made_anew_without_its_forge() {
        let f = Remote::new("thin");
        let seed = seed_of(None);
        let entry = f.entry(&seed);
        let first = f.head();
        drop(f.fetch(&seed).await.unwrap());
        // The commit a warm base has is neither its first nor among its last.
        f.commit("base\n");
        let base = f.head();
        drop(f.fetch(&seed).await.unwrap());
        // Many more, of a file each, brought there at once.
        let mut heads = Vec::new();
        for n in 0..MIRROR_HEADS_MOST {
            std::fs::write(f.src.join("n"), noise(1_000 + n)).unwrap();
            ok(git(&f.src, &["add", "n"]));
            ok(git(&f.src, &["commit", "-q", "-m", "more"]));
            heads.push(f.head());
        }
        let src = format!("file://{}", f.src.display());
        let specs: Vec<String> = heads.iter().map(|oid| format!("{oid}:{MIRROR_HEADS}/{oid}")).collect();
        let mut bring = vec!["-c", "protocol.file.allow=always", "-c", "gc.auto=0", "fetch", "-q", "--depth=1", "--no-tags", src.as_str()];
        bring.extend(specs.iter().map(String::as_str));
        ok(git(&entry.mirror(), &bring));
        let old = |n: usize| Duration::from_secs(3600 - n as u64);
        for (n, oid) in std::iter::once(&base).chain(&heads).enumerate() {
            set_age(&entry.mirror().join(MIRROR_HEADS).join(oid), old(n));
        }
        CacheEntry::note_head(&entry.mirror(), &HeadRef { oid: heads[MIRROR_HEADS_MOST - 1].clone(), symref: Some("refs/heads/main".into()) }, size_of(&entry.mirror())).unwrap();
        entry.note_used(&base);
        // Nothing of a commit it was never brought to.
        entry.note_used(&"a".repeat(40));
        entry.note_used("../../escaped");
        assert!(entry.heads_kept() > MIRROR_HEADS_MOST);
        let holds = |oid: &str| git(&entry.mirror(), &["cat-file", "-e", &format!("{oid}^{{commit}}")]).status.success();
        assert!(holds(&first) && holds(&heads[0]));

        f.commit("last\n");
        f.calls();
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote", "fetch"], "never cloned again");
        assert_eq!(f.unpack(&cloned).await, ("last\n".to_owned(), f.head()));
        assert!(holds(&base) && holds(&f.head()) && heads[MIRROR_HEADS_MOST - MIRROR_HEADS_KEPT..].iter().all(|oid| holds(oid)), "the last, and the one used");
        assert!(!holds(&heads[0]) && !holds(&first), "the others gone");
        assert!(entry.heads_kept() <= MIRROR_HEADS_KEPT + 2, "{}", entry.heads_kept());
        ok(git(&entry.mirror(), &["fsck"]));
        // What changed since the warm base's is still worked out here alone.
        let head = cloned.head.get().unwrap();
        assert!(delta_on_hub(&seed, &f.limits, &cloned, head, &base, tokio::time::Instant::now() + PLENTY).await.is_ok());
        assert!(f.calls().is_empty());

        // Too large with all of them, though the forge has nothing new: as
        // few as it can, and as old as it was.
        let cached = entry.load().unwrap();
        set_age(&entry.mark(), Duration::from_secs(7200));
        entry.thin(&f.limits, &cloned.dir, &cached, MIRROR_HEADS_LEAST, (PLENTY, Spell::Limit)).await.unwrap();
        let now = entry.load().unwrap();
        assert!(now.bytes < cached.bytes && now.head == cached.head && now.age > Duration::from_secs(7000), "{:?}", now.age);
        assert!(entry.heads_kept() <= MIRROR_HEADS_LEAST + 2 && holds(&base));
        assert_eq!(f.unpack(&f.fetch(&seed).await.unwrap()).await.0, "last\n");
        assert_eq!(f.calls(), ["ls-remote"]);
        // One that cannot be is left as it was, and nothing half made.
        std::fs::write(entry.mirror().join(MIRROR_HEADS).join("b".repeat(40)), "").unwrap();
        assert!(entry.thin(&f.limits, &cloned.dir, &now, MIRROR_HEADS_KEPT, (PLENTY, Spell::Limit)).await.is_err());
        assert!(entry.load().is_some() && std::fs::read_dir(&entry.dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(".tmp-")));
    }

    /// What was fetched ahead of a seeding is what it sends, its forge asked
    /// nothing more, for as long as it is held, and it is whole; a seeding
    /// whose sandbox was asked for since asks the forge itself.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn what_was_fetched_ahead_is_what_the_seeding_sends() {
        const NOW: Retry = Retry { verified_window: Duration::ZERO, ..FAST };
        let f = Remote::new("ahead");
        let seed = seed_of(None);
        let limits = SeedLimits { since: Some(tokio::time::Instant::now()), ..f.limits.clone() };
        let ahead = fetch_ahead(std::slice::from_ref(&seed), &limits).await;
        assert_eq!(f.calls(), ["clone"]);
        f.commit("again\n");
        let sent = clone_on_hub_with(&seed, &limits, PLENTY, NOW).await.unwrap();
        assert!(std::sync::Arc::ptr_eq(&sent, &ahead._held[0].1) && f.calls().is_empty());

        // Asked for since.
        assert_eq!(f.unpack(&clone_on_hub_with(&seed, &f.limits, PLENTY, NOW).await.unwrap()).await.0, "again\n");
        assert_eq!(f.calls(), ["ls-remote", "fetch"]);

        // Found broken: never given to another.
        let limits = SeedLimits { since: Some(tokio::time::Instant::now()), ..f.limits.clone() };
        let ahead = fetch_ahead(std::slice::from_ref(&seed), &limits).await;
        f.calls();
        ahead._held[0].1.note_broken();
        assert_eq!(f.unpack(&clone_on_hub_with(&seed, &limits, PLENTY, NOW).await.unwrap()).await.0, "again\n");
        assert_eq!(f.calls(), ["clone"]);
        drop(ahead);

        // However long its sandbox took to be made.
        let (then, soon) = (tokio::time::Instant::now(), Duration::from_secs(1));
        let limits = SeedLimits { since: Some(then), ..f.limits.clone() };
        assert_eq!((limits.came(then + soon), limits.came(then + SINCE_MOST * 2)), (then, then + SINCE_MOST));
        assert_eq!((limits.came(then - soon), f.limits.came(then)), (then - soon, then));

        // Its forge failing: nothing is held, and the seeding asks again.
        f.fail("ls-remote", "403", Some(1));
        let ahead = fetch_ahead(std::slice::from_ref(&seed), &limits).await;
        assert!(ahead._held.is_empty());
        f.calls();
        assert!(clone_on_hub_with(&seed, &limits, PLENTY, NOW).await.is_ok());
        assert_eq!(f.calls(), ["clone"]);
    }

    /// A mirror one thread finds broken is cloned afresh for it, though
    /// another thread still holds a later copy of it, not yet found broken:
    /// that copy is of the same packs.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_copy_another_thread_holds_of_a_broken_mirror_is_never_given() {
        use std::os::unix::fs::PermissionsExt;
        let f = Remote::new("ahead-broken");
        let seed = seed_of(None);
        drop(f.fetch(&seed).await.unwrap());
        f.commit("two\n");
        let asked = || SeedLimits { since: Some(tokio::time::Instant::now()), ..f.limits.clone() };
        let (first, seeds) = (asked(), std::slice::from_ref(&seed));
        let ahead_one = fetch_ahead(seeds, &first).await;
        // Past what the first read of the forge answers.
        tokio::time::sleep(VERIFIED_COALESCE_WINDOW + Duration::from_millis(500)).await;
        let ahead_two = fetch_ahead(seeds, &asked()).await;
        let (one, two) = (ahead_one._held[0].1.clone(), &ahead_two._held[0].1);
        assert!(!std::sync::Arc::ptr_eq(&one, two), "a copy each");
        assert!(std::sync::Arc::ptr_eq(&ahead_one._held[0].0, &ahead_two._held[0].0), "one slot");
        assert_eq!(f.calls(), ["clone", "ls-remote", "fetch", "ls-remote"]);

        // Its packs cut short: every copy's too, their objects linked.
        let mut cut = 0;
        for path in files_in(&f.entry(&seed).mirror().join("objects").join("pack")).into_iter().filter(|path| path.extension().is_some_and(|ext| ext == "pack")) {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_len(20).unwrap();
            cut += 1;
        }
        assert!(cut > 0);

        let until = tokio::time::Instant::now() + PLENTY;
        let sent = packed_whole(&seed, &first, &SeedTimes::default(), one, until).await.unwrap_or_else(|fail| panic!("not made anew: {fail:?}"));
        assert_eq!(f.calls(), ["clone"]);
        assert_eq!(f.unpack(&sent).await, ("two\n".to_owned(), f.head()));
        // The mirror is whole again, and what was cloned is shared as before.
        assert!(!f.entry(&seed).is_broken());
        assert!(std::sync::Arc::ptr_eq(&clone_on_hub(&seed, &first, PLENTY).await.unwrap(), &sent) && f.calls().is_empty());
    }

    /// A warm base's seeding has longer than a thread's, and ends while its
    /// staging sandbox still lives, with time to save it.
    #[test]
    fn a_warm_bases_seeding_has_longer_than_a_threads() {
        let thread = SeedLimits { since: Some(tokio::time::Instant::now()), ..SeedLimits::default() };
        let base = thread.for_warm_base();
        assert!(base.total >= thread.total * 4 && base.clone >= thread.clone * 4 && base.since.is_none());
        assert!(base.total + Duration::from_secs(600) <= Duration::from_secs(crate::sandbox_warm::STAGING_TTL_S));
    }

    /// A time that ran out is said as what it was, never as `0 s`, and in
    /// words both a clone and a sandbox start are tried again for.
    #[test]
    fn a_time_that_ran_out_is_said_as_what_it_was() {
        let (short, long) = (Duration::from_millis(400), Duration::from_millis(29_900));
        for (within, spell, said) in [
            (long, Spell::Limit, "its clone took longer than 29 s (timed out)"),
            (short, Spell::Limit, "its clone took longer than a fraction of a second (timed out)"),
            (long, Spell::Left("its last try"), "its clone was not done in the 29 s its last try had left (timed out)"),
            (short, Spell::Left("this seeding"), "its clone was not done in the fraction of a second this seeding had left (timed out)"),
        ] {
            let why = out_of_time("its clone", within, spell);
            assert_eq!(why, said);
            assert!(is_transient_git_error(&why) && crate::runner::sandbox_says_transient(&why), "{why}");
            assert_eq!(says_clone_too_slow(&why), spell == Spell::Limit, "slow only past a limit: {why}");
        }
    }

    /// Packing cut by the seeding's own time says so, never as the most
    /// packing may take.
    #[tokio::test]
    async fn packing_out_of_the_seedings_time_says_what_it_had_left() {
        let f = Remote::new("pack-time");
        let seed = seed_of(None);
        drop(f.fetch(&seed).await.unwrap());
        // From the mirror, so its `HEAD` is packed alone, by Git.
        f.commit("again\n");
        let cloned = f.fetch(&seed).await.unwrap();
        f.hold("pack-objects");
        let why = match cloned.pack(&f.limits, tokio::time::Instant::now() + Duration::from_secs(1)).await {
            Err(PackFail::Other(why)) => why,
            Err(PackFail::Broken(why)) => panic!("said as broken: {why}"),
            Ok(()) => panic!("packed while held"),
        };
        assert_eq!(why, "packing its clone was not done in the 1 s this seeding had left (timed out)");
        assert!(crate::runner::sandbox_says_transient(&why), "{why}");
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
        assert_eq!(f.unpack(&long.expect("the one with time is sent it")).await.0, "hello\n");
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
        f.hold("fetch");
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
            f.let_go("fetch");
        });
        let long: Vec<_> = long.into_iter().map(|got| got.expect("one with time is sent the clone")).collect();
        assert!(long.iter().all(|cloned| std::sync::Arc::ptr_eq(cloned, &long[0])), "one clone, shared");
        assert_eq!(f.unpack(&long[0]).await, ("again\n".to_owned(), f.head()));
        assert_eq!(f.calls(), ["ls-remote", "fetch"], "asked and fetched once for all 49");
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

        f.hold("fetch");
        for _ in 0..4 {
            assert!(clone_on_hub_with(&seed, &f.limits, Duration::from_millis(100), FAST).await.is_err());
        }
        f.let_go("fetch");
        let (entry, head) = (f.entry(&seed), f.head());
        let caught_up = async {
            while entry.load().is_none_or(|cached| cached.head.oid != head) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(30), caught_up).await.expect("cached with no one waiting");
        assert_eq!(f.calls(), ["ls-remote", "fetch"]);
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
            assert!(why.starts_with("its clone took longer than") && why.ends_with(" (timed out)"), "{why}");
            assert!(says_clone_too_slow(&why), "{why}");
        }
        assert_eq!(f.calls(), ["clone"]);
        f.let_go("clone");
        assert_eq!(f.unpack(&f.fetch(&seed).await.unwrap()).await.0, "hello\n");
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
        f.hold("clone");
        let later = async {
            // The first has read the source, and is not done before this one
            // waits for it, however long either takes.
            while !f.ctl.join("clone.held").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            f.commit("again\n");
            tokio::time::sleep(retry.verified_window + Duration::from_millis(100)).await;
            let let_go = async {
                tokio::time::sleep(Duration::from_millis(100)).await;
                f.let_go("clone");
            };
            tokio::join!(clone_on_hub_with(&seed, &f.limits, PLENTY, retry), let_go).0
        };
        let (holder, waiter) = tokio::join!(clone_on_hub_with(&seed, &f.limits, PLENTY, retry), later);
        assert_eq!(f.unpack(&holder.unwrap()).await, ("hello\n".to_owned(), first));
        assert_eq!(f.unpack(&waiter.unwrap()).await, ("again\n".to_owned(), f.head()), "the new commit, read by the one that waited");
        assert_eq!(f.calls(), ["clone", "ls-remote", "fetch"]);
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
        assert_eq!(f.unpack(&cloned).await.0, "hello\n");
        drop(cloned);

        // Moved on, and its fetch failing for a while: the cache too.
        f.heal();
        f.commit("again\n");
        f.fail("fetch", "503", None);
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote", "fetch", "fetch", "fetch"]);
        assert_eq!(f.unpack(&cloned).await.0, "hello\n");
        drop(cloned);

        // Older than a day: never.
        f.heal();
        f.fail("ls-remote", "503", None);
        set_age(&f.entry(&seed).mark(), CACHE_STALE_MAX + Duration::from_secs(3600));
        let why = f.fetch(&seed).await.err().unwrap();
        assert!(why.starts_with("its clone failed: fatal: unable to access") && why.contains("503"), "{why}");
        assert!(std::fs::read_dir(f.work()).unwrap().next().is_none());
        assert!(f.entry(&seed).load().is_some(), "kept, for once the forge is back");
        // Nor where it cannot be brought forward: of no more use, let go.
        f.heal();
        f.fail("fetch", "503", None);
        assert!(f.fetch(&seed).await.is_err());
        assert!(!f.entry(&seed).mirror().exists());
    }

    /// Two repositories (`acme/site`, `acme/api`), each reached through a
    /// machine asked for its key: a CLI account, or (`profile`) a GitHub
    /// profile. The machine is not connected until its line is put in
    /// `outbox`.
    struct Asking {
        w: World,
        project: ProjectId,
        node: NodeId,
        who: Principal,
        /// The id of its account, or its profile.
        id: String,
        profile: bool,
        outbox: crate::outbox::Outbox,
        files: std::sync::Arc<crate::files::Files>,
        forges: std::sync::Arc<crate::git::Forges>,
    }

    impl Asking {
        fn new(name: &str, profile: bool) -> Asking {
            use pill_proto::integrations_exec::{INTEGRATION_EXEC_FEATURE, INTEGRATION_GIT_TOKEN_FEATURE};
            let mut w = World::new(name);
            let node = w.run("node.pair", serde_json::json!({ "name": "the laptop", "public_key": format!("sha256:{}", "7c".repeat(32)) }));
            w.mirror();
            let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
            let (id, by) = if profile {
                w.run("integration.connect", serde_json::json!({ "integration_id": "github", "default_node": node }));
                let id = w.run("integration.profile_add", serde_json::json!({ "integration_id": "github", "name": "Personal", "account_label": "octo", "capability_tier": "standard" }));
                w.run("integration.set_access", serde_json::json!({ "place": { "kind": "project", "project": project }, "integration_id": "github", "profiles": [{ "profile": id, "max_capability_tier": "standard" }] }));
                (id.clone(), serde_json::json!({ "profile": id }))
            } else {
                let id = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "github.com", "login": "octo", "sign_in": { "kind": "cli", "node": node, "program": "gh" } }));
                (id.clone(), serde_json::json!({ "git_account": id }))
            };
            let repos: Vec<serde_json::Value> = ["acme/site", "acme/api"]
                .iter()
                .map(|repo| {
                    let mut link = by.clone();
                    link["repo"] = serde_json::json!(repo);
                    link
                })
                .collect();
            w.run("project.set_repos", serde_json::json!({ "project": project, "repos": repos }));
            let node: NodeId = node.parse().unwrap();
            let outbox = crate::outbox::Outbox::default();
            let files = crate::files::Files::new(outbox.clone(), w.keys.clone());
            files.note_features(&node, &[INTEGRATION_EXEC_FEATURE.to_owned(), INTEGRATION_GIT_TOKEN_FEATURE.to_owned()], false);
            let shapes = crate::forges::load(None).unwrap();
            let setup = std::sync::Arc::new(crate::setup::Setup::with_forges(shapes.clone()));
            let forges = crate::git::Forges::new(files.clone(), setup, w.keys.clone(), shapes, Vec::new());
            let project: ProjectId = project.parse().unwrap();
            let who = Principal::of(&seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap()[0]).unwrap();
            Asking { project, node, who, id, profile, outbox, files, forges, w }
        }

        /// Its seeds, as planned and then asked for within `budget`.
        async fn asked(&self, budget: Duration) -> Vec<Seed> {
            let mut seeds = seeds_of(&self.w.store, &self.w.keys, &self.project, &in_sandbox()).unwrap();
            resolve_cli_tokens(&mut seeds, &self.forges, &self.w.keys, budget).await;
            assert_eq!(seeds.len(), 2);
            seeds
        }

        /// [`Asking::asked`], with each ask its machine is sent (`sent`)
        /// answered: a key, or what its tool said failing. `first` runs just
        /// before each answer.
        async fn answered(&self, sent: &mut tokio::sync::mpsc::Receiver<crate::outbox::Out>, said: Result<&str, &str>, first: impl Fn()) -> Vec<Seed> {
            use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationResult, SecretString};
            use pill_proto::wire::{ForgeFrame, HubFrame, NodeFrame};
            let answers = async {
                while let Some(out) = sent.recv().await {
                    let crate::outbox::Out::Frame(text) = out else { continue };
                    let answer = match serde_json::from_str::<HubFrame>(&text) {
                        Ok(HubFrame::Integration(order)) => {
                            let result = match said {
                                Ok(token) => IntegrationResult::GitToken { token: SecretString::new(token) },
                                Err(reason) => IntegrationResult::Refused { reason: reason.into() },
                            };
                            NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result })
                        }
                        Ok(HubFrame::ForgeCall(order)) => NodeFrame::Forge(match said {
                            Ok(token) => {
                                let hosts = serde_json::json!({ "hosts": { "github.com": [{ "state": "success", "active": true, "login": "octo", "token": token }] } });
                                ForgeFrame { id: order.id, items: vec![serde_json::from_value(hosts).unwrap()], error: None }
                            }
                            Err(error) => ForgeFrame { id: order.id, items: Vec::new(), error: Some(error.into()) },
                        }),
                        _ => continue,
                    };
                    first();
                    self.files.answered(&self.node, answer);
                }
                std::future::pending::<()>().await
            };
            tokio::select! {
                seeds = self.asked(Duration::from_secs(20)) => seeds,
                () = answers => unreachable!(),
            }
        }

        /// [`Asking::asked`] of a CLI account's machine that answers each
        /// ask with `items` and what its tool wrote, failing, and (`leaves`)
        /// goes away right after its first answer; and how many asks it was
        /// sent.
        async fn asked_of_a_cli(&self, items: &[serde_json::Value], error: Option<&str>, leaves: bool) -> (Vec<Seed>, usize) {
            use pill_proto::wire::{ForgeFrame, HubFrame, NodeFrame};
            let (line, mut sent) = self.outbox.line();
            self.outbox.put(&self.node, self.outbox.next_conn(&self.node), line);
            let calls = std::cell::Cell::new(0);
            let answers = async {
                while let Some(out) = sent.recv().await {
                    let crate::outbox::Out::Frame(text) = out else { continue };
                    let Ok(HubFrame::ForgeCall(order)) = serde_json::from_str::<HubFrame>(&text) else { continue };
                    calls.set(calls.get() + 1);
                    let items = items.iter().map(|item| serde_json::from_value(item.clone()).unwrap()).collect();
                    self.files.answered(&self.node, NodeFrame::Forge(ForgeFrame { id: order.id, items, error: error.map(str::to_owned) }));
                    if leaves {
                        self.outbox.drop_node(&self.node, "gone");
                    }
                }
                std::future::pending::<()>().await
            };
            let seeds = tokio::select! {
                seeds = self.asked(Duration::from_secs(20)) => seeds,
                () = answers => unreachable!(),
            };
            self.outbox.drop_node(&self.node, "done");
            (seeds, calls.get())
        }

        /// Its machine paired under another name.
        fn rename(&self, name: &str) {
            let mut nodes = self.w.store.all::<pill_proto::Node>().unwrap();
            nodes.iter_mut().filter(|n| n.id == self.node).for_each(|n| n.name = name.into());
            self.w.keys.mirror(&nodes, &[]);
        }

        /// Its machine connected: what it is sent.
        fn connect(&self) -> tokio::sync::mpsc::Receiver<crate::outbox::Out> {
            let (line, sent) = self.outbox.line();
            self.outbox.put(&self.node, 1, line);
            sent
        }

        fn revoke(&self) {
            let mut nodes = self.w.store.all::<pill_proto::Node>().unwrap();
            nodes.iter_mut().filter(|n| n.id == self.node).for_each(|n| n.revoked = true);
            self.w.keys.mirror(&nodes, &[]);
        }

        /// `seed`, with the key its machine gave while it was there.
        fn given(&self, seed: &Seed, token: &str) -> Seed {
            Seed { token: Some(token.into()), token_note: None, asked: Asked::Given(self.who.clone()), ..seed.clone() }
        }
    }

    /// A CLI account's or a forge profile's machine away: what was cloned
    /// with its key is sent for a day, the forge not asked; no key is ever
    /// in what is kept. Older, or never cloned: cloned with no key as
    /// before, and its failure says why there was none.
    #[tokio::test]
    async fn what_a_key_cloned_is_sent_while_its_machine_is_away() {
        for profile in [false, true] {
            let a = Asking::new(if profile { "away-profile" } else { "away-cli" }, profile);
            let f = Remote::new(if profile { "away-profile-git" } else { "away-cli-git" });
            let away = a.asked(Duration::from_secs(5)).await;
            assert!(away.iter().all(|s| s.asked == Asked::Away(a.who.clone()) && s.token.is_none() && s.token_note.is_some()), "{away:?}");
            drop(f.fetch(&a.given(&away[0], "gho_tokenAlpha123")).await.unwrap());
            assert_eq!(f.calls(), ["clone"]);

            // The forge would refuse one with no key: it is never asked.
            f.commit("moved on\n");
            for op in ["ls-remote", "clone", "fetch"] {
                f.fail(op, "user", None);
            }
            let cloned = f.fetch(&away[0]).await.unwrap();
            assert!(f.calls().is_empty(), "nothing asked of the forge");
            assert_eq!(f.unpack(&cloned).await.0, "hello\n");
            drop(cloned);
            let kept = files_in(&f.cache());
            assert_eq!(kept.iter().filter(|path| path.extension().is_some_and(|e| e == WHOSE)).count(), 1, "{kept:?}");
            for path in &kept {
                assert!(!path.display().to_string().contains("tokenAlpha") && !String::from_utf8_lossy(&std::fs::read(path).unwrap()).contains("tokenAlpha"), "{}", path.display());
            }
            // Kept as the hub starts again.
            sweep(&f.work());
            assert!(f.fetch(&away[0]).await.is_ok());
            assert!(f.calls().is_empty());

            // Its other repository, never cloned with that key.
            let why = f.fetch(&away[1]).await.err().unwrap();
            assert!(why.starts_with("its clone failed (") && why.contains("the laptop") && why.contains("could not read Username"), "{why}");
            assert_eq!(f.calls(), ["clone"]);

            // Older than a day, whichever of the two is: never.
            let given = a.given(&away[0], "gho_tokenAlpha123");
            let (entry, whose) = (f.entry(&given), WhoseClone::of(&f.limits, &away[0]).unwrap());
            for file in [entry.mark(), whose.path()] {
                assert!(f.fetch(&away[0]).await.is_ok());
                set_age(&file, CACHE_STALE_MAX + Duration::from_secs(60));
                assert!(f.fetch(&away[0]).await.is_err(), "{}", file.display());
                assert!(entry.load().is_some(), "kept, for its key once it is back");
                set_age(&file, Duration::from_secs(60));
            }
            // Nor one larger than may be sent.
            let small = SeedLimits { most_bytes: 1, ..f.limits.clone() };
            assert!(clone_on_hub_with(&away[0], &small, PLENTY, FAST).await.is_err());
            assert!(f.fetch(&away[0]).await.is_ok());
        }
    }

    /// Its machine revoked, before it is asked or while it is: never away,
    /// so nothing cached is sent, nor found again.
    #[tokio::test]
    async fn a_machine_revoked_is_never_away_and_nothing_cached_is_sent() {
        for profile in [false, true] {
            for meanwhile in [false, true] {
                let name = format!("revoked-{profile}-{meanwhile}");
                let a = Asking::new(&name, profile);
                let f = Remote::new(&format!("{name}-git"));
                // Connected, and never answering.
                let mut sent = a.connect();
                let away = a.asked(Duration::from_millis(300)).await;
                assert!(away.iter().all(|s| s.asked == Asked::Away(a.who.clone())), "{away:?}");
                drop(f.fetch(&a.given(&away[0], "gho_tokenAlpha123")).await.unwrap());
                assert!(f.fetch(&away[0]).await.is_ok());
                while sent.try_recv().is_ok() {}

                let revoked = if meanwhile {
                    let revoke = async {
                        while !matches!(sent.recv().await, Some(crate::outbox::Out::Frame(_))) {}
                        a.revoke();
                    };
                    tokio::join!(a.asked(Duration::from_millis(500)), revoke).0
                } else {
                    a.revoke();
                    a.asked(Duration::from_millis(500)).await
                };
                assert!(revoked.iter().all(|s| s.token.is_none() && s.asked == Asked::Refused(a.who.clone())), "{revoked:?}");
                f.fail("clone", "user", None);
                f.calls();
                assert!(f.fetch(&revoked[0]).await.is_err());
                assert_eq!(f.calls(), ["clone"], "asked with no key, as with nothing cached");
                assert!(f.fetch(&away[0]).await.is_err(), "nor is it found again");
            }
        }
    }

    /// What one account's or profile's key cloned is never sent for
    /// another's, for the same login elsewhere, for one no machine was asked
    /// of (out of reach, not given to the project) or for none.
    #[tokio::test]
    async fn what_a_key_cloned_is_never_sent_for_another_whose_machine_is_away() {
        let f = Remote::new("whose");
        let account = cli_principal;
        let profile = profile_principal;
        let given = |who: Principal, token: &str| Seed { asked: Asked::Given(who), ..seed_of(Some(token)) };
        let away = |who: Principal| Seed { asked: Asked::Away(who), token_note: Some("gh on the laptop is offline".into()), ..seed_of(None) };
        drop(f.fetch(&given(account('V'), "ghp_tokenAlpha123")).await.unwrap());
        f.fail("clone", "user", None);
        f.calls();
        for other in [
            away(account('W')),
            // The same id, of another kind.
            away(profile('V')),
            Seed { user: "mallory".into(), ..away(account('V')) },
            Seed { url: "https://forge.invalid/acme/api.git".into(), ..away(account('V')) },
            Seed { asked: Asked::Unknown, ..away(account('V')) },
            Seed { asked: Asked::Given(account('V')), ..away(account('V')) },
            seed_of(None),
        ] {
            assert!(f.fetch(&other).await.is_err(), "{other:?}");
            assert_eq!(f.calls(), ["clone"], "{other:?}");
        }
        assert!(f.fetch(&away(account('V'))).await.is_ok(), "its own, untouched by them");
        assert!(f.calls().is_empty());

        // Another given the same key: found for it too, each for as long as
        // its own key was last taken.
        f.heal();
        drop(f.fetch(&given(profile('V'), "ghp_tokenAlpha123")).await.unwrap());
        assert!(f.fetch(&away(profile('V'))).await.is_ok());
        let whose = WhoseClone::of(&f.limits, &away(account('V'))).unwrap();
        set_age(&whose.path(), CACHE_STALE_MAX + Duration::from_secs(60));
        drop(f.fetch(&given(profile('V'), "ghp_tokenAlpha123")).await.unwrap());
        f.fail("clone", "user", None);
        assert!(f.fetch(&away(account('V'))).await.is_err(), "the other's key never makes it last longer");
        assert!(f.fetch(&away(profile('V'))).await.is_ok());

        // A note that is not one, or whose clone is gone: nothing sent, and
        // let go with it.
        let whose = WhoseClone::of(&f.limits, &away(profile('V'))).unwrap();
        for text in ["", "pill-seed-whose v1\n", "pill-seed-whose v1\nkey ../../elsewhere\n", "pill-seed-whose v0\nkey 0\n"] {
            std::fs::write(whose.path(), text).unwrap();
            assert!(whose.entry().is_none() && f.fetch(&away(profile('V'))).await.is_err(), "{text:?}");
        }
        prune_cache(&f.cache(), CACHE_MAX_BYTES, None, false);
        assert!(!whose.path().exists());
        f.heal();
        let keyed = given(profile('V'), "ghp_tokenAlpha123");
        drop(f.fetch(&keyed).await.unwrap());
        assert!(whose.entry().is_some());
        f.entry(&keyed).evict();
        // Kept while a refresh may be putting its mirror in place.
        let busy = cache_slot(&f.cache(), &f.entry(&keyed).key);
        prune_cache(&f.cache(), CACHE_MAX_BYTES, None, false);
        assert!(whose.path().exists());
        drop(busy);
        prune_cache(&f.cache(), CACHE_MAX_BYTES, Some(&f.entry(&keyed).key), false);
        assert!(whose.path().exists());
        prune_cache(&f.cache(), CACHE_MAX_BYTES, None, false);
        assert!(!whose.path().exists());
    }

    /// An account or profile whose machine, login, host, tool or folder there
    /// is another than its clone was made with finds none of it, though its
    /// id, its address and its Git user (GitLab's is always `oauth2`) are the
    /// same.
    #[tokio::test]
    async fn what_a_key_cloned_is_never_sent_once_its_login_or_machine_is_another() {
        let f = Remote::new("rebound");
        let given = |who: &Principal| Seed { user: "oauth2".into(), asked: Asked::Given(who.clone()), ..seed_of(Some("glpat-tokenAlpha123")) };
        let away = |who: &Principal| Seed { user: "oauth2".into(), asked: Asked::Away(who.clone()), ..seed_of(None) };
        let cli = |change: fn(&mut CliAsk)| {
            let mut who = cli_principal('V');
            who.cli.iter_mut().for_each(change);
            who
        };
        let profile = |change: fn(&mut ProfileAsk)| {
            let mut who = profile_principal('V');
            who.profile.iter_mut().for_each(change);
            who
        };
        let both = Principal { cli: cli_principal('V').cli, ..profile_principal('V') };
        for who in [cli_principal('V'), profile_principal('V')] {
            drop(f.fetch(&given(&who)).await.unwrap());
        }
        f.fail("clone", "user", None);
        f.calls();
        for other in [
            cli(|ask| ask.login = "mallory".into()),
            cli(|ask| ask.node = "nod_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap()),
            cli(|ask| ask.host = "elsewhere.invalid".into()),
            cli(|ask| ask.program = "glab".into()),
            profile(|ask| ask.login = "mallory".into()),
            profile(|ask| ask.node = "nod_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap()),
            profile(|ask| ask.host = "elsewhere.invalid".into()),
            profile(|ask| ask.slug = "work".into()),
            profile(|ask| ask.integration_id = "forgejo".into()),
            both,
        ] {
            assert!(f.fetch(&away(&other)).await.is_err(), "{other:?}");
            assert_eq!(f.calls(), ["clone"], "{other:?}");
        }
        for who in [cli_principal('V'), profile_principal('V')] {
            assert!(f.fetch(&away(&who)).await.is_ok(), "its own, untouched by them");
        }
        assert!(f.calls().is_empty());

        // As the record has it: a GitLab account's login, its Git user the same.
        let mut w = World::new("rebound-gitlab");
        let node = w.run("node.pair", serde_json::json!({ "name": "the laptop", "public_key": format!("sha256:{}", "5a".repeat(32)) }));
        w.mirror();
        let id = w.run("git_account.add", serde_json::json!({ "forge": "gitlab", "host": "gitlab.com", "login": "octo", "sign_in": { "kind": "cli", "node": node, "program": "glab" } }));
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "acme/site", "git_account": id }] }));
        let project: ProjectId = project.parse().unwrap();
        let before = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap().remove(0);
        w.run("git_account.update", serde_json::json!({ "git_account": id, "login": "mallory" }));
        let after = seeds_of(&w.store, &w.keys, &project, &in_sandbox()).unwrap().remove(0);
        assert_eq!((&*before.user, &before.url), ("oauth2", &after.url));
        assert_eq!(before.user, after.user);
        let name = |seed: &Seed| WhoseClone::of(&f.limits, &away(&Principal::of(seed).unwrap())).unwrap().name;
        assert_ne!(name(&before), name(&after));
    }

    /// An account or profile moved to another machine, login or folder, and
    /// that machine away: nothing its first one cloned is sent, that one
    /// revoked or not.
    #[tokio::test]
    async fn one_moved_to_a_machine_that_is_away_finds_nothing_of_the_first() {
        for profile in [false, true] {
            let name = format!("moved-{profile}");
            let mut a = Asking::new(&name, profile);
            let f = Remote::new(&format!("{name}-git"));
            let away = a.asked(Duration::from_secs(5)).await;
            assert!(away.iter().all(|s| s.asked == Asked::Away(a.who.clone())), "{away:?}");
            drop(f.fetch(&a.given(&away[0], "gho_tokenAlpha123")).await.unwrap());
            assert!(f.fetch(&away[0]).await.is_ok());
            f.fail("clone", "user", None);
            f.calls();

            let other = a.w.run("node.pair", serde_json::json!({ "name": "the desktop", "public_key": format!("sha256:{}", "8d".repeat(32)) }));
            a.w.mirror();
            let id = a.id.clone();
            let changes = if a.profile {
                vec![serde_json::json!({ "profile": id, "slug": "work" }), serde_json::json!({ "profile": id, "account_label": "mallory" }), serde_json::json!({ "profile": id, "node": other })]
            } else {
                vec![serde_json::json!({ "git_account": id, "login": "mallory" }), serde_json::json!({ "git_account": id, "sign_in": { "kind": "cli", "node": other, "program": "gh" } })]
            };
            for change in changes {
                a.w.run(if a.profile { "integration.profile_update" } else { "git_account.update" }, change.clone());
                let moved = a.asked(Duration::from_secs(5)).await;
                assert!(moved.iter().all(|s| matches!(&s.asked, Asked::Away(who) if *who != a.who)), "{change}: {moved:?}");
                assert!(f.fetch(&moved[0]).await.is_err(), "{change}");
                assert_eq!(f.calls(), ["clone"], "{change}");
            }
            // Its first machine revoked: away still, as the new one is, and
            // still nothing of the first's.
            a.revoke();
            let moved = a.asked(Duration::from_secs(5)).await;
            assert!(moved.iter().all(|s| matches!(&s.asked, Asked::Away(who) if *who != a.who)), "{moved:?}");
            assert!(f.fetch(&moved[0]).await.is_err());
            assert_eq!(f.calls(), ["clone"]);
        }
    }

    /// A machine revoked as it gives its key: the key is not used, and what
    /// was cloned with it is never found again.
    #[tokio::test]
    async fn a_key_given_by_a_machine_revoked_meanwhile_is_not_used() {
        for profile in [false, true] {
            let name = format!("gave-{profile}");
            let a = Asking::new(&name, profile);
            let f = Remote::new(&format!("{name}-git"));
            let mut sent = a.connect();
            let given = a.answered(&mut sent, Ok("gho_tokenAlpha123"), || ()).await;
            assert!(given.iter().all(|s| s.token.as_deref() == Some("gho_tokenAlpha123") && s.asked == Asked::Given(a.who.clone())), "{given:?}");
            drop(f.fetch(&given[0]).await.unwrap());
            let away = Seed { token: None, token_note: Some("the laptop is away".into()), asked: Asked::Away(a.who.clone()), ..given[0].clone() };
            assert!(f.fetch(&away).await.is_ok());

            let revoked = a.answered(&mut sent, Ok("gho_tokenAlpha123"), || a.revoke()).await;
            for seed in &revoked {
                assert!(seed.token.is_none() && seed.asked == Asked::Refused(a.who.clone()), "{seed:?}");
                assert_eq!(seed.token_note.as_deref(), Some("the laptop was revoked as it gave its token, so that is not used; pair it again"));
            }
            f.fail("clone", "user", None);
            f.calls();
            assert!(f.fetch(&revoked[0]).await.is_err());
            assert_eq!(f.calls(), ["clone"], "asked with no key");
            assert!(f.fetch(&away).await.is_err(), "nor is it found again");
        }
    }

    /// A machine there whose tool cannot reach its forge for a while: nothing
    /// cached is sent, and it is kept for once the machine is away. Its forge
    /// refusing the key, whatever else is said with it, lets go of it.
    #[tokio::test]
    async fn a_tool_failing_for_a_while_keeps_what_its_key_cloned_and_a_refusal_drops_it() {
        for profile in [false, true] {
            let name = format!("failing-{profile}");
            let a = Asking::new(&name, profile);
            let f = Remote::new(&format!("{name}-git"));
            let mut sent = a.connect();
            let given = a.answered(&mut sent, Ok("gho_tokenAlpha123"), || ()).await;
            drop(f.fetch(&given[0]).await.unwrap());
            let away = Seed { token: None, asked: Asked::Away(a.who.clone()), ..given[0].clone() };
            f.fail("clone", "user", None);
            f.calls();

            let failing = a.answered(&mut sent, Err("error connecting to api.github.com"), || ()).await;
            assert!(failing.iter().all(|s| s.token.is_none() && s.asked == Asked::Unknown), "{failing:?}");
            assert!(f.fetch(&failing[0]).await.is_err());
            assert_eq!(f.calls(), ["clone"], "never sent for a machine that is there");
            assert!(f.fetch(&away).await.is_ok(), "kept");

            if profile {
                // Its tool hung past the node's own wait: the same.
                f.calls();
                let hung = a.answered(&mut sent, Err("gh did not answer within 10 s"), || ()).await;
                assert!(hung.iter().all(|s| s.token.is_none() && s.asked == Asked::Unknown), "{hung:?}");
                assert!(f.fetch(&hung[0]).await.is_err());
                assert_eq!(f.calls(), ["clone"], "never sent for a machine that is there");
                assert!(f.fetch(&away).await.is_ok(), "kept");

                // Restarting or stopping, by its own word: away, and sent.
                use pill_proto::integrations_exec::{restarting_reason, stopping_reason};
                for why in [restarting_reason("0.2.0"), stopping_reason("it was asked to")] {
                    let gone = a.answered(&mut sent, Err(&why), || ()).await;
                    assert!(gone.iter().all(|s| s.token.is_none() && s.asked == Asked::Away(a.who.clone())), "{gone:?}");
                    assert!(f.fetch(&gone[0]).await.is_ok(), "{why}");
                    assert!(f.calls().is_empty(), "nothing asked of the forge");
                }
            }

            let refused = a.answered(&mut sent, Err("HTTP 401: Bad credentials; connection timed out"), || ()).await;
            assert!(refused.iter().all(|s| s.token.is_none() && s.asked == Asked::Refused(a.who.clone())), "{refused:?}");
            assert!(f.fetch(&refused[0]).await.is_err());
            assert!(f.fetch(&away).await.is_err(), "let go");
        }
    }

    /// No folder to clone into, its machine away: said at once, never tried
    /// again and again till there is no time left. What is cached is kept.
    #[tokio::test]
    async fn with_no_folder_to_clone_into_one_whose_machine_is_away_fails_at_once() {
        let f = Remote::new("no-folder");
        let who = cli_principal('V');
        let given = Seed { asked: Asked::Given(who.clone()), ..seed_of(Some("ghp_tokenAlpha123")) };
        let away = Seed { asked: Asked::Away(who), token_note: Some("gh on the laptop is offline".into()), ..seed_of(None) };
        drop(f.fetch(&given).await.unwrap());
        // A file in its place: no folder is made there, for root either.
        std::fs::remove_dir_all(f.work()).unwrap();
        std::fs::write(f.work(), "").unwrap();
        f.calls();

        let whose = WhoseClone::of(&f.limits, &away).unwrap();
        let entry = whose.entry().unwrap();
        let mut step = join_refresh(&cache_slot(&entry.dir, &entry.key), &away, &f.limits, &entry, FAST, Refresh::KeyAway);
        let Step::Done(landed) = step.wait_for(|step| matches!(step, Step::Done(_))).await.unwrap().clone() else { panic!("done") };
        assert!(landed.got.is_err() && matches!(landed.outcome, Some(SlotOutcome::KeyAway)), "{:?}", landed.outcome);

        let began = tokio::time::Instant::now();
        assert!(sent_while_away(&away, &f.limits, &whose, began + PLENTY, FAST).await.is_none());
        let why = f.fetch(&away).await.err().unwrap();
        assert!(why.starts_with("a folder for the clone: "), "{why}");
        assert!(began.elapsed() < PLENTY / 5, "{:?}", began.elapsed());
        assert!(f.calls().is_empty());

        std::fs::remove_file(f.work()).unwrap();
        assert!(f.fetch(&away).await.is_ok(), "kept");
    }

    /// What is sent while a key's machine is away is never what a seeding
    /// that asks the forge is given: it is not noted as the last refresh's
    /// ([`KeySlot::landed`]), nor does it take the place of one that is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn what_is_sent_while_a_machine_is_away_never_answers_one_that_asks_the_forge() {
        // Any read of the forge noted would do, however old.
        const LONG: Retry = Retry { verified_window: Duration::from_secs(3600), ..FAST };
        let f = Remote::new("away-apart");
        let who = cli_principal('V');
        let given = Seed { asked: Asked::Given(who.clone()), ..seed_of(Some("ghp_tokenAlpha123")) };
        let away = Seed { asked: Asked::Away(who), token_note: Some("gh on the laptop is offline".into()), ..seed_of(None) };
        drop(f.fetch(&given).await.unwrap());
        let entry = f.entry(&given);
        let slot = cache_slot(&entry.dir, &entry.key);
        assert!(slot.last.lock().unwrap().is_none(), "a slot of its own, nothing noted");
        f.commit("again\n");
        f.calls();

        // Sent, and held all along: never noted.
        let stale = clone_on_hub_with(&away, &f.limits, PLENTY, LONG).await.unwrap();
        assert!(f.calls().is_empty(), "nothing asked of the forge");
        assert!(slot.last.lock().unwrap().is_none() && slot.last_for(tokio::time::Instant::now(), LONG).is_none());
        // So the forge is asked, and what it has now is what is sent.
        let fresh = clone_on_hub_with(&given, &f.limits, PLENTY, LONG).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote", "fetch"]);
        assert!(!std::sync::Arc::ptr_eq(&stale, &fresh));
        assert_eq!((f.unpack(&stale).await.0, f.unpack(&fresh).await.0), ("hello\n".to_owned(), "again\n".to_owned()));

        // Nor is what asking the forge found put out by one sent since.
        let after = clone_on_hub_with(&away, &f.limits, PLENTY, LONG).await.unwrap();
        assert!(!std::sync::Arc::ptr_eq(&after, &fresh));
        let (last, outcome) = slot.last_for(tokio::time::Instant::now(), LONG).unwrap();
        assert!(std::sync::Arc::ptr_eq(&last, &fresh) && matches!(outcome, Some(SlotOutcome::Verified { .. })), "{outcome:?}");
        assert!(std::sync::Arc::ptr_eq(&clone_on_hub_with(&given, &f.limits, PLENTY, LONG).await.unwrap(), &fresh));
        assert!(f.calls().is_empty());
    }

    /// One given the clone another's refresh just made with the same key
    /// finds it too while its own machine is away; one never given it does
    /// not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_given_the_last_refreshs_clone_finds_it_while_its_machine_is_away() {
        const LONG: Retry = Retry { verified_window: Duration::from_secs(3600), ..FAST };
        let f = Remote::new("away-shared");
        let given = |who: Principal| Seed { asked: Asked::Given(who), ..seed_of(Some("ghp_tokenAlpha123")) };
        let away = |who: Principal| Seed { asked: Asked::Away(who), token_note: Some("gh on the laptop is offline".into()), ..seed_of(None) };
        let ahead = fetch_ahead(&[given(cli_principal('V'))], &f.limits).await;
        let sent = clone_on_hub_with(&given(profile_principal('V')), &f.limits, PLENTY, LONG).await.unwrap();
        assert!(std::sync::Arc::ptr_eq(&sent, &ahead._held[0].1));
        assert_eq!(f.calls(), ["clone"]);
        f.fail("clone", "user", None);
        for who in [cli_principal('V'), profile_principal('V')] {
            assert!(f.fetch(&away(who)).await.is_ok());
            assert!(f.calls().is_empty());
        }
        for who in [cli_principal('W'), profile_principal('W')] {
            assert!(f.fetch(&away(who)).await.is_err());
            assert_eq!(f.calls(), ["clone"]);
        }
    }

    /// The forge refusing a key drops what was cloned with it, and what its
    /// machine being away would find: a newer key's refusal too, an older
    /// one's clone being there still.
    #[tokio::test]
    async fn a_key_refused_leaves_nothing_to_send_while_its_machine_is_away() {
        let who = cli_principal('V');
        let given = |token: &str| Seed { asked: Asked::Given(who.clone()), ..seed_of(Some(token)) };
        let away = Seed { asked: Asked::Away(who.clone()), token_note: Some("gh on the laptop is offline".into()), ..seed_of(None) };
        for (n, (op, mode)) in [("ls-remote", "401"), ("ls-remote", "403"), ("clone", "401"), ("clone", "403")].into_iter().enumerate() {
            let f = Remote::new(&format!("refused-{n}"));
            drop(f.fetch(&given("ghp_tokenAlpha123")).await.unwrap());
            assert!(f.fetch(&away).await.is_ok());
            // Refused, the same key or a newer one.
            f.fail(op, mode, None);
            let newer = given(if op == "clone" { "ghp_tokenBravo456" } else { "ghp_tokenAlpha123" });
            let why = f.fetch(&newer).await.err().unwrap();
            assert!(why.starts_with("its clone failed: "), "{op} {mode}: {why}");
            assert!(f.entry(&newer).load().is_none());
            assert_eq!(f.entry(&given("ghp_tokenAlpha123")).load().is_some(), op == "clone");
            f.fail("clone", mode, None);
            f.calls();
            let why = f.fetch(&away).await.err().unwrap();
            assert!(why.starts_with("its clone failed (gh on the laptop is offline): "), "{op} {mode}: {why}");
            assert_eq!(f.calls(), ["clone"]);
        }

        // Its forge failing for a while is no refusal.
        let f = Remote::new("refused-not");
        drop(f.fetch(&given("ghp_tokenAlpha123")).await.unwrap());
        f.fail("ls-remote", "503", None);
        assert!(f.fetch(&given("ghp_tokenAlpha123")).await.is_ok());
        assert!(f.fetch(&away).await.is_ok());
    }

    /// One with its key never takes what was sent for want of one: it asks
    /// the forge itself. One with none, waiting on a refresh with that same
    /// key, takes what that comes to.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_with_its_key_never_takes_what_was_sent_with_none() {
        let f = Remote::new("away-joined");
        let who = cli_principal('V');
        let given = Seed { asked: Asked::Given(who.clone()), ..seed_of(Some("ghp_tokenAlpha123")) };
        let away = Seed { asked: Asked::Away(who), token_note: Some("gh on the laptop is offline".into()), ..seed_of(None) };
        drop(f.fetch(&given).await.unwrap());
        let now = tokio::time::Instant::now();
        let landed = Landed { got: Err(SharedFail::Raw("none".into())), outcome: Some(SlotOutcome::KeyAway), started: now };
        assert!(!landed.answers(now, FAST));

        f.commit("again\n");
        for _ in 0..5 {
            let (stale, current) = tokio::join!(f.fetch(&away), f.fetch(&given));
            assert!(stale.is_ok());
            assert_eq!(current.unwrap().head.get().unwrap().oid, f.head());
        }
        f.commit("and again\n");
        f.hold("fetch");
        f.calls();
        let (a, b, ()) = tokio::join!(f.fetch(&given), async {
            while !f.ctl.join("fetch.held").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            f.fetch(&away).await
        }, async {
            while !f.ctl.join("fetch.held").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
            f.let_go("fetch");
        });
        assert_eq!(a.unwrap().head.get().unwrap().oid, f.head());
        assert_eq!(b.unwrap().head.get().unwrap().oid, f.head());
        assert_eq!(f.calls(), ["ls-remote", "fetch"]);
    }

    /// Why a machine gave no key, told by what the hub itself says of it:
    /// never by its name, nor by a reason its tool, its forge or a profile's
    /// machine gave, but for that machine restarting or stopping.
    #[test]
    fn a_machine_is_away_by_the_hubs_own_word_alone() {
        use NotGiven::*;
        // Whatever it is named: its name is never taken for what went wrong.
        for name in ["the laptop", "laptop", "is", "no", "off", "out", "time", "timeout", "timed out", "is offline", "HTTP 401", "x on y", "gh"] {
            let by = |why: &str| NotGiven::by_cli(why, "gh", name, "github.com");
            let could_not = |error: &str| format!("gh on {name} could not give a token for github.com: {error}");
            let cannot = |state: &str, error: &str| format!("gh on {name} cannot sign in to github.com as octo ({state}){error}; sign in again there or switch this Git account to an app/token sign-in");
            for why in [
                format!("gh on {name} is offline; connect {name} or switch this Git account to an app/token sign-in"),
                format!("gh on {name} timed out while retrieving a token"),
                format!("there was no time left to ask {name} for a token for github.com"),
            ] {
                assert_eq!(by(&why), Away, "{why}");
                // Another tool's or machine's, or within what one said.
                assert_eq!(NotGiven::by_cli(&why, "glab", "the desktop", "github.com"), Refused, "{why}");
                assert_ne!(by(&could_not(&why)), Away, "{why}");
                assert_ne!(by(&format!("{why}: HTTP 401")), Away, "{why}");
            }
            // Its tool or its forge failing for a while, as `gh` and Go say it.
            for error in [
                "error connecting to api.github.com",
                "Get \"https://api.github.com/\": dial tcp 140.82.121.6:443: i/o timeout",
                "net/http: TLS handshake timeout",
                "context deadline exceeded",
                "Get \"https://api.github.com/\": EOF",
                "HTTP 500: Internal Server Error",
                "HTTP 502: Bad Gateway",
                "HTTP 503: Service Unavailable",
                "HTTP 429: Too Many Requests",
                "dial tcp: lookup api.github.com: no such host",
                "connect: network is unreachable",
                "connection timed out",
                "The requested URL returned error: 503",
            ] {
                for why in [could_not(error), cannot("error", &format!(": {error}")), cannot("timeout", &format!(": {error}"))] {
                    assert_eq!(by(&why), Failing, "{why}");
                }
            }
            assert_eq!(by(&cannot("timeout", "")), Failing);
            // GitHub's rate limit, which it answers with a 403.
            assert_eq!(by(&format!("gh on {name} cannot sign in to github.com as octo (error): HTTP 403: API rate limit exceeded for user ID 12951142")), Failing);
            // Refused, whatever words of a failure for a while come with it.
            for error in [
                "HTTP 401: Bad credentials; connection timed out",
                "The token in keyring is invalid. operation timed out",
                "HTTP 403: Forbidden (request timed out)",
                "not logged in: session timed out",
                "gh is not signed in (previous check timed out)",
                "unauthorized: i/o timeout",
                "invalid token: context deadline exceeded",
                "HTTP 401 timed out",
                "gh is offline",
                "its answer is not shown, as it may hold a token",
            ] {
                assert_eq!(by(error), Refused, "{error}");
                for why in [could_not(error), cannot("error", &format!(": {error}"))] {
                    assert_eq!(by(&why), Refused, "{why}");
                }
            }
            assert_eq!(by(&cannot("timeout", ": HTTP 401: Bad credentials")), Refused);
            for why in [
                format!("{name} is revoked, so gh there cannot give a token for github.com; pair it again or switch this Git account to an app/token sign-in"),
                format!("{name} is not a paired machine, so gh there cannot give a token for github.com; switch this Git account to an app/token sign-in"),
                format!("gh on {name} is not signed in to github.com"),
                format!("gh on {name} is signed in to github.com as eof, not octo"),
                format!("gh on {name} gave no usable token for github.com as octo"),
                cannot("expired", ": timed out"),
                "something else".to_owned(),
            ] {
                assert_eq!(by(&why), Refused, "{why}");
            }

            let Some(ask) = profile_principal('V').profile else { panic!("a profile") };
            let by = |why: &str| NotGiven::by_profile(why, &ask, name);
            let no_token = |reason: &str| format!("{name} gave no token for github profile personal: {reason}");
            for why in [
                format!("{name} is away"),
                "nod_01ARZ3NDEKTSV4RRFFQ69G5FAV is away".to_owned(),
                crate::files::MACHINE_WENT_AWAY.to_owned(),
                crate::files::MACHINE_DID_NOT_ANSWER.to_owned(),
                format!("there was no time left to ask {name} for a token for forge.invalid"),
            ] {
                assert_eq!(by(&why), Away, "{why}");
                assert_ne!(by(&no_token(&why)), Away, "{why}");
            }
            for (why, is) in [
                (no_token("gh is away"), Refused),
                (no_token("gh is offline"), Refused),
                (no_token("HTTP 401: Bad credentials; connection timed out"), Refused),
                (no_token("net/http: TLS handshake timeout"), Failing),
                // Its tool hung past the node's own wait: that sentence
                // whole, of that forge's tool, and from that machine alone.
                (no_token("gh did not answer within 10 s"), Failing),
                (no_token("glab did not answer within 10 s"), Refused),
                (no_token("gh did not answer within 10 s: HTTP 401"), Refused),
                (no_token("HTTP 401: gh did not answer within 10 s"), Refused),
                ("gh did not answer within 10 s".to_owned(), Refused),
                (format!("{name} runs a pill.dev from before forge profiles' Git tokens"), Refused),
                ("something else".to_owned(), Refused),
            ] {
                assert_eq!(by(&why), is, "{why}");
            }
            let gitlab = ProfileAsk { integration_id: "gitlab".into(), ..ask.clone() };
            for (tool, is) in [("glab", Failing), ("gh", Refused)] {
                let why = format!("{name} gave no token for gitlab profile personal: {tool} did not answer within 10 s");
                assert_eq!(NotGiven::by_profile(&why, &gitlab, name), is, "{why}");
            }

            // Restarting or stopping, in Pill's own words and whole: the one
            // thing a profile's machine says itself that makes it away.
            use pill_proto::integrations_exec::{restarting_reason, stopping_reason, RESTARTING_REFUSED, STOPPING_REFUSED};
            for why in [RESTARTING_REFUSED.to_owned(), restarting_reason("0.2.0"), STOPPING_REFUSED.to_owned(), stopping_reason("it was asked to")] {
                assert_eq!(by(&why), Away, "{why}");
                // Within a reason, run on, or of a CLI account: never.
                for other in [no_token(&why), format!("gh said: {why}")] {
                    assert_eq!(by(&other), Refused, "{other}");
                }
                assert_eq!(NotGiven::by_cli(&why, "gh", name, "github.com"), Refused, "{why}");
            }
            for why in [format!("{RESTARTING_REFUSED}, it says"), format!("{STOPPING_REFUSED}, it says"), "The machine is restarting".to_owned(), "The machine is stopping".to_owned()] {
                assert_eq!(by(&why), Refused, "{why}");
            }
        }
        // Nor by a name that begins as a machine restarting says so.
        let Some(ask) = profile_principal('V').profile else { panic!("a profile") };
        let name = format!("{}: desk", pill_proto::integrations_exec::RESTARTING_REFUSED);
        assert_eq!(NotGiven::by_profile(&format!("{name} gave no token for github profile personal: HTTP 401: Bad credentials"), &ask, &name), Refused);
        assert_eq!(NotGiven::by_profile(pill_proto::integrations_exec::RESTARTING_REFUSED, &ask, "the laptop"), Away);
        assert!(Away < Failing && Failing < Refused, "the worst of several is told");
    }

    /// Those notes are as [`crate::git::Forges`] writes them, its tool named
    /// by its account or, where that names none, by its forge.
    #[tokio::test]
    async fn the_notes_of_a_machine_away_are_known_as_they_are_written() {
        let a = Asking::new("notes-away", false);
        let seeds = seeds_of(&a.w.store, &a.w.keys, &a.project, &in_sandbox()).unwrap();
        let mut account = seeds[0].cli_account.clone().unwrap();
        for program in ["gh", ""] {
            account.sign_in = GitSignIn::Cli { node: a.node.clone(), program: program.into() };
            assert_eq!(cli_named(&a.forges, &account), "gh");
            for name in ["the laptop", "is", "no"] {
                let why = a.forges.cli_token(&account, name, Duration::from_secs(3)).await.unwrap_err();
                assert!(why.contains(" is offline; "), "{why}");
                assert_eq!(NotGiven::by_cli(&why, "gh", name, "github.com"), NotGiven::Away, "{why}");
            }
        }
        let _sent = a.connect();
        let why = a.forges.cli_token(&account, "out", Duration::from_millis(50)).await.unwrap_err();
        assert_eq!((&*why, NotGiven::by_cli(&why, "gh", "out", "github.com")), ("gh on out timed out while retrieving a token", NotGiven::Away));
    }

    /// A CLI that refused is asked once, whatever words of a failure for a
    /// while its refusal holds or its machine is named: its machine gone
    /// right after never turns the refusal into one away.
    #[tokio::test(start_paused = true)]
    async fn a_cli_that_refused_is_never_asked_again_nor_told_as_away() {
        let a = Asking::new("refused-once", false);
        let nothing: [serde_json::Value; 0] = [];
        let signed_out = [serde_json::json!({ "hosts": {} })];
        for (name, items, error, note) in [
            ("the laptop", &nothing[..], Some("HTTP 401: Bad credentials; connection timed out"), "gh on the laptop could not give a token for github.com: HTTP 401: Bad credentials; connection timed out"),
            ("timed out", &signed_out[..], None, "gh on timed out is not signed in to github.com"),
        ] {
            a.rename(name);
            for leaves in [true, false] {
                let (seeds, calls) = a.asked_of_a_cli(items, error, leaves).await;
                assert_eq!(calls, 1, "{name}, leaves: {leaves}");
                for seed in &seeds {
                    assert_eq!((seed.token_note.as_deref(), &seed.asked), (Some(note), &Asked::Refused(a.who.clone())), "{name}, leaves: {leaves}");
                    assert!(seed.token.is_none());
                }
            }
        }
        // Its forge failing it for a while is still asked again: its own
        // three asks, twice.
        a.rename("the laptop");
        let (seeds, calls) = a.asked_of_a_cli(&nothing, Some("connection timed out"), false).await;
        assert_eq!(calls, 6);
        assert!(seeds.iter().all(|seed| seed.asked == Asked::Unknown && seed.token.is_none()), "{seeds:?}");
    }

    /// What an older hub cached (a tarball alone, gzipped or not) is never
    /// sent, whole as it is: cloned afresh, and gone once the hub starts.
    #[tokio::test]
    async fn an_older_hubs_cache_is_never_sent_and_goes_as_the_hub_starts() {
        let f = Remote::new("legacy");
        let seed = seed_of(None);
        let entry = f.entry(&seed);
        f.unpack(&f.fetch(&seed).await.unwrap()).await;
        assert!(!std::fs::read(entry.tar()).unwrap().starts_with(&[0x1f, 0x8b]), "not gzipped");
        f.calls();

        // As the older hub left it: its tarball and its description alone.
        std::fs::remove_dir_all(entry.mirror()).unwrap();
        std::fs::write(entry.dir.join(format!("{}.tgz", entry.key)), "older still").unwrap();
        assert!(entry.load().is_none());
        f.fail("clone", "503", None);
        assert!(f.fetch(&seed).await.is_err(), "never sent, even with the forge failing");
        assert_eq!(f.calls(), ["clone"; 3], "as with nothing cached");
        f.heal();

        prune_cache(&entry.dir, CACHE_MAX_BYTES, None, true);
        assert!(files_in(&entry.dir).is_empty(), "{:?}", files_in(&entry.dir));
        assert_eq!(f.unpack(&f.fetch(&seed).await.unwrap()).await.0, "hello\n");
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
        std::fs::write(f.ctl.join("fetch.sleep"), "30").unwrap();
        let within = |secs| SeedLimits { clone: Duration::from_secs(secs), ..f.limits.clone() };
        for failed_first in [false, true] {
            f.calls();
            if failed_first {
                f.fail("fetch", "503", Some(1));
            }
            let why = clone_on_hub_with(&seed, &within(3), Duration::from_secs(30), FAST).await.err().expect("never the commit before");
            if failed_first {
                assert!(why.starts_with("its fetch was not done in the ") && why.ends_with(" its last try had left (timed out)"), "a later try's leftover is never said as a limit: {why}");
            } else {
                assert!(why.starts_with("its fetch took longer than"), "{why}");
            }
            assert!(crate::runner::sandbox_says_transient(&why), "tried again: {why}");
            assert_eq!(says_clone_too_slow(&why), !failed_first, "slow only past a limit: {why}");
            let calls = f.calls();
            assert_eq!(calls, if failed_first { vec!["ls-remote", "fetch", "fetch"] } else { vec!["ls-remote", "fetch"] });
            assert_eq!(f.entry(&seed).load().unwrap().head.oid, first, "kept");
            f.heal();
        }

        // Its check of `HEAD` past the hub's own time says nothing of the
        // forge either.
        std::fs::write(f.ctl.join("ls-remote.sleep"), "30").unwrap();
        let why = clone_on_hub_with(&seed, &within(1), Duration::from_secs(30), FAST).await.err().expect("never the commit before");
        assert!(why.starts_with("its check of HEAD took longer than") && !says_clone_too_slow(&why.to_lowercase()), "{why}");
        assert!(crate::runner::sandbox_says_transient(&why), "tried again: {why}");
        std::fs::remove_file(f.ctl.join("ls-remote.sleep")).unwrap();

        // The forge failing the clone itself: what is cached, as before.
        f.fail("fetch", "503", None);
        let cloned = f.fetch(&seed).await.unwrap();
        assert_eq!(f.unpack(&cloned).await, ("hello\n".to_owned(), first));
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
        std::fs::write(f.ctl.join("fetch.sleep"), "4").unwrap();
        let within = |ms| clone_on_hub_with(&seed, &f.limits, Duration::from_millis(ms), FAST);
        let (holder, same, little, long) = tokio::join!(within(3000), within(3005), within(3300), within(40_000));
        for (who, got) in [("the first", holder), ("one with the same time", same), ("one with a little more", little)] {
            let why = got.err().unwrap_or_else(|| panic!("{who} was sent the commit before"));
            assert!(why.contains("took longer than") || why.contains("timed out"), "{who}: {why}");
        }
        assert_eq!(f.unpack(&long.expect("the one with time is sent it")).await, ("again\n".to_owned(), f.head()));
        assert_eq!(f.calls(), ["ls-remote", "fetch"], "the one fetch, for all");

        // The forge failing the clone: all are sent what is cached, asked once.
        std::fs::remove_file(f.ctl.join("fetch.sleep")).unwrap();
        f.commit("third\n");
        f.fail("fetch", "503", None);
        f.calls();
        let all = futures_util::future::join_all((0..4).map(|_| f.fetch(&seed))).await;
        for cloned in all {
            assert_eq!(f.unpack(&cloned.unwrap()).await.0, "again\n");
        }
        assert_eq!(f.calls(), ["ls-remote", "fetch", "fetch", "fetch"]);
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
        assert!(f.entry(&alpha).load().is_some() && !f.entry(&bravo).mirror().exists() && !f.entry(&none).mirror().exists());

        f.fail("ls-remote", "503", None);
        f.fail("clone", "503", None);
        f.fail("fetch", "503", None);
        for other in [&none, &bravo] {
            let why = f.fetch(other).await.err().unwrap();
            assert!(why.contains("503"), "{why}");
            assert_eq!(f.calls(), ["clone"; 3], "nothing cached for it: cloned, and never sent another's");
        }
        let cloned = f.fetch(&alpha).await.unwrap();
        assert_eq!(f.calls(), ["ls-remote"; 3], "its own: sent from the cache");
        drop(cloned);

        // Refused: never sent from the cache, and dropped from it.
        for (op, mode) in [("ls-remote", "401"), ("ls-remote", "403"), ("fetch", "401"), ("fetch", "403")] {
            f.heal();
            f.unpack(&f.fetch(&alpha).await.unwrap()).await;
            assert!(f.entry(&alpha).tar().is_file());
            if op == "fetch" {
                // Moved on, so it is fetched.
                f.commit(&format!("{mode}\n"));
            }
            f.fail(op, mode, None);
            f.calls();
            let why = f.fetch(&alpha).await.err().unwrap();
            assert!(why.starts_with("its clone failed: "), "{op} {mode}: {why}");
            assert!(!why.contains("tokenAlpha"));
            assert!(files_in(&f.cache()).is_empty(), "{op} {mode}: dropped from the cache");
            assert_eq!(f.calls().iter().filter(|c| *c == op).count(), 1, "{op} {mode}: never tried again");
        }

        // The key was there for each of Git's calls, and is nowhere now.
        assert!(std::fs::read_to_string(f.ctl.join("keys")).unwrap().lines().count() >= 4);
        f.heal();
        for key in [&alpha, &bravo] {
            f.unpack(&f.fetch(key).await.unwrap()).await;
            f.commit(&format!("moved on from {}\n", f.head()));
            f.unpack(&f.fetch(key).await.unwrap()).await;
        }
        let kept: Vec<PathBuf> = files_in(&f.work()).into_iter().chain(files_in(&f.cache())).collect();
        for key in [&alpha, &bravo] {
            assert!([f.entry(key).mirror().join("config"), f.entry(key).tar(), f.entry(key).meta()].iter().all(|file| kept.contains(file)), "{kept:?}");
        }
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
            for key in [&alpha, &bravo] {
                let entry = f.entry(key);
                assert_eq!((mode(&entry.mirror()), mode(&entry.tar()), mode(&entry.meta())), (0o700, 0o600, 0o600));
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
            let mirror = cache.join(format!("{k}.git"));
            std::fs::create_dir_all(&mirror).unwrap();
            std::fs::write(mirror.join(MIRROR_HEAD), "").unwrap();
            set_age(&mirror.join(MIRROR_HEAD), age);
            std::fs::write(cache.join(format!("{k}.tar")), vec![b'x'; bytes]).unwrap();
            std::fs::write(cache.join(format!("{k}.meta")), "pill-seed-cache v2\n").unwrap();
        };
        put(&key('a'), 10, Duration::ZERO);
        put(&key('b'), 10, CACHE_MAX_AGE + Duration::from_secs(60));
        std::fs::write(cache.join(format!("{}.tar", key('9'))), "alone").unwrap();
        std::fs::write(cache.join(format!("{}.meta", key('d'))), "alone").unwrap();
        std::fs::write(cache.join(format!("{}.tar.tmp-123abc", key('a'))), "half").unwrap();
        std::fs::write(cache.join("junk"), "junk").unwrap();
        // A mirror never finished, one broken, and one half copied.
        std::fs::create_dir_all(cache.join(format!("{}.git", key('7')))).unwrap();
        put(&key('8'), 10, Duration::ZERO);
        std::fs::write(cache.join(format!("{}.git", key('8'))).join(MIRROR_BROKEN), "").unwrap();
        std::fs::create_dir_all(cache.join(format!("{}.git.tmp-123abc", key('a'))).join("objects")).unwrap();
        // An older hub's whole entry: gzipped, described as v1.
        std::fs::write(cache.join(format!("{}.tgz", key('b'))), "old").unwrap();
        std::fs::write(cache.join(format!("{}.tgz", key('c'))), "old").unwrap();
        std::fs::write(cache.join(format!("{}.meta", key('c'))), "pill-seed-cache v1\n").unwrap();
        sweep(&work);
        assert!(std::fs::read_dir(&work).unwrap().next().is_none(), "no clone nor key left");
        let mut left: Vec<String> = std::fs::read_dir(&cache).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, [format!("{}.git", key('a')), format!("{}.meta", key('a')), format!("{}.tar", key('a'))]);

        // Within its size, the least recently current first, never the one
        // just written; a half-written file of another is left to it.
        put(&key('e'), 10, Duration::from_secs(7200));
        put(&key('f'), 10, Duration::from_secs(3600));
        std::fs::write(cache.join(format!("{}.tar.tmp-456def", key('f'))), "half").unwrap();
        prune_cache(&cache, 15, Some(&key('e')), false);
        for (k, kept) in [('a', false), ('e', true), ('f', false)] {
            assert_eq!([".git", ".tar"].map(|ext| cache.join(format!("{}{ext}", key(k))).exists()), [kept; 2], "{k}");
        }
        assert!(cache.join(format!("{}.tar.tmp-456def", key('f'))).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The thread's own repository ([`seeds_of_for`]): its item's,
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

    /// What [`seeds_of_for`] says of a required repository it cannot seed is
    /// read with no name in it (`crate::runner::sandbox_words`): reworded
    /// here alone, or there, this fails.
    #[test]
    fn a_repository_that_cannot_be_seeded_is_read_without_its_names() {
        let mut w = World::new("unnamed");
        w.keys.put_secret("git:kept", "ghp_keptValue1", 1).unwrap();
        let app = w.run("git_account.add", serde_json::json!({ "forge": "github", "host": "billing.example.com", "login": "app-user", "sign_in": { "kind": "app", "secret_ref": "git:kept" } }));
        let project = w.run("project.create", serde_json::json!({ "name": "Site" }));
        let project_id: ProjectId = project.parse().unwrap();
        for (repo, read) in [
            ("acme//billing/", "the project's repository  cannot be seeded: `` is not a repository's path"),
            ("git@ billing//", "the project's repository  cannot be seeded: `` is not a repository's path"),
            ("acme/billing/../timeout", "the project's repository  cannot be seeded: `` is not a repository's path"),
            ("https://elsewhere.invalid/acme/billing", "the project's repository  cannot be seeded: https:// is not on its forge ()"),
        ] {
            w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "acme/web", "git_account": app }] }));
            // As an older record may hold it: a name with a space in it is
            // none a project is given now.
            let db = rusqlite::Connection::open(w.dir.join("record.db")).unwrap();
            db.busy_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(db.execute("UPDATE r_project SET body = replace(body, 'acme/web', ?1) WHERE id = ?2", [repo, project.as_str()]).unwrap(), 1);
            let why = seeds_of_for(&w.store, &w.keys, &project_id, &in_sandbox(), None).unwrap_err();
            assert!(why.contains("billing"), "its name is said still: {why}");
            assert_eq!(crate::runner::sandbox_words(&why), read, "{why}");
        }
    }

    /// The name of a forge profile of no forge's site, and what a seeding's
    /// note says of one not given to the project.
    #[test]
    fn a_forge_profile_is_read_without_its_name() {
        let mut w = World::new("unnamed-profile");
        w.run("integration.connect", serde_json::json!({ "integration_id": "forgejo" }));
        let profile = w.run("integration.profile_add", serde_json::json!({
            "integration_id": "forgejo", "name": "Billing", "account_label": "ada", "capability_tier": "standard",
            "fields": { "server": "https://git.example.com" }
        }));
        let project = w.run("project.create", serde_json::json!({ "name": "Notes" }));
        let place = serde_json::json!({ "kind": "project", "project": project });
        w.run("integration.set_access", serde_json::json!({ "place": place, "integration_id": "forgejo", "profiles": [{ "profile": profile, "max_capability_tier": "standard" }] }));
        w.run("project.set_repos", serde_json::json!({ "project": project, "repos": [{ "repo": "ada/notes", "profile": profile }] }));
        w.run("integration.set_access", serde_json::json!({ "place": place, "integration_id": "forgejo", "profiles": [] }));
        let project_id: ProjectId = project.parse().unwrap();
        let seeds = seeds_of(&w.store, &w.keys, &project_id, &in_sandbox()).unwrap();
        let note = seeds[0].token_note.clone().unwrap();
        assert!(note.contains("forgejo profile Billing"), "{note}");
        let read = crate::runner::sandbox_words(&format!("its clone failed ({note}): fatal: no"));
        assert_eq!(read, "its clone failed (forgejo profile  is not given to this project where this runs, or is not signed in): fatal: no");
        for said in [UNSEEDABLE_REPO.0, UNSEEDABLE_REPO.1, PROFILE_OF_NO_SITE.0, PROFILE_OF_NO_SITE.1, NOT_ON_ITS_FORGE.0, NOT_ON_ITS_FORGE.1, PROFILE_READ_ONLY, PROFILE_NOT_GIVEN] {
            assert_eq!(said, said.to_lowercase());
        }
    }

    /// A stand-in provider whose `exec` runs its command for real in a
    /// folder of the sandbox's own (`boxes/<id>`, its `home` the user's),
    /// noting each kind it ran (`execs`: `prepare`, `receive`, `checkout`,
    /// `update` or `other`), what is in `tools` beside it found first; `<kind>.fails` beside it: the next that many of that
    /// kind fail before they run (exit 1), or, where `<kind>.exit` is there,
    /// end with that exit and only `<kind>.says` on stdout. Each `receive`'s
    /// name is noted too (`pieces`): one of the piece `receive.slow` names
    /// runs a second late (or `receive.slow.for` seconds); the first of the
    /// piece `receive.drop` names fails, and every one a line of
    /// `receive.bad` (a pattern) matches, saying `receive.error` on stdout
    /// where that is there. Each line of `checkout.cut` is a signal the next
    /// `checkout` gets for real once its files are written, before it is
    /// whole ([`CUT_GIT`]); with `checkout.late`, the plugin then says that
    /// on stderr and exits 124. `update.cut` is the same for `update`; with
    /// `update.lost`, it runs on once the plugin gave up on it (when
    /// `update.lost.at` is there), saying that and exiting 124. With
    /// `tar.takes`, it unpacks an archive in one call, noting where (`tars`);
    /// the next as `tar.says` has it: `nothing` of it, though it says so,
    /// `short` of what it says arrived, too `late` to be answered, or an error
    /// code.
    const SEEDING_PLUGIN: &str = r#"#!/bin/sh
here=$(dirname "$0"); c="$1"; shift
# This machine's own node's, never a sandbox's.
unset PILL_NODE_DATA
case "$c" in
exec) shift; id="$1"; shift
  box="$here/boxes/$id"; mkdir -p "$box/home"
  kind=other
  case "$*" in *"base64 -d"*) kind=receive ;; *"is there already"*) kind=checkout ;; *"no longer at the commit"*) kind=update ;; *"pwd -P"*) kind=prepare ;; esac
  echo "$kind" >> "$here/execs"
  n="$here/$kind.fails"
  if [ -f "$n" ] && [ "$(cat "$n")" -gt 0 ]; then echo $(( $(cat "$n") - 1 )) > "$n"; cat > /dev/null; if [ -f "$here/$kind.exit" ]; then cat "$here/$kind.says"; if [ -f "$here/$kind.errs" ]; then cat "$here/$kind.errs" >&2; fi; exit "$(cat "$here/$kind.exit")"; fi; echo "the sandbox dropped it" >&2; exit 1; fi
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
  if [ "$kind" = update ] && [ -f "$here/update.lost" ]; then
    (cd "$box" && HOME="$box/home" PATH="$here/tools:$PATH" setsid "$@" > /dev/null 2>&1 < /dev/null &)
    while [ ! -f "$here/update.lost.at" ]; do sleep 0.02; done
    cat "$here/update.lost" >&2; exit 124
  fi
  if [ -s "$here/$kind.cut" ]; then
    sig=$(head -n 1 "$here/$kind.cut"); sed 1d "$here/$kind.cut" > "$here/$kind.cut.rest"; mv "$here/$kind.cut.rest" "$here/$kind.cut"
    code=0; (cd "$box" && CUT="$sig" CUT_PATH="$PATH" PATH="$here/cut:$PATH" HOME="$box/home" "$@") || code=$?
    if [ -f "$here/checkout.late" ]; then cat "$here/checkout.late" >&2; exit 124; fi
    exit "$code"
  fi
  cd "$box" && HOME="$box/home" PATH="$here/tools:$PATH" "$@" ;;
describe) if [ ! -f "$here/tar.takes" ]; then echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3; fi
  echo '{"api":1,"name":"Mock","fields":{},"capabilities":{"upload_tar":true}}' ;;
upload-tar) dest="$4"; file="$8"
  echo "$dest" >> "$here/tars"; says="$(cat "$here/tar.says" 2>/dev/null)"; rm -f "$here/tar.says"
  case "$says" in ''|late|short) mkdir -p "$dest" && tar -xof "$file" -C "$dest" || exit 1 ;; esac
  bytes=$(($(wc -c < "$file")))
  case "$says" in
  ''|nothing) ;;
  short) bytes=$((bytes - 1)) ;;
  late) echo '{"error":{"code":"timeout","message":"no answer in time"}}'; exit 1 ;;
  *) echo "{\"error\":{\"code\":\"$says\",\"message\":\"not this one\"}}"; exit 1 ;;
  esac
  echo "{\"bytes_uploaded\":$bytes}" ;;
*) echo '{"error":{"code":"unsupported","message":"no"}}'; exit 3 ;;
esac
"#;

    /// A `git` that signals the script that ran it (`$CUT`) once that
    /// script's files are written.
    const CUT_GIT: &str = r#"#!/bin/sh
PATH="$CUT_PATH" git "$@" || exit
case "$*" in *"reset --hard"*) kill -s "$CUT" "$PPID" ;; esac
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
        /// How long what the sandbox came with is looked at.
        looks: std::cell::Cell<[Duration; 2]>,
        /// How long what changed in one repository waits for the others': long
        /// enough that none is ever sent without them for being slow.
        together: std::cell::Cell<Duration>,
    }

    impl Seeding {
        fn new(name: &str) -> Seeding {
            Seeding::bounded(name, crate::sandboxes::HUB_MAX_BULK_UPLOADS)
        }

        /// [`Seeding::new`], of a hub that has `bulk` bulk uploads at once.
        fn bounded(name: &str, bulk: usize) -> Seeding {
            let forge = Remote::new(name);
            let here = forge.root.join("plugin");
            std::fs::create_dir_all(&here).unwrap();
            let program = here.join("pill-sandbox-mock");
            exec_ready_script(&program, SEEDING_PLUGIN);
            let keys = std::sync::Arc::new(Keys::open(&forge.root.join("keys.db"), &forge.root.join("local.key")).unwrap());
            let provider = mock_provider(&program);
            Seeding { forge, here, sandboxes: Sandboxes::with_bulk_uploads(keys, crate::sandboxes::BulkUploadLimiter::new(bulk)), provider, looks: LOOKS.into(), together: Duration::from_secs(30).into() }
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

        /// [`Seeding::answer`], with `errs` on stderr and nothing on stdout.
        fn complain(&self, kind: &str, times: u32, exit: i32, errs: &str) {
            std::fs::write(self.here.join(format!("{kind}.errs")), errs).unwrap();
            self.answer(kind, times, exit, "");
        }

        /// The next checkouts, one for each of `signals`, are ended by it
        /// part made; with `late`, the plugin says that and exits 124.
        fn cut(&self, signals: &[&str], late: Option<&str>) {
            std::fs::create_dir_all(self.here.join("cut")).unwrap();
            exec_ready_script(&self.here.join("cut").join("git"), CUT_GIT);
            std::fs::write(self.here.join("checkout.cut"), signals.iter().map(|signal| format!("{signal}\n")).collect::<String>()).unwrap();
            if let Some(late) = late {
                std::fs::write(self.here.join("checkout.late"), late).unwrap();
            }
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
            let fast = SendRetry { backoffs: &[Duration::ZERO; 2], piece_backoffs: &[Duration::ZERO; 3], looks: self.looks.get(), together: self.together.get() };
            let limits = SeedLimits { total, clone, ..self.forge.limits.clone() };
            seed_with(&self.sandboxes, &self.provider, "sb-1", &self.workspace().display().to_string(), seeds, &[], &limits, fast, &SeedTimes::default(), SeedInto::Thread).await
        }

        /// Seeds `seed` alone: whether what the sandbox had was brought
        /// forward, and how many pieces, whole checkouts and updates that
        /// took.
        async fn again(&self, seed: &Seed) -> (bool, [usize; 3]) {
            let (hit, _, took) = self.started(seed, SeedInto::Thread).await;
            (hit, took)
        }

        /// [`Seeding::again`], of such a sandbox: and whether one it came with,
        /// or was to, was sent whole.
        async fn started(&self, seed: &Seed, into: SeedInto) -> (bool, bool, [usize; 3]) {
            self.started_with(std::slice::from_ref(seed), into).await
        }

        /// [`Seeding::started`], of several repositories at once.
        async fn started_with(&self, seeds: &[Seed], into: SeedInto) -> (bool, bool, [usize; 3]) {
            let counts = || ["receive", "checkout", "update"].map(|kind| self.execs(kind));
            let (before, times) = (counts(), SeedTimes::default());
            let fast = SendRetry { backoffs: &[Duration::ZERO; 2], piece_backoffs: &[Duration::ZERO; 3], looks: self.looks.get(), together: self.together.get() };
            seed_with(&self.sandboxes, &self.provider, "sb-1", &self.workspace().display().to_string(), seeds, &[], &self.forge.limits, fast, &times, into).await.unwrap();
            assert_eq!(self.received(), Vec::<String>::new());
            let after = counts();
            (times.delta_hit.load(std::sync::atomic::Ordering::Relaxed), times.sent_whole.load(std::sync::atomic::Ordering::Relaxed), std::array::from_fn(|n| after[n] - before[n]))
        }

        /// A stand-in for the program `name` in the sandbox.
        fn tool(&self, name: &str, script: &str) {
            std::fs::create_dir_all(self.here.join("tools")).unwrap();
            exec_ready_script(&self.here.join("tools").join(name), script);
        }

        /// The checkout in `dir` is whole: at the forge's `HEAD`, on its
        /// branch, nothing changed, and noted as seeded there.
        fn current(&self, dir: &str) {
            let w = self.workspace().join(dir);
            assert_eq!(ok(git(&w, &["rev-parse", "HEAD"])), self.forge.head(), "{dir}");
            assert_eq!(ok(git(&w, &["status", "--short", "--branch"])), "## main...origin/main", "{dir}");
            assert_eq!(std::fs::read_to_string(w.join(".git").join("pill-seeded")).unwrap().trim(), self.forge.head(), "{dir}");
            assert!(!w.join(".git").join(".pill-seeding").exists(), "{dir}");
            assert_eq!(ok(git(&w, &["for-each-ref", "--format=%(refname)", "refs/heads"])), "refs/heads/main", "{dir}");
            ok(git(&w, &["fsck", "--connectivity-only"]));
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
    /// path to it says so, with what it printed on either.
    #[tokio::test]
    async fn a_workspace_that_cannot_be_made_says_the_plugins_error_or_that_no_path_came() {
        for (name, exit, says, errs, why) in [
            ("plugin", 1, r#"{"error":{"code":"unavailable","message":"502 from the provider"}}"#, "", "its workspace could not be made: unavailable: 502 from the provider"),
            ("silent", 1, "", "", "its workspace could not be made: it exited 1"),
            ("no-path", 0, "", " \n", "its workspace could not be made: it printed no workspace path"),
            ("no-path-said", 0, "ready ?_token=abc123\n", "", "its workspace could not be made: it printed no workspace path (stdout: ready ?_token=[redacted])"),
            ("no-path-erred", 0, "", "pwd: gone ?_token=abc123\n", "its workspace could not be made: it printed no workspace path (stderr: pwd: gone ?_token=[redacted])"),
            ("no-path-both", 0, "ready\n", "pwd: gone\n", "its workspace could not be made: it printed no workspace path (stdout: ready) (stderr: pwd: gone)"),
        ] {
            let s = Seeding::new(&format!("seed-prepare-{name}"));
            s.answer("prepare", 1, exit, says);
            std::fs::write(s.here.join("prepare.errs"), errs).unwrap();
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

    /// What a plugin says last of an `exec` it stopped past its time.
    const RAN_PAST: &str = "pill-sandbox-mock: the command ran past 57 s and was stopped";

    /// A step its plugin stopped past its time, or a signal cut, reads as
    /// one that may pass however much it said before that: its exit is kept
    /// past the cut of what it said. It is tried no more often than any other
    /// failure on the way, so one that always runs out of time ends the
    /// seeding after as many tries.
    #[tokio::test]
    async fn a_step_cut_off_reads_as_one_that_may_pass_however_much_it_said() {
        let long = format!("{}\n{RAN_PAST}\n", "Receiving objects \u{e9} ".repeat(40));
        assert!(long.chars().count() > 600);
        for (kind, said, tries) in [("prepare", "its workspace could not be made: ", 1), ("receive", "its clone could not be sent: ", 12), ("checkout", "its checkout failed: ", 3)] {
            for (name, exit, errs, ends) in [
                ("short", 124, RAN_PAST, "the command ran past 57 s and was stopped (it exited 124)"),
                ("long", 124, long.as_str(), " (it exited 124)"),
                ("silent", 124, "", ": it exited 124"),
                ("signal", 143, "Terminated", "Terminated (it exited 143)"),
            ] {
                let s = Seeding::new(&format!("seed-cut-{kind}-{name}"));
                s.complain(kind, 99, exit, errs);
                let fail = s.seed(&[required(URL, ".", None)]).await.unwrap_err();
                assert_eq!(fail.kind, SeedFailKind::Sandbox, "{kind} {name}: {fail:?}");
                assert!(fail.why.contains(said) && fail.why.ends_with(ends), "{kind} {name}: {}", fail.why);
                assert_eq!(fail.why.matches("it exited").count(), 1, "{kind} {name}: {}", fail.why);
                assert_eq!(fail.why.contains("ran past"), name == "short", "{kind} {name}: the note itself is cut: {}", fail.why);
                assert!(crate::runner::sandbox_says_transient(&fail.why.to_lowercase()), "{kind} {name}: {}", fail.why);
                assert_eq!(s.execs(kind), tries, "{kind} {name}");
            }
            // One that failed of its own is said as it was, and never waited
            // out.
            let s = Seeding::new(&format!("seed-cut-{kind}-own"));
            s.complain(kind, 99, 1, &"No space left on device ".repeat(40));
            let fail = s.seed(&[required(URL, ".", None)]).await.unwrap_err();
            assert!(fail.why.contains("No space left") && !fail.why.contains("it exited"), "{kind}: {}", fail.why);
            assert!(!crate::runner::sandbox_says_transient(&fail.why.to_lowercase()), "{kind}: {}", fail.why);
        }

        // A checkout that ran out of time once is made at its next try.
        let s = Seeding::new("seed-cut-once");
        s.complain("checkout", 1, 124, &long);
        s.seed(&[required(URL, ".", None)]).await.unwrap();
        assert_eq!(s.execs("checkout"), 2);
    }

    /// A checkout really cut off part made is what its seeding ends with,
    /// though each later try fails on what it left: killed, its mark (never
    /// removed under it, as it may still run); stopped by a signal it cleans
    /// up after, the files it had written to the workspace itself.
    #[tokio::test]
    async fn a_checkout_cut_off_part_made_is_said_past_what_it_left() {
        type Case<'a> = (&'a str, &'a str, &'a [&'a str], Option<&'a str>, &'a str);
        let late = format!("{}\n{RAN_PAST}\n", "Updating files \u{e9} ".repeat(40));
        let cases: [Case; 5] = [
            ("killed-late", ".", &["KILL"], Some(late.as_str()), " (it exited 124)"),
            ("killed-late-in", "site", &["KILL"], Some(late.as_str()), " (it exited 124)"),
            ("killed", ".", &["KILL"], None, "it exited 137"),
            ("stopped", ".", &["TERM"], None, "it exited 143"),
            ("stopped-in", "site", &["TERM", "TERM", "HUP"], None, "it exited 129"),
        ];
        for (name, dir, signals, late, exit) in cases {
            let s = Seeding::new(&format!("seed-part-{name}"));
            s.cut(signals, late);
            let fail = s.seed(&[required(URL, dir, None)]).await.unwrap_err();
            assert_eq!(fail.kind, SeedFailKind::Sandbox, "{name}: {fail:?}");
            assert!(fail.why.contains("its checkout failed: ") && fail.why.trim_end_matches(')').ends_with(exit.trim_end_matches(')')), "{name}: {}", fail.why);
            assert!(!fail.why.contains(STILL_MADE) && !fail.why.contains("not empty"), "{name}: {}", fail.why);
            assert!(crate::runner::sandbox_says_transient(&fail.why.to_lowercase()), "{name}: {}", fail.why);
            assert_eq!(s.execs("checkout"), 3, "{name}");
            let mark = s.workspace().join(dir).join(".git").join(".pill-seeding");
            assert_eq!(mark.exists(), signals == ["KILL"], "{name}: a mark is left alone");
        }

        // Stopped once and cleaned up after, it is made at its next try.
        let s = Seeding::new("seed-part-once");
        s.cut(&["TERM"], None);
        s.seed(&[required(URL, "site", None)]).await.unwrap();
        assert_eq!(s.execs("checkout"), 2);

        // One in the way that no try of this seeding was cut off in is said
        // as it is.
        let s = Seeding::new("seed-part-other");
        std::fs::create_dir_all(s.workspace().join("site").join(".git")).unwrap();
        std::fs::write(s.workspace().join("site").join(".git").join(".pill-seeding"), "").unwrap();
        let fail = s.seed(&[required(URL, "site", None)]).await.unwrap_err();
        assert!(fail.why.contains(STILL_MADE) && !crate::runner::sandbox_says_transient(&fail.why.to_lowercase()), "{}", fail.why);
        assert_eq!(s.execs("checkout"), 3);
    }

    /// An exit is added only where it says the script was cut off, once, and
    /// never beside the plugin's own error.
    #[test]
    fn an_exit_is_added_only_where_the_script_was_cut_off() {
        for code in [Some(124), Some(129), Some(130), Some(137), Some(141), Some(143), None] {
            let exit = exec_failed(code, "", "");
            assert_eq!(with_cut_exit("said".into(), code, ""), format!("said ({exit})"));
            assert_eq!(with_cut_exit(exit.clone(), code, ""), exit, "never twice");
            assert_eq!(with_cut_exit("unauthorized: no".into(), code, r#"{"error":{"code":"unauthorized","message":"no"}}"#), "unauthorized: no");
        }
        for code in [1, 2, 3, 126, 127, 128, 134, 139] {
            assert_eq!(with_cut_exit("said".into(), Some(code), ""), "said", "{code}");
        }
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
        let fail = seed_with(&s.sandboxes, &s.provider, "sb-1", &s.workspace().display().to_string(), &[required(URL, ".", None)], &[], &limits, SendRetry::PROD, &SeedTimes::default(), SeedInto::Thread).await.unwrap_err();
        assert!(fail.why.ends_with(SEEDING_TIMED_OUT), "{}", fail.why);
        timed_out(&fail.why);

        let seed = seed_of(None);
        let cloned = clone_on_hub_with(&seed, &s.forge.limits, Duration::from_secs(20), FAST).await.unwrap();
        let times = SeedTimes::default();
        let cloned = packed_whole(&seed, &s.forge.limits, &times, cloned, tokio::time::Instant::now() + Duration::from_secs(20)).await.unwrap();
        let guest = Guest::said("/nowhere", &times, SeedInto::Thread).unwrap();
        match send_and_check_out(&s.sandboxes, &s.provider, "sb-1", &guest, &seed, 0, &cloned, ("", ""), tokio::time::Instant::now(), &PIECE_BACKOFFS, true, false, &mut false).await {
            Err(Attempt::Final(fail)) => assert_eq!(fail, SeedError::sandbox(SEEDING_TIMED_OUT.into())),
            Err(Attempt::Again(fail) | Attempt::Refused(fail) | Attempt::CutOff(fail) | Attempt::InTheWay(fail)) => panic!("not said as out of time: {fail}"),
            Ok(()) => panic!("sent past its deadline"),
        }

        // No time for its clone, and its wait for one cut.
        let s = Seeding::new("seed-clone-out-of-time");
        timed_out(&clone_on_hub_with(&seed, &s.forge.limits, Duration::ZERO, FAST).await.err().unwrap());
        s.forge.hold("clone");
        let why = clone_on_hub_with(&seed, &s.forge.limits, Duration::from_secs(1), FAST).await.err().unwrap();
        assert_eq!(why, "its clone was not done in the 1 s this seeding had left (timed out)");
        assert!(crate::runner::sandbox_says_transient(&why), "{why}");

        // Its fetch cut while it ran, with an older commit cached: said by
        // the whole seeding, in words a start is tried again for too.
        let s = Seeding::new("seed-clone-cut");
        drop(s.forge.fetch(&seed).await.unwrap());
        s.forge.commit("again\n");
        std::fs::write(s.forge.ctl.join("fetch.sleep"), "30").unwrap();
        let limits = SeedLimits { clone: Duration::from_secs(3), ..s.forge.limits.clone() };
        let fail = seed_with(&s.sandboxes, &s.provider, "sb-1", &s.workspace().display().to_string(), &[required(URL, ".", None)], &[], &limits, SendRetry::PROD, &SeedTimes::default(), SeedInto::Thread).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Hub);
        assert!(fail.why.contains("its fetch took longer than") && fail.why.ends_with("s (timed out)"), "{}", fail.why);
        assert!(crate::runner::sandbox_says_transient(&fail.why), "{}", fail.why);
        assert_eq!(s.execs("receive"), 0, "the older commit is never sent");
    }

    /// A clone that cannot be put in the cache leaves nothing half written
    /// there, and no description of it.
    #[tokio::test]
    async fn a_clone_that_cannot_be_cached_leaves_nothing_half_written() {
        let f = Remote::new("uncached");
        let entry = f.entry(&seed_of(None));
        drop(f.fetch(&seed_of(None)).await.unwrap());
        let mirror = files_in(&entry.dir);
        let packed = f.root.join("packed");
        std::fs::write(&packed, "a clone").unwrap();
        // A folder in the way of its tarball.
        std::fs::create_dir_all(entry.tar().join("in-the-way")).unwrap();
        let why = entry.publish_tar(&packed, &HeadRef { oid: f.head(), symref: Some("refs/heads/main".into()) }).await.unwrap_err();
        assert!(why.starts_with("caching its clone: "), "{why}");
        assert_eq!(files_in(&entry.dir), mirror);
        assert_eq!(std::fs::read_to_string(&packed).unwrap(), "a clone", "what is sent is kept");

        // Where nothing may be cached at all, it is sent all the same.
        std::fs::remove_dir_all(&entry.dir).unwrap();
        std::fs::write(&entry.dir, "in the way").unwrap();
        assert_eq!(f.unpack(&f.fetch(&seed_of(None)).await.unwrap()).await.0, "hello\n");
        assert_eq!(std::fs::read_to_string(&entry.dir).unwrap(), "in the way");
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
        let quick = Duration::from_millis(200);
        assert!(token_worth_asking_again(NotGiven::Failing, quick, wait));
        assert!(!token_worth_asking_again(NotGiven::Failing, wait, wait), "its whole wait spent");
        assert!(!token_worth_asking_again(NotGiven::Refused, quick, wait), "a refusal");
        assert!(!token_worth_asking_again(NotGiven::Away, quick, wait), "its own asks waited for it already");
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
        assert!(String::from_utf8_lossy(&ran.stderr).contains(STILL_MADE));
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

    /// An `rm` that is killed, and the script that ran it with it, once it
    /// has deleted the mark of what it was to delete whole.
    const CUT_RM: &str = r#"#!/bin/sh
if [ "$1" = "-rf" ] && [ -e "$2" ]; then
  PATH="$CUT_PATH" find "$2" -name .pill-seeding -exec rm -f {} +
  kill -s KILL "$PPID"
  exit 0
fi
PATH="$CUT_PATH" exec rm "$@"
"#;

    /// A checkout killed as it cleans up after itself never leaves a `.git`
    /// that lost its mark, which the next try would take for one made: that
    /// makes it whole, and nothing is left aside. The same in each shell a
    /// sandbox's `sh` may be.
    #[test]
    fn a_checkout_killed_as_it_cleans_up_is_made_whole_by_the_next() {
        let root = scratch("seeding-cleanup");
        let (src, cut) = (root.join("src"), root.join("cut"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&cut).unwrap();
        exec_ready_script(&cut.join("rm"), CUT_RM);
        ok(git(&src, &["init", "-q"]));
        std::fs::write(src.join("README.md"), "hello\n").unwrap();
        ok(git(&src, &["add", "README.md"]));
        ok(git(&src, &["commit", "-q", "-m", "first"]));
        let path = std::env::var("PATH").unwrap();
        for shell in ["sh", "dash", "bash"] {
            if std::process::Command::new(shell).args(["-c", ":"]).output().is_err() {
                assert_ne!(shell, "sh");
                continue;
            }
            for dir in [".", "site"] {
                let case = format!("{shell}-{}", if dir == "." { "root" } else { dir });
                let (home, w) = (root.join(format!("{case}-home")), root.join(format!("{case}-w")));
                std::fs::create_dir_all(&w).unwrap();
                let run = |name: &str, path: &str| {
                    std::process::Command::new(shell)
                        .args(["-c", CHECKOUT, "pill", w.to_str().unwrap(), dir, "https://forge.invalid/acme/site.git", name])
                        .env("HOME", &home)
                        .env("PATH", path)
                        .env("CUT_PATH", std::env::var("PATH").unwrap())
                        .env("GIT_CONFIG_GLOBAL", "/dev/null")
                        .env("GIT_CONFIG_NOSYSTEM", "1")
                        .env_remove("PILL_SANDBOX_HOME")
                        .output()
                        .unwrap()
                };
                // Its clone never came, so it fails, and is killed cleaning
                // up; twice, so a try finds what one before left aside.
                for name in ["lost-1.tar", "lost-2.tar"] {
                    let ran = run(name, &format!("{}:{path}", cut.display()));
                    assert_eq!(ran.status.code(), None, "{case}: killed: {ran:?}");
                    assert!(!w.join(dir).join(".git").exists(), "{case}: nothing to take for a checkout");
                }
                let name = format!("{case}.tar");
                packed(&root, &src, &home, &name);
                let ran = run(&name, &path);
                assert!(ran.status.success(), "{case}: {}", String::from_utf8_lossy(&ran.stderr));
                assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "cloned", "{case}");
                assert_eq!(std::fs::read_to_string(w.join(dir).join("README.md")).unwrap(), "hello\n", "{case}");
                for at in [w.clone(), w.join(dir)] {
                    let left: Vec<_> = std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().file_name()).filter(|n| n.to_string_lossy().contains(".pill-gone.")).collect();
                    assert!(left.is_empty(), "{case}: {left:?}");
                }
                // One that only fails leaves nothing of itself, nor aside.
                if dir == "site" {
                    std::fs::remove_dir_all(w.join(dir)).unwrap();
                    assert_eq!(run("lost-3.tar", &path).status.code(), Some(1), "{case}");
                    assert_eq!(std::fs::read_dir(&w).unwrap().count(), 0, "{case}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Has `sh` start with the signals its script traps not ignored: a shell
    /// never traps one ignored as it started, as INT is in the background and
    /// HUP under `nohup`, and these tests may themselves be run so.
    #[cfg(unix)]
    fn heeds_signals(sh: &mut std::process::Command) {
        // SAFETY: `signal` is async-signal-safe.
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(sh, || {
                for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
                    libc::signal(signal, libc::SIG_DFL);
                }
                Ok(())
            });
        }
    }

    /// A signal that waits as the shell comes to a `$(...)` ends a checkout,
    /// and an update, as any other does: its own exit code, nothing said, what
    /// it was sent removed. Bash 5.2, as `sh` too, lost it where the trap was
    /// one line; zsh as `sh` refuses the trap that is not.
    #[cfg(unix)]
    #[test]
    fn a_signal_that_waits_as_a_substitution_is_read_still_ends_a_checkout_and_an_update() {
        let root = scratch("seeding-signal-waits");
        let (home, w) = (root.join("home"), root.join("w"));
        let seed = home.join(".pill/seed");
        std::fs::create_dir_all(&seed).unwrap();
        std::fs::create_dir_all(&w).unwrap();
        let mut shells: Vec<String> = ["sh", "dash", "bash"].into_iter().filter(|shell| std::process::Command::new(shell).args(["-c", ":"]).output().is_ok()).map(str::to_string).collect();
        // Bash and zsh each as `sh` too, where they are here.
        for shell in ["bash", "zsh"] {
            let at = std::process::Command::new("sh").args(["-c", &format!("command -v {shell}")]).output().unwrap();
            if at.status.success() {
                let as_sh = root.join(format!("as-{shell}/sh"));
                std::fs::create_dir_all(as_sh.parent().unwrap()).unwrap();
                std::os::unix::fs::symlink(String::from_utf8_lossy(&at.stdout).trim(), &as_sh).unwrap();
                shells.push(as_sh.to_str().unwrap().to_string());
            }
        }
        const LAST: &str = "trap 'exit 143' TERM\n";
        for shell in &shells {
            for (what, script, args) in [("checkout", CHECKOUT, [w.to_str().unwrap(), ".", URL, "s.tar", "", ""]), ("update", UPDATE, [w.to_str().unwrap(), ".", "s.tar", "base", "head", ""])] {
                for (signal, code) in [("HUP", 129), ("INT", 130), ("TERM", 143)] {
                    std::fs::write(seed.join("s.tar"), "sent").unwrap();
                    assert_eq!(script.matches(LAST).count(), 1, "{what}");
                    // Sent from one `$(...)` of a word, so that it waits as
                    // the shell comes to the next. Bash heeds an INT only
                    // while it reads what the first says, hence the sleep.
                    let script = script.replace(LAST, &format!("{LAST}: \"$(kill -{signal} $$; sleep 0.3)$(echo x)\"\necho 'went on'\nexit 0\n"));
                    let mut sh = std::process::Command::new(shell);
                    sh.args(["-c", &script, "pill"]).args(args).env("HOME", &home).env_remove("PILL_SANDBOX_HOME");
                    heeds_signals(&mut sh);
                    let out = sh.output().unwrap();
                    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
                    assert_eq!((out.status.code(), said.as_str()), (Some(code), ""), "{shell}: {what}: {signal}");
                    assert!(!seed.join("s.tar").exists(), "{shell}: {what}: {signal}: what it was sent is left");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The hub's log says both what a try hit and the earlier cut its
    /// seeding ends with, neither with the key in it.
    #[test]
    fn a_try_that_hit_what_a_cut_one_left_is_logged_with_both() {
        let seed = Seed { url: URL.into(), ..seed_of(Some("ghp_kept")) };
        let cut = SeedError::sandbox("its checkout failed: ghp_kept (it exited 124)".into());
        let hit = SeedError::sandbox(format!("its checkout failed: {STILL_MADE} ghp_kept"));
        let both = not_put(&seed, &cut, Some(&hit));
        assert!(both.starts_with(&format!("{URL} could not be put in a thread's sandbox (its checkout failed: {STILL_MADE} ")), "{both}");
        assert!(both.contains("; an earlier try was cut off: its checkout failed: ") && both.ends_with(" (it exited 124))"), "{both}");
        assert!(!both.contains("ghp_kept"), "{both}");
        let one = not_put(&seed, &cut, None);
        assert!(one.ends_with(" (it exited 124))") && !one.contains("earlier try") && !one.contains("ghp_kept"), "{one}");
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


    /// A sandbox whose disk came with the repository is sent nothing where
    /// that is the forge's `HEAD`, else only what changed since, over and
    /// over, in its workspace or a folder of its own: its files, its branch
    /// and its remote's are the new commit's, and what Git ignores is kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_checkout_the_sandbox_came_with_is_sent_only_what_changed() {
        for dir in [".", "site"] {
            let s = Seeding::new("seed-delta");
            let blob = s.large();
            std::fs::write(s.forge.src.join("gone"), "gone\n").unwrap();
            std::fs::write(s.forge.src.join(".gitignore"), "target\n").unwrap();
            ok(git(&s.forge.src, &["add", "gone", ".gitignore"]));
            s.forge.commit("one\n");
            let seed = required(URL, dir, None);
            assert_eq!(s.again(&seed).await, (false, [5, 1, 0]), "{dir}: all of it");
            s.current(dir);
            let w = s.workspace().join(dir);
            std::fs::create_dir_all(w.join("target")).unwrap();
            std::fs::write(w.join("target").join("built"), "built").unwrap();

            assert_eq!(s.again(&seed).await, (true, [0, 0, 0]), "{dir}: nothing to send");
            s.current(dir);

            s.forge.calls();
            for text in ["two\n", "three\n"] {
                // Several commits behind.
                s.forge.commit("between\n");
                ok(git(&s.forge.src, &["rm", "-q", "--ignore-unmatch", "gone"]));
                s.forge.commit(text);
                assert_eq!(s.again(&seed).await, (true, [1, 0, 1]), "{dir}: one small piece");
                assert_eq!(s.forge.calls(), ["ls-remote", "fetch"], "{dir}: its new commit alone, and what changed worked out here");
                s.current(dir);
                assert_eq!(std::fs::read_to_string(w.join("README.md")).unwrap(), text);
                assert!(!w.join("gone").exists() && std::fs::read(w.join("blob")).unwrap() == blob, "{dir}");
                assert_eq!(std::fs::read_to_string(w.join("target").join("built")).unwrap(), "built", "what Git ignores is kept");
                assert_eq!(s.again(&seed).await, (true, [0, 0, 0]), "{dir}: at it now");
                assert_eq!(s.forge.calls(), ["ls-remote"]);
            }

            // Its history written over: still only what differs.
            ok(git(&s.forge.src, &["commit", "-q", "--amend", "-m", "written over"]));
            assert_eq!(s.again(&seed).await, (true, [1, 0, 1]), "{dir}");
            s.current(dir);

            // Its branch renamed.
            ok(git(&s.forge.src, &["branch", "-m", "trunk"]));
            s.forge.commit("renamed\n");
            assert!(s.again(&seed).await.0);
            assert_eq!(ok(git(&w, &["status", "--short", "--branch"])), "## trunk...origin/trunk");
            assert_eq!(ok(git(&w, &["for-each-ref", "--format=%(refname)", "refs/heads"])), "refs/heads/trunk");
            assert!(files_in(&s.forge.work()).is_empty(), "nothing of it is left on the hub");
        }
    }

    /// Where what changed cannot be worked out (the forge has the commit no
    /// more, or refuses it) or put in, all of the repository is sent in the
    /// place of what was there, which nothing of is left but what Git
    /// ignores. The forge's refusal of that commit drops nothing cached.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_checkout_that_cannot_be_brought_forward_is_replaced_whole() {
        for dir in [".", "site"] {
            let s = Seeding::new("seed-delta-fails");
            std::fs::write(s.forge.src.join("gone"), "gone\n").unwrap();
            std::fs::write(s.forge.src.join(".gitignore"), "target\n").unwrap();
            ok(git(&s.forge.src, &["add", "gone", ".gitignore"]));
            s.forge.commit("one\n");
            let seed = required(URL, dir, None);
            s.again(&seed).await;
            let w = s.workspace().join(dir);
            std::fs::write(w.join("target"), "built").unwrap();
            ok(git(&s.forge.src, &["rm", "-q", "gone"]));
            s.forge.commit("two\n");

            // The hub knows nothing of the commit it has any more.
            s.forge.entry(&seed).evict();
            s.forge.fail("fetch", "403", Some(1));
            assert_eq!(s.again(&seed).await, (false, [1, 1, 0]), "{dir}: refused");
            s.current(dir);
            assert!(!w.join("gone").exists() && w.join("target").exists(), "{dir}");
            assert!(s.forge.entry(&seed).load().is_some(), "still cached");

            // Known no more to the hub alone: asked of the forge.
            s.forge.commit("asked\n");
            s.forge.entry(&seed).evict();
            drop(s.forge.calls());
            assert_eq!(s.again(&seed).await, (true, [1, 0, 1]), "{dir}: worked out all the same");
            assert_eq!(s.forge.calls(), ["clone", "fetch"]);
            s.current(dir);

            // The commit it has is none of the forge's any more.
            s.forge.commit("three\n");
            std::fs::write(w.join(".git").join("pill-seeded"), "").unwrap();
            ok(git(&w, &["commit", "-q", "--allow-empty", "-m", "the forge's no more"]));
            std::fs::write(w.join(".git").join("pill-seeded"), ok(git(&w, &["rev-parse", "HEAD"]))).unwrap();
            assert_eq!(s.again(&seed).await, (false, [1, 1, 0]), "{dir}: not there");
            s.current(dir);

            // Sent, and not put in.
            s.forge.commit("four\n");
            s.fail("update", 1);
            assert_eq!(s.again(&seed).await, (false, [2, 1, 1]), "{dir}: not put in");
            s.current(dir);

            // Not put in, and the whole of it dropped on its way once.
            s.forge.commit("five\n");
            s.fail("update", 1);
            s.fail("checkout", 1);
            assert_eq!(s.again(&seed).await, (false, [3, 2, 1]), "{dir}: tried again");
            s.current(dir);
            assert_eq!(s.again(&seed).await, (true, [0, 0, 0]), "{dir}");
        }
    }

    /// A checkout with anything of anyone's own in it (a file changed or
    /// added, a commit, a branch, a stash, a worktree, another remote), or
    /// not one seeded, is never brought forward nor replaced: left as it is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_checkout_with_anything_of_ones_own_is_left_as_it_is() {
        type Own = (&'static str, fn(&Path));
        let owns: [Own; 9] = [
            ("changed", |w| std::fs::write(w.join("README.md"), "mine\n").unwrap()),
            ("added", |w| std::fs::write(w.join("mine"), "mine\n").unwrap()),
            ("committed", |w| drop(ok(git(w, &["commit", "-q", "--allow-empty", "-m", "mine"])))),
            ("branched", |w| {
                ok(git(w, &["switch", "-q", "-c", "mine"]));
                ok(git(w, &["commit", "-q", "--allow-empty", "-m", "mine"]));
                ok(git(w, &["switch", "-q", "main"]));
            }),
            ("stashed", |w| {
                std::fs::write(w.join("README.md"), "mine\n").unwrap();
                ok(git(w, &["stash", "-q"]));
            }),
            ("worktree", |w| drop(ok(git(w, &["worktree", "add", "-q", "--detach", "../elsewhere"])))),
            ("remote", |w| drop(ok(git(w, &["remote", "set-url", "origin", "https://forge.invalid/acme/other.git"])))),
            ("not seeded", |w| std::fs::remove_file(w.join(".git").join("pill-seeded")).unwrap()),
            ("being made", |w| std::fs::write(w.join(".git").join(".pill-seeding"), "").unwrap()),
        ];
        for (what, own) in owns {
            let s = Seeding::new("seed-delta-own");
            let seed = Seed { dir: "site".into(), ..seed_of(None) };
            s.again(&seed).await;
            let w = s.workspace().join("site");
            own(&w);
            let (head, readme) = (ok(git(&w, &["rev-parse", "HEAD"])), std::fs::read_to_string(w.join("README.md")).unwrap());
            s.forge.commit("two\n");
            let sent = s.execs("receive");
            drop(s.forge.calls());
            let seeded = s.seed(&[seed]).await;
            assert_eq!(seeded.is_ok(), what != "being made", "{what}: {seeded:?}");
            assert_eq!(s.execs("update"), 0, "{what}");
            if what != "being made" {
                assert_eq!((s.execs("receive"), s.forge.calls()), (sent, Vec::new()), "{what}: nothing cloned nor sent for it");
            }
            assert_eq!((ok(git(&w, &["rev-parse", "HEAD"])), std::fs::read_to_string(w.join("README.md")).unwrap()), (head, readme), "{what}: as it was");
        }
    }

    /// One brought forward, or there already, is given the person's identity
    /// where Git has none for it, never over one set; one there already, in
    /// the call it is looked at in, and no other. Where its forge writes their
    /// email another way, that is the newest commit's, not the one it came at.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_checkout_the_sandbox_came_with_is_given_the_persons_identity() {
        let s = Seeding::new("seed-delta-identity");
        s.again(&seed_of(None)).await;
        let who = |name: &str| Seed { identity: Some(GitIdentity { name: name.into(), email: format!("{name}@users.noreply.github.com") }), ..seed_of(None) };
        let named = || ok(git(&s.workspace(), &["config", "--local", "--get", "user.name"]));
        assert_eq!(s.again(&who("ada")).await, (true, [0, 0, 0]), "nothing sent, nor asked");
        assert_eq!(named(), "ada");
        assert_eq!(s.again(&who("grace")).await, (true, [0, 0, 0]));
        s.forge.commit("two\n");
        assert_eq!(s.again(&who("grace")).await, (true, [1, 0, 1]));
        assert_eq!(named(), "ada", "never over one set");
        s.current(".");

        for seeds in [1, 2] {
            let s = Seeding::new("seed-delta-email");
            let seeds: Vec<Seed> = ["a", "b"][..seeds].iter().map(|dir| Seed { dir: (*dir).into(), ..who("ada") }).collect();
            let nobodys: Vec<Seed> = seeds.iter().map(|seed| Seed { identity: None, ..seed.clone() }).collect();
            s.seed(&nobodys).await.unwrap();
            ok(git(&s.forge.src, &["-c", "user.email=7+ada@users.noreply.github.com", "commit", "-q", "--allow-empty", "-m", "mine"]));
            // Cut off as it is set, it is marked still: never taken for done.
            let marks = s.here.join("marks");
            s.tool("git", &format!("#!/bin/sh\ncase \"$*\" in *' --unset user.email'|*' config user.email 7+'*) if [ -e \"$4/.git/.pill-seeding\" ]; then echo marked; else echo unmarked; fi >> '{}' ;; esac\nPATH=\"${{PATH#*:}}\" exec git \"$@\"\n", marks.display()));
            assert_eq!(s.started_with(&seeds, SeedInto::Thread).await, (true, false, [1, 0, 1]));
            assert_eq!(std::fs::read_to_string(&marks).unwrap().lines().collect::<Vec<_>>(), vec!["marked"; 2 * seeds.len()]);
            for seed in &seeds {
                s.current(&seed.dir);
                assert_eq!(ok(git(&s.workspace().join(&seed.dir), &["config", "--local", "--get", "user.email"])), "7+ada@users.noreply.github.com");
            }
        }
    }

    /// What changed in several repositories goes to the sandbox as one
    /// archive, in one call, and is checked out in one more, however many
    /// there are; where nothing changed in any, there is no call at all but
    /// the one they are looked at in. Compressed as the sandbox can unpack it.
    /// What is more than one call carries by itself is sent alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn what_changed_in_several_repositories_is_sent_and_checked_out_in_one_call_each() {
        let hub_has = std::process::Command::new("zstd").arg("--version").output().is_ok_and(|out| out.status.success());
        let dirs = ["a", "b", "c d", "e", "f", "g"];
        assert!(dirs.len() > SEED_CONCURRENCY, "more than are at work at once");
        for (takes, into) in [(false, SeedInto::Thread), (true, SeedInto::Thread), (true, SeedInto::RepoBase)] {
            let s = Seeding::new("seed-together");
            let seeds = dirs.map(|dir| Seed { identity: Some(GitIdentity { name: "ada".into(), email: "ada@example.com".into() }), required: dir == "b", ..required(URL, dir, None) });
            if takes {
                // More than what changes below, and nothing like it.
                std::fs::write(s.forge.src.join("blob"), noise(2 * PIECE).into_iter().rev().collect::<Vec<u8>>()).unwrap();
                ok(git(&s.forge.src, &["add", "blob"]));
                s.forge.commit("one\n");
            }
            s.seed(&seeds.clone().map(|seed| Seed { identity: None, ..seed })).await.unwrap();
            assert_eq!(s.started_with(&seeds, into).await, (true, false, [0, 0, 0]), "{into:?}: nothing new");
            for dir in dirs {
                assert_eq!(ok(git(&s.workspace().join(dir), &["config", "--local", "--get", "user.email"])), "ada@example.com", "{dir}: in the call it was looked at in");
            }
            s.forge.commit("two\n");
            if takes {
                std::fs::write(s.here.join("tar.takes"), "").unwrap();
                s.forge.commit_noise(PIECE + 1);
            }
            std::fs::write(s.here.join("pieces"), "").unwrap();
            let prepared = s.execs("prepare");
            assert_eq!(s.started_with(&seeds, into).await, (true, false, if takes { [0, 0, dirs.len()] } else { [1, 0, 1] }), "{takes}, {into:?}");
            assert_eq!(s.execs("prepare"), prepared + 1);
            let sent = std::fs::read_to_string(s.here.join(if takes { "tars" } else { "pieces" })).unwrap();
            assert_eq!(sent.lines().count(), if takes { dirs.len() } else { 1 }, "{sent}");
            assert!(takes || sent.contains(if hub_has { ".tar.zst" } else { ".tgz" }), "{sent}");
            for dir in dirs {
                s.current(dir);
            }
            assert_eq!(s.started_with(&seeds, into).await, (true, false, [0, 0, 0]));
        }
    }

    /// What changed in several that is more than one call carries together
    /// goes in as few calls as carry it, none of which waits for a place among
    /// the hub's bulk uploads: with every one of those taken, each repository
    /// is brought forward all the same.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn what_changed_in_several_repositories_waits_for_no_bulk_upload() {
        let dirs = ["a", "b", "c", "d", "e"];
        let s = Seeding::bounded("seed-together-bulk", 1);
        // More than what changes below, and nothing like it.
        std::fs::write(s.forge.src.join("blob"), noise(2 * PIECE).into_iter().rev().collect::<Vec<u8>>()).unwrap();
        ok(git(&s.forge.src, &["add", "blob"]));
        s.forge.commit("one\n");
        let seeds = dirs.map(|dir| required(URL, dir, None));
        s.seed(&seeds).await.unwrap();
        // A sandbox that takes an archive whole, as a large one would be sent.
        std::fs::write(s.here.join("tar.takes"), "").unwrap();
        // Two of them fit in one call, and three do not.
        s.forge.commit_noise(PIECE * 2 / 5);
        let _ = std::fs::remove_file(s.here.join("tars"));
        let held = s.sandboxes.bulk_uploads().try_acquire("another").expect("the only one");
        assert_eq!(s.sandboxes.bulk_uploads().available(), 0);
        let (hit, whole, [receive, checkout, update]) = tokio::time::timeout(Duration::from_secs(60), s.started_with(&seeds, SeedInto::Thread)).await.expect("none waits for a bulk upload");
        assert_eq!((hit, whole, receive, checkout, update), (true, false, 3, 0, 3));
        assert!(!s.here.join("tars").exists(), "none sent as a bulk upload is");
        drop(held);
        for dir in dirs {
            s.current(dir);
        }
    }

    /// Several are split into calls that each carry no more than one may, the
    /// small ones first; one over that is alone.
    #[test]
    fn several_changes_are_split_into_calls_that_carry_them() {
        let most = PIECE as u64 - ARCHIVE_END;
        let split = |sizes: &[u64]| in_calls(sizes.to_vec(), |size| *size);
        assert_eq!(split(&[]), Vec::<Vec<u64>>::new());
        assert_eq!(split(&[1024, 512, 2048]), [vec![512, 1024, 2048]]);
        assert_eq!(split(&[most / 2, most / 2]), [vec![most / 2, most / 2]], "all one call carries");
        assert_eq!(split(&[most / 2, most / 2 + 1]), [vec![most / 2], vec![most / 2 + 1]]);
        assert_eq!(split(&[most * 2, 512, most, 512]), [vec![512, 512], vec![most], vec![most * 2]], "no small one is kept by a large one");
    }

    /// In a sandbox from a base with its project's repositories, the skills
    /// its thread may not have are gone before all else, and said; those it
    /// has, and the rest of the node's cache, are as they were. Nothing is
    /// removed from one a thread has worked in, nor as one is looked at again.
    #[cfg(unix)]
    #[tokio::test]
    async fn skills_a_thread_may_not_have_are_gone_before_it_starts() {
        use std::os::unix::fs::PermissionsExt;
        let s = Seeding::new("prune-skills");
        let (cache, at) = (s.here.join("boxes/sb-1/home/.pill/node/skill_cache"), s.workspace().display().to_string());
        let name = |c: char| format!("sha256-{}", c.to_string().repeat(64));
        let lay = || {
            for dir in [name('a'), name('b'), name('c'), ".stage-warm-7".into(), "blobs".into()] {
                let dir = cache.join(dir).join("references");
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("x.md"), "x").unwrap();
            }
            std::fs::write(cache.join("mine"), "x").unwrap();
            // As a skill's own archive may have left one.
            std::fs::set_permissions(cache.join(name('b')).join("references"), std::fs::Permissions::from_mode(0o555)).unwrap();
        };
        let held = || {
            let mut held: Vec<String> = std::fs::read_dir(&cache).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
            held.sort();
            held
        };
        let all = [".stage-warm-7".to_owned(), "blobs".into(), "mine".into(), name('a'), name('b'), name('c')];
        let fast = || SendRetry { backoffs: &[], piece_backoffs: &[], looks: LOOKS, together: TOGETHER };
        lay();
        for (skills, into, left, gone) in [
            (vec![], SeedInto::Thread, all.to_vec(), vec![]),
            (vec![name('a'), name('c'), name('d')], SeedInto::RepoBase, vec!["blobs".into(), "mine".into(), name('a'), name('c')], vec![".stage-warm-7".to_owned(), name('b')]),
            (vec![name('a'), name('c')], SeedInto::RepoBase, vec!["blobs".into(), "mine".into(), name('a'), name('c')], vec![]),
            (vec![], SeedInto::RepoBase, vec!["blobs".into(), "mine".into()], vec![name('a'), name('c')]),
        ] {
            let times = SeedTimes::default();
            // With nothing to seed too.
            seed_with(&s.sandboxes, &s.provider, "sb-1", &at, &[], &skills, &s.forge.limits, fast(), &times, into).await.unwrap();
            let mut pruned = times.pruned.into_inner().unwrap();
            pruned.sort();
            assert_eq!((held(), pruned), (left, gone), "{skills:?}, {into:?}");
        }
        lay();
        let prepare = ["sh", "-c", PREPARE, "pill", &at, "sealed:5", KEEP_SKILLS];
        let (code, out, err) = s.sandboxes.exec_in(&s.provider, "sb-1", &prepare, None, Duration::from_secs(20)).await.unwrap();
        assert!(code == Some(0) && !out.contains("pill-pruned"), "{out}{err}");
        assert_eq!(held(), all);
        // Where one cannot be removed, no thread starts beside it.
        s.tool("rm", "#!/bin/sh\nexit 1\n");
        let fail = seed_with(&s.sandboxes, &s.provider, "sb-1", &at, &[], &[name('a')], &s.forge.limits, fast(), &SeedTimes::default(), SeedInto::RepoBase).await.unwrap_err();
        assert!(fail.why.contains("a skill it may not have could not be removed"), "{}", fail.why);

        // However long that takes, its checkouts are looked at all the same:
        // none is taken for one that is not there.
        s.tool("rm", "#!/bin/sh\nPATH=\"${PATH#*:}\" exec rm \"$@\"\n");
        s.seed(&[required(URL, "site", None)]).await.unwrap();
        s.tool("rm", "#!/bin/sh\nsleep 6\nPATH=\"${PATH#*:}\" exec rm \"$@\"\n");
        let prepare = ["sh", "-c", PREPARE, "pill", &at, "sealed:5", &[name('a'), name('c'), ".stage-warm-7".into()].join(" "), "site", URL, "", ""];
        let (code, out, err) = s.sandboxes.exec_in(&s.provider, "sb-1", &prepare, None, Duration::from_secs(60)).await.unwrap();
        assert_eq!(code, Some(0), "{out}{err}");
        assert!(out.contains(&format!("pill-pruned {}\n", name('b'))), "{out}{err}");
        // Whether this machine's Git has a name of its own is no matter.
        let have = format!("pill-have {} ", s.forge.head());
        assert!(out.lines().any(|line| line.starts_with(&have) && line.ends_with(" site")), "{out}{err}");
    }

    /// One of several whose update fails is sent whole, and no other: theirs
    /// are kept. Where all of it is cut off, each is, over what that left.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_repository_not_brought_forward_with_the_others_is_sent_whole_alone() {
        let dirs = ["a", "b", "c"];
        for (what, took) in [("fails", [2, 1, 1]), ("killed", [4, 3, 1]), ("said nothing of", [4, 3, 1])] {
            let s = Seeding::new("seed-together-fails");
            let seeds = dirs.map(|dir| required(URL, dir, None));
            s.seed(&seeds).await.unwrap();
            s.forge.commit("two\n");
            match what {
                "fails" => s.tool("git", "#!/bin/sh\ncase \"$*\" in *\"/b reset --hard\"*) if mkdir \"$HOME/once\" 2>/dev/null; then echo 'no space left on b' >&2; exit 1; fi ;; esac\nPATH=\"${PATH#*:}\" exec git \"$@\"\n"),
                "killed" => {
                    s.cut(&[], None);
                    std::fs::write(s.here.join("update.cut"), "KILL\n").unwrap();
                }
                _ => s.answer("update", 1, 0, ""),
            }
            assert_eq!(s.started_with(&seeds, SeedInto::Thread).await, (what == "fails", true, took), "{what}");
            for dir in dirs {
                s.current(dir);
            }
            assert_eq!(s.started_with(&seeds, SeedInto::Thread).await, (true, false, [0, 0, 0]), "{what}");
        }
    }

    /// What ran on once its call was given up on changes nothing after the
    /// whole clones took its place, in any of them.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_update_of_several_still_running_is_taken_over_by_their_whole_clones() {
        let s = Seeding::new("seed-together-lost");
        let seeds = ["a", "b"].map(|dir| required(URL, dir, None));
        s.seed(&seeds).await.unwrap();
        s.forge.commit("two\n");
        // Both are fetching as the call is given up on.
        s.tool("git", &format!("#!/bin/sh\ncase \"$*\" in *\" fetch \"*) if ! mkdir '{0}.one' 2>/dev/null; then : > '{0}'; fi; sleep 3 ;; esac\nPATH=\"${{PATH#*:}}\" exec git \"$@\"\n", s.here.join("update.lost.at").display()));
        std::fs::write(s.here.join("update.lost"), RAN_PAST).unwrap();
        assert_eq!(s.started_with(&seeds, SeedInto::Thread).await, (false, true, [3, 2, 1]));
        tokio::time::sleep(Duration::from_secs(4)).await;
        for dir in ["a", "b"] {
            s.current(dir);
        }
    }

    /// One ready waits for those still to come, but no longer than it is
    /// given: not at all once none is.
    #[tokio::test(start_paused = true)]
    async fn what_changed_waits_no_longer_than_it_may_for_the_others() {
        let together = Together::default();
        let wait = Duration::from_millis(400);
        let began = tokio::time::Instant::now();
        together.all_came(wait).await;
        assert_eq!(began.elapsed(), Duration::ZERO, "none to come");
        together.waiting().coming = 2;
        let (one, other) = (Coming(&together), Coming(&together));
        let began = tokio::time::Instant::now();
        together.all_came(wait).await;
        assert!(began.elapsed() >= wait && began.elapsed() < wait * 2, "{:?}", began.elapsed());
        let began = tokio::time::Instant::now();
        let gone = async {
            drop(one);
            tokio::time::sleep(wait / 4).await;
            drop(other);
        };
        tokio::join!(together.all_came(wait), gone);
        assert!(began.elapsed() < wait / 2, "{:?}", began.elapsed());
        assert!(TOGETHER <= Duration::from_millis(500));
    }

    /// Nor does one that is late keep the others: each is brought forward,
    /// with whichever it came with.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn repositories_ready_at_different_times_are_all_brought_forward() {
        let s = Seeding::new("seed-together-apart");
        s.together.set(Duration::ZERO);
        let seeds = ["a", "b", "c", "d", "e"].map(|dir| required(URL, dir, None));
        s.seed(&seeds).await.unwrap();
        s.forge.commit("two\n");
        let (hit, whole, [receive, checkout, update]) = s.started_with(&seeds, SeedInto::Thread).await;
        assert!(hit && !whole && receive == update && (1..=seeds.len()).contains(&update) && checkout == 0, "{receive} {checkout} {update}");
        for seed in &seeds {
            s.current(&seed.dir);
        }
    }

    /// What is said of each is read by its number, whatever else is said.
    #[test]
    fn how_each_of_several_updates_went_is_read_by_its_number() {
        let out = "motd\npill-update 1 0 \npill-update 10 1 not this one\r\npill-update 2 128 fatal: bad object\npill-update 3 x\npill-update 0 0\n";
        assert_eq!((updated(out, 0), updated(out, 1)), (Some(Ok(())), Some(Ok(()))));
        assert!(updated(out, 2).unwrap().unwrap_err().contains("fatal: bad object"));
        assert!(updated(out, 10).unwrap().unwrap_err().ends_with("not this one"));
        assert_eq!((updated(out, 3), updated(out, 4)), (None, None));
        assert!(matches!(not_updated(updated("pill-update 0 137 \n", 0).unwrap().unwrap_err()), Attempt::CutOff(_)), "one killed may have left part of itself");
    }

    /// In a sandbox just started from a warm base, what tells a checkout was
    /// not seeded whole, or is another's, is still looked at; its files and
    /// its branches are not gone through. In any other they are.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_checkout_from_a_warm_base_is_told_without_going_through_its_files() {
        let s = Seeding::new("seed-sealed-look");
        let dirs = ["whole", "cut", "worktree", "moved", "elsewhere", "unmarked", "emptied", "changed", "branched"];
        s.seed(&dirs.map(|dir| required(URL, dir, None))).await.unwrap();
        let base = s.forge.head();
        let w = |dir: &str| s.workspace().join(dir);
        std::fs::write(w("cut").join(".git").join(".pill-seeding"), "update:1:x").unwrap();
        std::fs::create_dir(w("worktree").join(".git").join("worktrees")).unwrap();
        ok(git(&w("moved"), &["commit", "-q", "--allow-empty", "-m", "theirs"]));
        ok(git(&w("elsewhere"), &["remote", "set-url", "origin", "https://elsewhere.invalid/x.git"]));
        std::fs::remove_file(w("unmarked").join(".git").join("pill-seeded")).unwrap();
        std::fs::write(w("emptied").join(".git").join("pill-seeded"), "").unwrap();
        std::fs::write(w("changed").join("README.md"), "changed\n").unwrap();
        let tree = ok(git(&w("branched"), &["rev-parse", "HEAD^{tree}"]));
        let other = ok(git(&w("branched"), &["commit-tree", &tree, "-m", "theirs"]));
        ok(git(&w("branched"), &["branch", "theirs", &other]));
        let asked = s.here.join("asked");
        s.tool("git", &format!("#!/bin/sh\necho \"$*\" >> '{}'\nPATH=\"${{PATH#*:}}\" exec git \"$@\"\n", asked.display()));
        let have = || Found::Clean(Have { oid: base.clone(), named: false, mailed: false });
        let moved = ok(git(&w("moved"), &["rev-parse", "HEAD"]));
        for into in [SeedInto::RepoBase, SeedInto::Thread] {
            let _ = std::fs::remove_file(&asked);
            let (at, look) = (s.workspace().display().to_string(), look_within(Duration::from_secs(20), into));
            let mut command = vec!["sh", "-c", PREPARE, "pill", &at, &look];
            if into == SeedInto::RepoBase {
                command.push(KEEP_SKILLS);
            }
            command.extend(dirs.iter().flat_map(|dir| [*dir, URL, "", ""]));
            let (code, out, err) = s.sandboxes.exec_in(&s.provider, "sb-1", &command, None, Duration::from_secs(30)).await.unwrap();
            assert_eq!(code, Some(0), "{err}");
            let times = SeedTimes::default();
            let found = Guest::said(&out, &times, into).unwrap().found;
            let gone_through = into == SeedInto::Thread;
            for (dir, is) in [
                ("whole", have()),
                ("cut", Found::Unsure(None)),
                ("worktree", Found::Own(Some(base.clone()))),
                ("moved", Found::Own(Some(moved.clone()))),
                ("elsewhere", Found::Own(Some(base.clone()))),
                ("unmarked", Found::Own(Some(base.clone()))),
                ("emptied", Found::Unsure(Some(base.clone()))),
                ("changed", if gone_through { Found::Own(Some(base.clone())) } else { have() }),
                ("branched", if gone_through { Found::Own(Some(base.clone())) } else { have() }),
            ] {
                assert_eq!(found.get(dir), Some(&is), "{into:?}: {dir}");
            }
            let asked = std::fs::read_to_string(&asked).unwrap();
            for walk in [" status ", " for-each-ref "] {
                assert_eq!(asked.contains(walk), gone_through, "{into:?}: {walk}");
            }
        }
        // One not as it was seeded is never left so: all of it is sent.
        for dir in ["cut", "moved", "worktree", "elsewhere", "unmarked"] {
            let (hit, _, took) = s.started(&required(URL, dir, None), SeedInto::RepoBase).await;
            assert_eq!((hit, took), (false, [1, 1, 0]), "{dir}");
            s.current(dir);
        }
    }

    /// A look killed part way (out of memory, as it may be) says nothing of
    /// its own checkout, and costs the others, and the workspace, nothing.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_look_that_is_killed_keeps_nothing_else_from_being_said() {
        let s = Seeding::new("seed-look-killed");
        s.seed(&["a", "b", "c"].map(|dir| required(URL, dir, None))).await.unwrap();
        // Every shell above it that runs the script, but the first.
        s.tool(
            "git",
            r#"#!/bin/sh
case "$*" in *"/b rev-parse "*)
  p=$PPID; top=""; kids=""
  while [ "$p" -gt 1 ]; do
    case "$(tr '\0' ' ' < "/proc/$p/cmdline")" in "sh -c set -eu"*) kids="$kids $top"; top="$p" ;; esac
    p="$(sed -n 's/^PPid:[^0-9]*//p' "/proc/$p/status")"
  done
  kill -s KILL $kids; exit 1 ;;
esac
PATH="${PATH#*:}" exec git "$@"
"#,
        );
        let at = s.workspace().display().to_string();
        let mut command = vec!["sh", "-c", PREPARE, "pill", &at, "20"];
        command.extend(["a", "b", "c"].iter().flat_map(|dir| [*dir, URL, "", ""]));
        let (code, out, err) = s.sandboxes.exec_in(&s.provider, "sb-1", &command, None, Duration::from_secs(30)).await.unwrap();
        assert_eq!(code, Some(0), "{out}{err}");
        let times = SeedTimes::default();
        let guest = Guest::said(&out, &times, SeedInto::Thread).unwrap();
        assert_eq!(guest.at, std::fs::canonicalize(s.workspace()).unwrap().display().to_string());
        let mut found: Vec<&String> = guest.found.iter().filter(|(_, is)| matches!(is, Found::Clean(_))).map(|(dir, _)| dir).collect();
        found.sort();
        assert!(found == ["a", "c"] && guest.found.len() == 2, "{out}");
    }

    /// A sandbox's `git` that kills the look at `b`, as above, once: noted as
    /// `killed` in its home.
    #[cfg(target_os = "linux")]
    const KILLED_ONCE: &str = r#"#!/bin/sh
case "$*" in *"/b rev-parse "*) if mkdir "$HOME/killed" 2>/dev/null; then
  p=$PPID; top=""; kids=""
  while [ "$p" -gt 1 ]; do
    case "$(tr '\0' ' ' < "/proc/$p/cmdline")" in "sh -c set -eu"*) kids="$kids $top"; top="$p" ;; esac
    p="$(sed -n 's/^PPid:[^0-9]*//p' "/proc/$p/status")"
  done
  kill -s KILL $kids; exit 1
fi ;; esac
PATH="${PATH#*:}" exec git "$@"
"#;

    /// In a sandbox from a base with its project's repositories, one whose
    /// look was killed is no one's own, and is replaced: never taken for made
    /// already, at the base's commit and with no one's identity.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_from_a_base_whose_look_is_killed_is_replaced() {
        let s = Seeding::new("seed-base-look-killed");
        let seeds = ["a", "b", "c"].map(|dir| required(URL, dir, None));
        s.seed(&seeds).await.unwrap();
        s.forge.commit("two\n");
        s.tool("git", KILLED_ONCE);
        let seeds = seeds.map(|seed| Seed { identity: Some(GitIdentity { name: "ada".into(), email: "ada@example.com".into() }), ..seed });
        let (hit, whole, [_, checkout, _]) = s.started_with(&seeds, SeedInto::RepoBase).await;
        assert!(s.here.join("boxes/sb-1/home/killed").exists(), "the premise");
        assert_eq!((hit, whole, checkout), (true, true, 1), "the others brought forward");
        for dir in ["a", "b", "c"] {
            s.current(dir);
            assert_eq!(ok(git(&s.workspace().join(dir), &["config", "--local", "--get", "user.email"])), "ada@example.com", "{dir}");
        }
    }

    /// Nor is one the thread does not need, refused by its forge since, left
    /// there: its look killed, nothing said it was there, and it is taken out
    /// all the same.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_from_a_base_whose_look_is_killed_and_is_refused_is_taken_out() {
        let s = Seeding::new("seed-base-look-killed-refused");
        let seeds = ["a", "b", "c"].map(|dir| required(URL, dir, None));
        s.seed(&seeds).await.unwrap();
        s.forge.commit("two\n");
        s.tool("git", KILLED_ONCE);
        let [a, _, c] = seeds;
        let refused = Seed { url: "file:///nowhere/b.git".into(), dir: "b".into(), ..seed_of(None) };
        assert!(s.workspace().join("b/.git").is_dir(), "the premise");
        let (_, whole, _) = s.started_with(&[a, refused], SeedInto::RepoBase).await;
        assert!(s.here.join("boxes/sb-1/home/killed").exists(), "the premise");
        assert!(!whole, "nothing of it sent");
        assert!(!s.workspace().join("b").exists(), "the base's is not left");
        s.current("a");

        // In a thread's own sandbox, one not said to be there is no one's to
        // take out.
        std::fs::remove_dir(s.here.join("boxes/sb-1/home/killed")).unwrap();
        let mine = s.workspace().join("b");
        ok(git(&s.forge.root, &["clone", "-q", s.forge.src.to_str().unwrap(), mine.to_str().unwrap()]));
        let refused = Seed { url: "file:///nowhere/b.git".into(), dir: "b".into(), ..seed_of(None) };
        s.started_with(&[c, refused], SeedInto::Thread).await;
        assert!(s.here.join("boxes/sb-1/home/killed").exists(), "the premise");
        assert!(mine.join(".git").is_dir(), "left as it is");
    }

    /// However many a workspace came with, no more than a few are looked at
    /// at once, and each is told of.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn many_checkouts_are_looked_at_a_few_at_once() {
        let s = Seeding::new("seed-looks-at-once");
        s.seed(&[required(URL, "r0", None)]).await.unwrap();
        let dirs: Vec<String> = (0..20).map(|n| format!("r{n}")).collect();
        for dir in &dirs[1..] {
            assert!(std::process::Command::new("cp").arg("-R").arg(s.workspace().join("r0")).arg(s.workspace().join(dir)).status().unwrap().success());
        }
        // How many go on as each begins, noted.
        s.tool("git", "#!/bin/sh\ncase \"$*\" in *\"status --porcelain\"*) mkdir -p \"$HOME/now\"; : > \"$HOME/now/$$\"; ls \"$HOME/now\" | wc -l >> \"$HOME/most\"; sleep 0.3; rm -f \"$HOME/now/$$\" ;; esac\nPATH=\"${PATH#*:}\" exec git \"$@\"\n");
        let at = s.workspace().display().to_string();
        let mut command = vec!["sh", "-c", PREPARE, "pill", &at, "40"];
        command.extend(dirs.iter().flat_map(|dir| [dir.as_str(), URL, "", ""]));
        let (code, out, err) = s.sandboxes.exec_in(&s.provider, "sb-1", &command, None, Duration::from_secs(60)).await.unwrap();
        assert_eq!(code, Some(0), "{out}{err}");
        let times = SeedTimes::default();
        let guest = Guest::said(&out, &times, SeedInto::Thread).unwrap();
        assert!(dirs.iter().all(|dir| matches!(guest.found.get(dir), Some(Found::Clean(_)))), "{out}");
        let most: Vec<usize> = std::fs::read_to_string(s.here.join("boxes/sb-1/home/most")).unwrap().lines().map(|n| n.trim().parse().unwrap()).collect();
        assert_eq!(most.len(), dirs.len());
        assert!((2..=8).contains(most.iter().max().unwrap()), "{most:?}");
    }

    /// An update of several that is stopped leaves none of them running on by
    /// itself, nor anything they started, nor what it was sent; and says it
    /// was cut off.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_update_of_several_that_is_stopped_ends_all_it_started() {
        let root = scratch("update-all-stopped");
        let (home, w) = (root.join("home"), root.join("w"));
        let seed = home.join(".pill/seed");
        for dir in [&seed, &w, &root.join("sent")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(root.join("sent/0"), "what changed").unwrap();
        // For each, its own process and one it started, which would outlive it.
        const NEVER_ENDS: &str = "sleep 300 & echo \"$$ $!\" > \"$1/$2.new\"; mv \"$1/$2.new\" \"$1/$2\"; wait";
        let ids = |dir: &str| std::fs::read_to_string(w.join(dir)).unwrap_or_default().split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        // One ended is gone, or waits for its parent to read how.
        let runs = |id: &String| std::fs::read_to_string(format!("/proc/{id}/stat")).is_ok_and(|stat| !stat.rsplit(')').next().unwrap().trim_start().starts_with(['Z', 'X']));
        for (signal, code) in [("HUP", 129), ("INT", 130), ("TERM", 143)] {
            assert!(std::process::Command::new("tar").arg("-cf").arg(seed.join("all.tar")).arg("-C").arg(root.join("sent")).arg(".").status().unwrap().success());
            let mut command = std::process::Command::new("sh");
            command.args(["-c", UPDATE_ALL, "pill", w.to_str().unwrap(), "all.tar", NEVER_ENDS]);
            for dir in ["a", "b", "c"] {
                let _ = std::fs::remove_file(w.join(dir));
                command.args([dir, "base", "head", "main", "", "", "0"]);
            }
            heeds_signals(&mut command);
            let mut all = command.env("HOME", &home).env_remove("PILL_SANDBOX_HOME").stdout(std::process::Stdio::null()).spawn().unwrap();
            let until = std::time::Instant::now() + Duration::from_secs(20);
            while ["a", "b", "c"].iter().any(|dir| ids(dir).len() != 2) {
                assert!(std::time::Instant::now() < until, "{signal}: all begun");
                std::thread::sleep(Duration::from_millis(20));
            }
            let started: Vec<String> = ["a", "b", "c"].iter().flat_map(|dir| ids(dir)).collect();
            assert!(started.iter().all(runs), "{signal}: the premise");
            assert!(std::process::Command::new("kill").args(["-s", signal, &all.id().to_string()]).status().unwrap().success());
            assert_eq!(all.wait().unwrap().code(), Some(code), "{signal}");
            let until = std::time::Instant::now() + Duration::from_secs(5);
            while started.iter().any(runs) {
                assert!(std::time::Instant::now() < until, "{signal}: {started:?}");
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(files_in(&seed).is_empty(), "{signal}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Checkouts anyone may have worked in are gone through side by side: a
    /// slow disk costs one's time, not all of theirs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn checkouts_are_looked_at_side_by_side() {
        let s = Seeding::new("seed-side-by-side");
        let seeds = ["a", "b", "c", "d", "e", "f"].map(|dir| required(URL, dir, None));
        s.seed(&seeds).await.unwrap();
        s.tool("git", &slow_status(3));
        let began = std::time::Instant::now();
        assert_eq!(s.started_with(&seeds, SeedInto::Thread).await, (true, false, [0, 0, 0]));
        assert!(began.elapsed() < Duration::from_secs(14), "{:?}", began.elapsed());
        let began = std::time::Instant::now();
        assert_eq!(s.started_with(&seeds, SeedInto::RepoBase).await, (true, false, [0, 0, 0]));
        assert!(began.elapsed() < Duration::from_secs(3), "none gone through: {:?}", began.elapsed());
    }

    /// What a sandbox says it has is read as it is said, and nothing else.
    #[test]
    fn what_a_sandbox_came_with_is_read_from_its_prepare() {
        let times = SeedTimes::default();
        let oid = "0123456789abcdef0123456789abcdef01234567";
        let said = format!("motd\npill-zstd\npill-have {oid} 1 site\npill-have {oid} 0 a b\npill-have {oid} 2 api\npill-have --upload-pack=x 1 evil\npill-have {oid}\npill-kept {oid} mine\npill-kept - new\npill-unsure {oid} c d\npill-unsure - .\npill-other {oid} x\n/workspace\n");
        let guest = Guest::said(&said, &times, SeedInto::Thread).unwrap();
        assert_eq!((guest.at.as_str(), guest.zstd), ("/workspace", true));
        let mut found: Vec<_> = guest.found.into_iter().collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        let at = Some(oid.to_owned());
        let want = [
            (".", Found::Unsure(None)),
            ("a b", Found::Clean(Have { oid: oid.into(), named: false, mailed: false })),
            ("api", Found::Clean(Have { oid: oid.into(), named: true, mailed: true })),
            ("c d", Found::Unsure(at.clone())),
            ("mine", Found::Own(at)),
            ("new", Found::Own(None)),
            ("site", Found::Clean(Have { oid: oid.into(), named: true, mailed: false })),
        ];
        assert_eq!(found, want.map(|(dir, is)| (dir.to_owned(), is)));
        let guest = Guest::said("/w\n", &times, SeedInto::Thread).unwrap();
        assert!(!guest.zstd && guest.found.is_empty());
        assert!(Guest::said("pill-zstd\n", &times, SeedInto::Thread).is_none(), "no workspace");
    }

    /// A clone is compressed to send only where that makes it a good deal
    /// smaller, which one of Git's packs is not; and is whole once unpacked.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_clone_is_sent_compressed_only_where_that_is_worth_it() {
        let root = scratch("compressed");
        let limits = SeedLimits { work: Some(root.join("seeding")), ..SeedLimits::default() };
        let long = Duration::from_secs(60);
        let cloned = |bytes: &[u8]| {
            let cloned = Cloned::new(&limits, None).unwrap();
            std::fs::write(&cloned.packed, bytes).unwrap();
            cloned
        };
        let text = "the same words over and over\n".repeat(200_000).into_bytes();
        assert!(compressed(&cloned(&noise(PIECE * 2)), true, long).await.is_none(), "as Git's packs are");
        assert!(compressed(&cloned(&text[..PIECE]), true, long).await.is_none(), "one piece either way");

        let one = cloned(&text);
        let (small, ending) = compressed(&one, false, long).await.unwrap();
        assert_eq!(ending, ".tgz");
        let mut whole = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(std::fs::File::open(&small).unwrap()), &mut whole).unwrap();
        assert!(whole == text && std::fs::metadata(&small).unwrap().len() < text.len() as u64 / 10);

        // By zstd where both have it; this hub may not.
        let hub_has = std::process::Command::new("zstd").arg("--version").output().is_ok_and(|out| out.status.success());
        let (small, ending) = compressed(&one, true, long).await.unwrap();
        assert_eq!(ending, if hub_has { ".tar.zst" } else { ".tgz" });
        if hub_has {
            assert!(std::process::Command::new("zstd").arg("-dcq").arg(&small).output().unwrap().stdout == text);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A clone worth it is sent compressed and checked out whole, in fewer
    /// pieces; where the sandbox cannot unpack that, it is sent again as it
    /// is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_compressed_clone_the_sandbox_cannot_unpack_is_sent_as_it_is() {
        // As the sandbox's `tar` and `CHECKOUT` ask of them.
        const BROKEN: &str = "#!/bin/sh\ncat > /dev/null\nexit 1\n";
        for broken in [false, true] {
            let s = Seeding::new("seed-compressed");
            // Its pack holds its files as they are.
            ok(git(&s.forge.src, &["config", "core.compression", "0"]));
            ok(git(&s.forge.src, &["config", "pack.compression", "0"]));
            let words: String = (0..400_000).map(|n| format!("line {n}\n")).collect();
            std::fs::write(s.forge.src.join("words"), &words).unwrap();
            ok(git(&s.forge.src, &["add", "words"]));
            s.forge.commit("words\n");
            if broken {
                s.tool("gzip", BROKEN);
                s.tool("zstd", BROKEN);
            }
            let (_, [receive, checkout, _]) = s.again(&required(URL, ".", None)).await;
            s.current(".");
            assert!(std::fs::read_to_string(s.workspace().join("words")).unwrap() == words);
            let plain = std::fs::metadata(s.forge.entry(&seed_of(None)).tar()).unwrap().len().div_ceil(PIECE as u64) as usize;
            assert!(plain >= 3, "{plain}");
            if broken {
                assert!(checkout == 2 && receive > plain, "{checkout} {receive}");
            } else {
                assert!(checkout == 1 && receive < plain, "{checkout} {receive}");
            }
        }
    }

    /// A clone packed by zstd is checked out, whole or in pieces, by a
    /// sandbox that has it (a stand-in here, over gzip).
    #[test]
    fn a_clone_packed_by_zstd_is_checked_out() {
        let root = scratch("zstd");
        let (src, home, tools) = (root.join("src"), root.join("home"), root.join("tools"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&tools).unwrap();
        ok(git(&src, &["init", "-q"]));
        std::fs::write(src.join("blob"), noise(40_000)).unwrap();
        ok(git(&src, &["add", "blob"]));
        ok(git(&src, &["commit", "-q", "-m", "first"]));
        exec_ready_script(&tools.join("zstd"), "#!/bin/sh\n[ \"$1\" = -dcq ] || exit 9\nif [ \"$2\" = - ]; then exec gzip -dc; fi\nexec gzip -dc < \"$2\"\n");
        let seed = home.join(".pill").join("seed");
        for (name, pieces) in [("a.tar.zst", false), ("b.tar.zst", true)] {
            packed(&root, &src, &home, "one.tgz");
            let bytes = std::fs::read(seed.join("one.tgz")).unwrap();
            std::fs::remove_file(seed.join("one.tgz")).unwrap();
            std::fs::remove_dir_all(root.join("one.tgz.git")).unwrap();
            if pieces {
                for (n, piece) in bytes.chunks(4_000).enumerate() {
                    std::fs::write(seed.join(format!("{name}.p{n:06}")), piece).unwrap();
                }
            } else {
                std::fs::write(seed.join(name), &bytes).unwrap();
            }
            let w = root.join(format!("w-{name}"));
            std::fs::create_dir_all(&w).unwrap();
            let path = format!("{}:{}", tools.display(), std::env::var("PATH").unwrap());
            let ran = std::process::Command::new("sh").args(["-c", CHECKOUT, "pill", w.to_str().unwrap(), ".", URL, name]).env("HOME", &home).env("PATH", path).env_remove("PILL_SANDBOX_HOME").output().unwrap();
            assert!(ran.status.success(), "{name}: {}", String::from_utf8_lossy(&ran.stderr));
            assert_eq!(std::fs::read(w.join("blob")).unwrap(), noise(40_000), "{name}");
            assert!(files_in(&seed).is_empty(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A required repository and another go at once; the required one
    /// failing ends the seeding at once, whatever the other still does, and
    /// is what is said though the other failed before it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn repositories_go_at_once_and_a_required_one_failing_lets_the_others_go() {
        let other = |url: &str| Seed { url: url.into(), dir: "other".into(), ..seed_of(None) };
        // The other on its way far longer than the seeding takes to end.
        let s = Seeding::new("seed-at-once");
        std::fs::write(s.here.join("receive.slow"), ".tar").unwrap();
        std::fs::write(s.here.join("receive.slow.for"), "50").unwrap();
        let seeds = [required("file:///nowhere/site.git", "site", None), other(URL)];
        let fail = tokio::time::timeout(Duration::from_secs(40), s.seed(&seeds)).await.expect("the other is not waited for").unwrap_err();
        assert!(fail.why.starts_with("file:///nowhere/site.git could not be seeded: "), "{}", fail.why);

        // The other, small, failing on its way first.
        let s = Seeding::new("seed-said-first");
        let small = s.forge.root.join("other.git");
        ok(git(&s.forge.root, &["clone", "-q", "--bare", s.forge.src.to_str().unwrap(), small.to_str().unwrap()]));
        s.large();
        std::fs::write(s.here.join("receive.bad"), "repo-1-*\n").unwrap();
        s.fail("checkout", 99);
        let fail = s.seed(&[required(URL, "site", None), other(&format!("file://{}", small.display()))]).await.unwrap_err();
        assert!(fail.why.starts_with(&format!("{URL} could not be seeded: ")), "the required one's: {}", fail.why);
    }

    /// Time two were at once is counted once, and time neither was, not.
    #[test]
    fn a_step_several_did_at_once_took_the_time_any_did() {
        let phase = Phase::default();
        assert_eq!(phase.ms(), 0);
        let from = std::time::Instant::now();
        let at = |ms: u64| from + Duration::from_millis(ms);
        phase.0.lock().unwrap().extend([(at(500), at(600)), (at(0), at(100)), (at(50), at(150)), (at(60), at(70))]);
        assert_eq!(phase.ms(), 250);
        drop(phase.begin());
        assert_eq!(phase.0.lock().unwrap().len(), 5, "noted as it ends");
    }

    /// A sandbox's `git` whose look for changes takes `secs` seconds.
    fn slow_status(secs: u32) -> String {
        format!("#!/bin/sh\ncase \"$*\" in *\"status --porcelain\"*) sleep {secs} ;; esac\nPATH=\"${{PATH#*:}}\" exec git \"$@\"\n")
    }

    /// A checkout there was no time to tell of beside the others is looked
    /// at again: brought forward where it has nothing of anyone's own, left
    /// as it is (and nothing sent) where it does. Where that cannot be told
    /// either, all of it takes its place: never left at the old commit
    /// unsaid, though Git's look never ends.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_checkout_a_slow_disk_tells_nothing_of_is_never_left_at_an_old_commit() {
        let secs = Duration::from_secs;
        for (what, slow, looks, sent) in [("told the second time", 3, [secs(1), secs(30)], (true, [1, 0, 1])), ("never told", 60, [secs(1), secs(1)], (false, [1, 1, 0]))] {
            for dir in [".", "site"] {
                let s = Seeding::new("seed-slow-look");
                let seed = required(URL, dir, None);
                s.again(&seed).await;
                s.forge.commit("two\n");
                s.tool("git", &slow_status(slow));
                s.looks.set(looks);
                let began = std::time::Instant::now();
                assert_eq!(s.again(&seed).await, sent, "{what}: {dir}");
                assert!(began.elapsed() < secs(40), "{what}: {:?}", began.elapsed());
                s.current(dir);
            }
        }

        let s = Seeding::new("seed-slow-look-own");
        let seed = required(URL, "site", None);
        s.again(&seed).await;
        let head = s.forge.head();
        s.forge.commit("two\n");
        std::fs::write(s.workspace().join("site").join("README.md"), "mine\n").unwrap();
        s.tool("git", &slow_status(3));
        s.looks.set([secs(1), secs(30)]);
        assert_eq!(s.again(&seed).await, (false, [0, 0, 0]), "told to be someone's own the second time");
        assert_eq!(std::fs::read_to_string(s.workspace().join("site").join("README.md")).unwrap(), "mine\n");
        assert_eq!(ok(git(&s.workspace().join("site"), &["rev-parse", "HEAD"])), head);
    }

    /// Every checkout a sandbox came with is looked at within one time for
    /// all: however many are slow, its workspace is still said, and each it
    /// had no time for is said to be so, with its commit.
    #[test]
    fn looking_at_many_slow_checkouts_never_keeps_the_workspace_from_being_said() {
        let root = scratch("slow-looks");
        let (src, home, w, tools) = (root.join("src"), root.join("home"), root.join("w"), root.join("tools"));
        for dir in [&src, &w, &tools] {
            std::fs::create_dir_all(dir).unwrap();
        }
        ok(git(&src, &["init", "-q"]));
        ok(git(&src, &["commit", "-q", "--allow-empty", "-m", "first"]));
        let dirs = ["a", "b", "c", "d", "e"];
        for dir in dirs {
            packed(&root, &src, &home, &format!("{dir}.tar"));
            let ran = checkout(&home, &w, dir, &format!("{dir}.tar"));
            assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        }
        exec_ready_script(&tools.join("git"), &slow_status(60));
        let mut args = vec!["-c", PREPARE, "pill", w.to_str().unwrap(), "2"];
        args.extend(dirs.iter().flat_map(|dir| [*dir, URL, "", ""]));
        let path = format!("{}:{}", tools.display(), std::env::var("PATH").unwrap());
        let began = std::time::Instant::now();
        let ran = std::process::Command::new("sh").args(&args).env("HOME", &home).env("PATH", path).env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
        let times = SeedTimes::default();
        let guest = Guest::said(&String::from_utf8_lossy(&ran.stdout), &times, SeedInto::Thread).unwrap();
        assert_eq!(guest.at, std::fs::canonicalize(&w).unwrap().display().to_string());
        let head = ok(git(&src, &["rev-parse", "HEAD"]));
        for dir in dirs {
            assert_eq!(guest.found.get(dir), Some(&Found::Unsure(Some(head.clone()))), "{dir}");
        }
        // The looks end well before the calls they are made in are stopped.
        assert!(LOOKS[0] + Duration::from_secs(20) <= PREPARE_WITHIN && LOOKS[1] + Duration::from_secs(20) <= LOOK_WITHIN);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An update killed part way, or still running once its call was given
    /// up on, is taken over by the whole clone at its first try: what ran on
    /// is ended first, with the Git it started, and changes nothing after.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_update_killed_or_still_running_is_taken_over_by_the_whole_clone() {
        for dir in [".", "site"] {
            let s = Seeding::new("seed-update-killed");
            let seed = required(URL, dir, None);
            s.again(&seed).await;
            s.forge.commit("two\n");
            s.cut(&[], None);
            std::fs::write(s.here.join("update.cut"), "KILL\n").unwrap();
            assert_eq!(s.again(&seed).await, (false, [2, 1, 1]), "{dir}: the clone sent once");
            s.current(dir);
            assert_eq!(s.again(&seed).await, (true, [0, 0, 0]), "{dir}");
        }

        #[cfg(target_os = "linux")]
        {
            let s = Seeding::new("seed-update-lost");
            let seed = required(URL, "site", None);
            s.again(&seed).await;
            s.forge.commit("two\n");
            let at = s.here.join("update.lost.at");
            s.tool("git", &format!("#!/bin/sh\ncase \"$*\" in *\" fetch \"*) echo \"$PPID $$\" > '{0}.now'; mv '{0}.now' '{0}'; sleep 3 ;; esac\nPATH=\"${{PATH#*:}}\" exec git \"$@\"\n", at.display()));
            std::fs::write(s.here.join("update.lost"), RAN_PAST).unwrap();
            assert_eq!(s.again(&seed).await, (false, [2, 1, 1]), "the clone sent once");
            s.current("site");
            let pids = std::fs::read_to_string(&at).unwrap();
            for pid in pids.split_whitespace() {
                // Gone, or dead and not reaped yet.
                let state = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
                assert!(state.is_empty() || state.contains("State:\tZ"), "{pid} runs on: {state}");
            }
            tokio::time::sleep(Duration::from_secs(4)).await;
            s.current("site");
        }
    }

    /// An update that took all the seeding had left is the sandbox's failure,
    /// for the next provider to be tried: all of it is not packed after, which
    /// would fail for want of time as the hub's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_update_that_took_the_rest_of_the_time_is_the_sandboxs_failure() {
        let s = Seeding::new("seed-update-took-all");
        let seed = required(URL, "site", None);
        s.again(&seed).await;
        s.forge.commit("two\n");
        std::fs::write(s.here.join("update.lost"), RAN_PAST).unwrap();
        let (total, times) = (Duration::from_secs(8), SeedTimes::default());
        let limits = SeedLimits { total, ..s.forge.limits.clone() };
        let at = s.workspace().display().to_string();
        let late = async {
            tokio::time::sleep(total + Duration::from_millis(500)).await;
            std::fs::write(s.here.join("update.lost.at"), "").unwrap();
        };
        let (fail, ()) = tokio::join!(seed_with(&s.sandboxes, &s.provider, "sb-1", &at, std::slice::from_ref(&seed), &[], &limits, SendRetry::PROD, &times, SeedInto::Thread), late);
        let fail = fail.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox, "{fail:?}");
        assert!(fail.why.ends_with(SEEDING_TIMED_OUT), "{}", fail.why);
        assert_eq!(s.execs("update"), 1);
        assert!(times.pack.0.lock().unwrap().is_empty(), "nothing packed");
    }

    /// Where the whole clone then finds what a cut update left in its way,
    /// the seeding says the cut, which may pass, not what was in the way.
    #[tokio::test]
    async fn an_update_cut_off_is_what_is_said_where_the_whole_clone_fails_on_what_it_left() {
        let s = Seeding::new("seed-update-cut-said");
        let seed = required(URL, "site", None);
        s.again(&seed).await;
        s.forge.commit("two\n");
        s.cut(&[], None);
        std::fs::write(s.here.join("update.cut"), "KILL\n").unwrap();
        s.complain("checkout", 99, 1, STILL_MADE);
        let fail = s.seed(std::slice::from_ref(&seed)).await.unwrap_err();
        assert_eq!(fail.kind, SeedFailKind::Sandbox);
        assert!(fail.why.contains("its update failed") && !fail.why.contains(STILL_MADE), "{}", fail.why);
        assert!(crate::runner::sandbox_says_transient(&fail.why.to_lowercase()), "{}", fail.why);
    }

    /// A mark says who made it: one whose maker is gone is taken over in
    /// place of a checkout known, though its number is another process's
    /// now, which is left alone; one of a checkout that runs, or that names
    /// none, is not.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_mark_is_taken_over_only_from_a_maker_that_is_gone() {
        let root = scratch("marks");
        let (src, home, w) = (root.join("src"), root.join("home"), root.join("w"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&w).unwrap();
        ok(git(&src, &["init", "-q"]));
        ok(git(&src, &["commit", "-q", "--allow-empty", "-m", "first"]));
        packed(&root, &src, &home, "first.tar");
        assert!(checkout(&home, &w, ".", "first.tar").status.success());
        let mut other = std::process::Command::new("sh").args(["-c", "read -r _", "pill", "its.tar"]).stdin(std::process::Stdio::piped()).spawn().unwrap();
        let pid = other.id();
        for (n, (mark, taken)) in [(format!("update:{pid}:repo.bundle"), true), (format!("checkout:{pid}:repo.tar"), true), (format!("checkout:{pid}:its.tar"), false), (String::new(), false), ("update:x:repo.bundle".into(), true)].into_iter().enumerate() {
            let name = format!("n{n}.tar");
            packed(&root, &src, &home, &name);
            std::fs::write(w.join(".git").join(".pill-seeding"), &mark).unwrap();
            let ran = checkout_as(&home, &w, &name, &["", "", "1"], Path::new("/dev/null"));
            assert_eq!(ran.status.success(), taken, "{mark}: {}", String::from_utf8_lossy(&ran.stderr));
            assert_eq!(String::from_utf8_lossy(&ran.stderr).contains(STILL_MADE), !taken, "{mark}");
            assert!(other.try_wait().unwrap().is_none(), "{mark}: another's process is left alone");
        }
        let _ = other.kill();
        let _ = other.wait();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Compressing gives way to its time: none left, and it is not begun;
    /// run out, or no one waiting any more, and it stops, with nothing half
    /// made left.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn compressing_a_clone_never_outlasts_its_time() {
        let root = scratch("compress-time");
        let limits = SeedLimits { work: Some(root.join("seeding")), ..SeedLimits::default() };
        let cloned = Cloned::new(&limits, None).unwrap();
        std::fs::write(&cloned.packed, "the same words over and over\n".repeat(400_000)).unwrap();
        let left = || files_in(&cloned.dir);
        for zstd in [false, true] {
            assert!(compressed(&cloned, zstd, Duration::ZERO).await.is_none());
            assert_eq!(left(), std::slice::from_ref(&cloned.packed), "{zstd}");
        }
        let to = cloned.dir.join("sent");
        let past = std::time::Instant::now() - Duration::from_millis(1);
        for zstd in [false, true] {
            assert_eq!(compress(&cloned.packed, &to, zstd, past).await, None, "{zstd}");
        }
        // Stopped part way.
        let pieces = std::cell::Cell::new(3);
        assert!(!gzip(&cloned.packed, &to, || pieces.replace(pieces.get() - 1) > 0).unwrap());
        assert_eq!(pieces.get(), -1, "asked at each piece");
        assert!(!to.exists(), "nothing half made is left");
        assert!(gzip(&cloned.packed, &to, || true).unwrap() && to.exists());
        assert!(gzip(&cloned.dir.join("none"), &to, || true).is_err() && !to.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A checkout's mark that cannot be read, or is empty (its write was
    /// cut), says it cannot be told of; the workspace is said all the same,
    /// and all of the repository takes its place.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_checkout_whose_mark_is_empty_or_unreadable_is_unsure_and_replaced() {
        let s = Seeding::new("seed-mark-empty");
        let seed = required(URL, "site", None);
        s.again(&seed).await;
        let mark = s.workspace().join("site").join(".git").join("pill-seeded");
        // As the sandbox's `cat` finds one it may not read (root reads all).
        s.tool("cat", "#!/bin/sh\nif [ -e \"$HOME/unread\" ]; then case \"$1\" in *pill-seeded) echo 'Permission denied' >&2; exit 1 ;; esac; fi\nPATH=\"${PATH#*:}\" exec cat \"$@\"\n");
        let unread = s.here.join("boxes").join("sb-1").join("home").join("unread");
        for empty in [true, false] {
            s.forge.commit(if empty { "two\n" } else { "three\n" });
            if empty {
                std::fs::write(&mark, "").unwrap();
            } else {
                std::fs::write(&unread, "").unwrap();
            }
            let times = SeedTimes::default();
            let (_, out, _) = s.sandboxes.exec_in(&s.provider, "sb-1", &["sh", "-c", PREPARE, "pill", &s.workspace().display().to_string(), "20", "site", URL, "", ""], None, Duration::from_secs(30)).await.unwrap();
            assert!(matches!(Guest::said(&out, &times, SeedInto::Thread).expect("its workspace").found.get("site"), Some(Found::Unsure(Some(_)))), "{out}");
            assert_eq!(s.again(&seed).await, (false, [1, 1, 0]), "empty: {empty}");
            let _ = std::fs::remove_file(&unread);
            s.current("site");
        }
    }

    /// Whether a process runs is never said of no process, of nothing sent,
    /// or of one whose command line cannot be read; nor does asking end the
    /// script.
    #[cfg(target_os = "linux")]
    #[test]
    fn no_process_is_taken_for_a_marks_maker_where_it_cannot_be_told() {
        let from = CHECKOUT.find("runs() {").unwrap();
        let runs = &CHECKOUT[from..from + CHECKOUT[from..].find("\n}\n").unwrap() + 3];
        let me = std::process::id().to_string();
        let own = std::env::args().next().unwrap();
        for shell in ["sh", "dash", "bash"] {
            let ask = |pid: &str, sent: &str| std::process::Command::new(shell).args(["-c", &format!("set -eu\n{runs}if runs \"$1\" \"$2\"; then echo yes; else echo no; fi"), "pill", pid, sent]).output();
            if ask("0", "x").is_err() {
                assert_ne!(shell, "sh");
                continue;
            }
            for (pid, sent, says) in [(me.as_str(), own.as_str(), "yes"), (&me, "", "no"), (&me, "not-its-own.tar", "no"), ("0", &own, "no"), ("0", "", "no"), ("", &own, "no"), ("x", &own, "no"), ("999999999", &own, "no"), ("99999999999999999999999", &own, "no")] {
                let ran = ask(pid, sent).unwrap();
                assert_eq!((ran.status.code(), String::from_utf8_lossy(&ran.stdout).trim()), (Some(0), says), "{shell}: {pid:?} {sent:?}: {}", String::from_utf8_lossy(&ran.stderr));
            }
        }
    }

    /// A checkout killed at any point as it takes the place of the one there
    /// never leaves a `.git` without its mark, but one that is whole: the
    /// next is told so, and makes it whole with nothing left aside.
    #[test]
    fn a_checkout_killed_as_it_replaces_one_never_leaves_it_unmarked() {
        let root = scratch("replace-cut");
        let (src, cut) = (root.join("src"), root.join("cut"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&cut).unwrap();
        ok(git(&src, &["init", "-q"]));
        std::fs::write(src.join("README.md"), "hello\n").unwrap();
        ok(git(&src, &["add", "README.md"]));
        ok(git(&src, &["commit", "-q", "-m", "first"]));
        // Its `n`th call to any of these is killed, with the script, before
        // or after it did what it was to.
        for tool in ["mv", "mkdir", "rm"] {
            exec_ready_script(
                &cut.join(tool),
                &format!("#!/bin/sh\nn=$(($(cat \"$CUT_N\") - 1)); echo \"$n\" > \"$CUT_N\"\nif [ \"$n\" = 0 ] && [ \"$CUT_WHEN\" = before ]; then kill -s KILL \"$PPID\"; exit 0; fi\nPATH=\"$CUT_PATH\" {tool} \"$@\" || exit\nif [ \"$n\" = 0 ]; then kill -s KILL \"$PPID\"; fi\n"),
            );
        }
        let real = std::env::var("PATH").unwrap();
        let mut killed = 0;
        for dir in [".", "site"] {
            for when in ["before", "after"] {
                for nth in 1..12 {
                    let case = format!("{}-{when}-{nth}", if dir == "." { "root" } else { dir });
                    let (home, w, count) = (root.join(format!("{case}-home")), root.join(format!("{case}-w")), root.join(format!("{case}-n")));
                    std::fs::create_dir_all(&w).unwrap();
                    let run = |name: &str, path: &str| {
                        std::process::Command::new("sh")
                            .args(["-c", CHECKOUT, "pill", w.to_str().unwrap(), dir, URL, name, "", "", "1"])
                            .env("HOME", &home)
                            .env("PATH", path)
                            .env("CUT_PATH", &real)
                            .env("CUT_N", &count)
                            .env("CUT_WHEN", when)
                            .env("GIT_CONFIG_GLOBAL", "/dev/null")
                            .env_remove("PILL_SANDBOX_HOME")
                            .output()
                            .unwrap()
                    };
                    packed(&root, &src, &home, &format!("{case}-0.tar"));
                    assert!(checkout(&home, &w, dir, &format!("{case}-0.tar")).status.success(), "{case}");
                    packed(&root, &src, &home, &format!("{case}-1.tar"));
                    std::fs::write(&count, nth.to_string()).unwrap();
                    let ran = run(&format!("{case}-1.tar"), &format!("{}:{real}", cut.display()));
                    let git_dir = w.join(dir).join(".git");
                    if ran.status.code().is_none() {
                        killed += 1;
                        let whole = std::fs::read_to_string(git_dir.join("pill-seeded")).is_ok_and(|oid| is_oid(oid.trim())) && git(&w.join(dir), &["fsck", "--connectivity-only"]).status.success();
                        assert!(!git_dir.exists() || git_dir.join(".pill-seeding").exists() || whole, "{case}: unmarked, and not whole");
                    }
                    packed(&root, &src, &home, &format!("{case}-2.tar"));
                    let ran = run(&format!("{case}-2.tar"), &real);
                    assert!(ran.status.success(), "{case}: {}", String::from_utf8_lossy(&ran.stderr));
                    ok(git(&w.join(dir), &["fsck"]));
                    assert!(!git_dir.join(".pill-seeding").exists(), "{case}");
                    for at in [w.clone(), w.join(dir)] {
                        let left: Vec<_> = std::fs::read_dir(&at).unwrap().map(|e| e.unwrap().file_name()).filter(|n| n.to_string_lossy().contains(".pill-")).collect();
                        assert!(left.is_empty(), "{case}: {left:?}");
                    }
                }
            }
        }
        assert!(killed >= 16, "{killed}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The staging sandbox of a warm base is given a project's repositories
    /// with no key, no person's identity and nothing received left; a
    /// sandbox started from its disk is sent nothing while its forge has
    /// nothing new, else what changed alone, and is given its own person's
    /// identity then.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_warm_base_is_seeded_with_no_key_nor_person_and_its_sandboxes_sent_only_what_changed() {
        let s = Seeding::new("seed-base");
        let who = Some(GitIdentity { name: "ada".into(), email: "ada@users.noreply.github.com".into() });
        let seeds = [Seed { identity: who.clone(), ..required(URL, "site", Some("ghp_tokenAlpha123")) }, Seed { url: "https://forge.invalid/acme/api.git".into(), dir: "api".into(), identity: who, ..seed_of(None) }];
        let workspace = s.workspace().display().to_string();
        seed_warm_base(&s.sandboxes, &s.provider, "sb-1", &workspace, &seeds, &s.forge.limits).await.unwrap();
        let home = s.here.join("boxes").join("sb-1").join("home");
        assert!(!home.join(".pill").join("seed").exists(), "nothing received is left");
        for seed in &seeds {
            let w = s.workspace().join(&seed.dir);
            for name in ["user.name", "user.email"] {
                assert!(!git(&w, &["config", "--local", "--get", name]).status.success(), "{}: {name}", seed.dir);
            }
            assert_eq!(ok(git(&w, &["config", "--local", "--get-all", "remote.origin.url"])), seed.url);
            assert!(!w.join(".git").join("FETCH_HEAD").exists());
        }
        for file in files_in(&s.workspace()).into_iter().chain(files_in(&home)) {
            let bytes = std::fs::read(&file).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("ghp_tokenAlpha123") && !text.contains("noreply"), "{}", file.display());
        }

        std::fs::create_dir_all(home.join(".pill").join("seed")).unwrap();
        s.forge.calls();
        let threads = seeds[0].clone();
        assert_eq!(s.again(&threads).await, (true, [0, 0, 0]), "nothing sent, and its identity set as it is looked at");
        s.forge.commit("two\n");
        assert_eq!(s.again(&threads).await, (true, [1, 0, 1]));
        assert_eq!(s.forge.calls(), ["ls-remote", "ls-remote", "fetch"], "what changed worked out on the hub");
        s.current("site");
        assert_eq!(ok(git(&s.workspace().join("site"), &["config", "--local", "--get", "user.name"])), "ada");
    }

    /// A base is not sealed with a repository missing or half made, another
    /// remote, or anything of a key's or a person's kept for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_warm_base_that_would_keep_anything_of_anyones_is_never_sealed() {
        type Taint = (&'static str, fn(&Path));
        let taints: [Taint; 10] = [
            ("is not its plain address", |w| drop(ok(git(w, &["remote", "set-url", "origin", "https://octo:ghp_kept@forge.invalid/acme/site.git"])))),
            ("is not its plain address", |w| drop(ok(git(w, &["remote", "set-url", "--add", "origin", "https://elsewhere.invalid/x.git"])))),
            ("of a person's or a key's", |w| drop(ok(git(w, &["remote", "set-url", "--push", "origin", "https://octo:ghp_kept@forge.invalid/acme/site.git"])))),
            ("of a person's or a key's", |w| drop(ok(git(w, &["config", "http.https://forge.invalid/.extraheader", "Authorization: Basic x"])))),
            ("of a person's or a key's", |w| drop(ok(git(w, &["config", "credential.helper", "store"])))),
            ("of a person's or a key's", |w| drop(ok(git(w, &["config", "url.https://k@forge.invalid/.insteadOf", "https://forge.invalid/"])))),
            ("of a person's or a key's", |w| drop(ok(git(w, &["config", "user.signingkey", "ABC"])))),
            ("another remote", |w| drop(ok(git(w, &["config", "remote.backup.url", "https://octo:ghp_kept@forge.invalid/acme/site.git"])))),
            ("is not whole", |w| std::fs::write(w.join(".git").join(".pill-seeding"), "").unwrap()),
            ("is not there", |w| std::fs::remove_dir_all(w).unwrap()),
        ];
        let s = Seeding::new("seed-base-tainted");
        let seeds = [required(URL, "site", None), Seed { url: "https://forge.invalid/acme/api.git".into(), dir: "api".into(), ..seed_of(None) }];
        let at = s.workspace().display().to_string();
        for (n, (says, taint)) in taints.into_iter().enumerate() {
            let _ = std::fs::remove_dir_all(s.workspace());
            s.seed(&seeds[..1]).await.unwrap();
            assert_eq!(seal(&s.sandboxes, &s.provider, "sb-1", &at, &seeds).await, Ok(()), "{n}: another may be missing");
            taint(&s.workspace().join("site"));
            let why = seal(&s.sandboxes, &s.provider, "sb-1", &at, &seeds).await.unwrap_err();
            assert!(why.contains(says) && !why.contains("ghp_kept"), "{n}: {why}");
        }
    }

    /// Another repository its forge refuses now is not left in the sandbox
    /// as its disk came with it: at an old commit, and no more to be read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn another_repository_no_more_to_be_had_is_taken_out_as_it_came() {
        let s = Seeding::new("seed-taken-out");
        let other = Seed { dir: "api".into(), ..seed_of(None) };
        let site = s.forge.root.join("site.git");
        ok(git(&s.forge.root, &["clone", "-q", "--bare", s.forge.src.to_str().unwrap(), site.to_str().unwrap()]));
        let seeds = [required(&format!("file://{}", site.display()), "site", None), other];
        s.seed(&seeds).await.unwrap();
        assert!(s.workspace().join("api").join("README.md").exists());
        s.forge.fail("ls-remote", "403", None);
        let refused = seeds[1].clone();
        s.seed(std::slice::from_ref(&refused)).await.unwrap();
        assert!(!s.workspace().join("api").exists(), "taken out");
        assert!(s.workspace().join("site").join("README.md").exists());

        // Someone's own is never touched.
        s.forge.heal();
        s.seed(std::slice::from_ref(&refused)).await.unwrap();
        std::fs::write(s.workspace().join("api").join("mine"), "mine").unwrap();
        s.forge.fail("ls-remote", "403", None);
        s.seed(std::slice::from_ref(&refused)).await.unwrap();
        assert!(s.workspace().join("api").join("mine").exists());
    }

    /// What says which warm base a project's threads may boot from changes
    /// with its project, its repositories, their folders and what they are
    /// reached with; not with the order they are planned in, nor who commits.
    /// It holds no key.
    #[test]
    fn a_projects_scope_is_its_repositories_and_what_reaches_them() {
        let [a, b] = [1, 2].map(|n| pill_proto::IdGen::new().id::<ProjectId>(n));
        let site = required(URL, "site", Some("ghp_tokenAlpha123"));
        let api = Seed { url: "https://forge.invalid/acme/api.git".into(), dir: "api".into(), ..seed_of(None) };
        let of = |project: &ProjectId, seeds: &[&Seed]| repo_scope(project, &seeds.iter().map(|seed| (*seed).clone()).collect::<Vec<_>>());
        let scope = of(&a, &[&site, &api]).unwrap();
        assert_eq!(of(&a, &[]), None);
        let same = [Seed { required: false, ..site.clone() }, Seed { identity: Some(GitIdentity { name: "ada".into(), email: "a@x".into() }), token_note: Some("a note".into()), no_ai_attribution: true, ..site.clone() }];
        for site in &same {
            assert_eq!(of(&a, &[&Seed { required: true, ..api.clone() }, site]).as_ref(), Some(&scope));
        }
        let cli = |login: &str| Some(GitAccount { id: "gac_01JD0000000000000000000001".parse().unwrap(), ..account(Forge::Github, "forge.invalid", None, login) });
        let others = [
            of(&b, &[&site, &api]),
            of(&a, &[&site]),
            of(&a, &[&site, &Seed { dir: "api2".into(), ..api.clone() }]),
            of(&a, &[&site, &Seed { url: "https://forge.invalid/other/api.git".into(), ..api.clone() }]),
            of(&a, &[&Seed { token: Some("ghp_tokenBravo456".into()), ..site.clone() }, &api]),
            of(&a, &[&Seed { token: None, ..site.clone() }, &api]),
            of(&a, &[&Seed { user: "mallory".into(), ..site.clone() }, &api]),
            of(&a, &[&Seed { token: None, cli_account: cli("octo"), ..site.clone() }, &api]),
            of(&a, &[&Seed { token: None, cli_account: cli("mallory"), ..site.clone() }, &api]),
        ];
        let mut all: Vec<RepoScope> = others.into_iter().map(Option::unwrap).chain([scope]).collect();
        assert!(all.iter().skip(1).all(|s| s.project == all[1].project) && all[0].project != all[1].project);
        let said = format!("{all:?}");
        assert!(!said.contains("ghp_") && !said.contains("forge.invalid") && !said.contains(a.as_str()), "{said}");
        let many = all.len();
        all.sort_by(|x, y| x.all.cmp(&y.all));
        all.dedup_by(|x, y| x.all == y.all);
        assert_eq!(all.len(), many, "each its own");
    }

    /// A repository whose files never read as unchanged once checked out (one
    /// its commit holds with the line ends its attributes say to change) is
    /// sealed in a warm base all the same; a sandbox started from its disk,
    /// each file with another inode and time, is brought to the forge's `HEAD`,
    /// its forge asked, and not left at the base's commit as someone's own. It
    /// is not noted as the base being behind. In any other sandbox it is left.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_checkout_that_reads_as_changed_in_a_warm_base_is_never_left_at_its_old_commit() {
        for dir in [".", "site"] {
            let s = Seeding::new("seed-crlf");
            std::fs::write(s.forge.src.join("words.txt"), "one\r\ntwo\r\n").unwrap();
            ok(git(&s.forge.src, &["add", "words.txt"]));
            s.forge.commit("crlf\n");
            std::fs::write(s.forge.src.join(".gitattributes"), "*.txt text\n").unwrap();
            ok(git(&s.forge.src, &["add", ".gitattributes"]));
            s.forge.commit("attributes\n");
            let seed = required(URL, dir, None);
            let at = s.workspace().display().to_string();
            assert_eq!(seed_warm_base(&s.sandboxes, &s.provider, "sb-1", &at, std::slice::from_ref(&seed), &s.forge.limits).await, Ok(()), "{dir}: as ready as any");
            std::fs::create_dir_all(s.here.join("boxes").join("sb-1").join("home").join(".pill").join("seed")).unwrap();
            let restored = || {
                let copy = s.forge.root.join("copy");
                assert!(std::process::Command::new("cp").arg("-R").arg(s.workspace()).arg(&copy).status().unwrap().success());
                std::fs::remove_dir_all(s.workspace()).unwrap();
                std::fs::rename(&copy, s.workspace()).unwrap();
            };
            let w = s.workspace().join(dir);
            let base = s.forge.head();
            restored();
            s.forge.commit("since\n");
            std::fs::write(s.forge.src.join("new"), "new\n").unwrap();
            ok(git(&s.forge.src, &["add", "new"]));
            s.forge.commit("new\n");
            s.forge.calls();

            assert_eq!(s.again(&seed).await, (false, [0, 0, 0]), "{dir}: the premise: it reads as someone's own");
            assert_eq!((ok(git(&w, &["rev-parse", "HEAD"])), s.forge.calls()), (base, Vec::new()));

            assert_eq!(s.started(&seed, SeedInto::RepoBase).await, (true, false, [1, 0, 1]), "{dir}: sent what changed alone, its files not gone through");
            assert_eq!(ok(git(&w, &["rev-parse", "HEAD"])), s.forge.head(), "{dir}");
            assert_eq!(std::fs::read_to_string(w.join("new")).unwrap(), "new\n");
            assert!(s.forge.calls().contains(&"ls-remote".to_owned()), "{dir}: its forge was asked");
        }
    }

    /// Nor is one its forge refuses by now handed over from a warm base, though
    /// it reads as someone's own there: a required one fails the seeding, any
    /// other is taken out.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_checkout_no_more_to_be_read_is_never_handed_over_from_a_warm_base() {
        for needed in [true, false] {
            let s = Seeding::new("seed-base-revoked");
            let seed = Seed { required: needed, ..required(URL, "site", None) };
            s.again(&seed).await;
            // As it would read whatever made it so: with no mark of its seeding.
            let w = s.workspace().join("site");
            std::fs::remove_file(w.join(".git").join("pill-seeded")).unwrap();
            s.forge.fail("ls-remote", "403", None);
            let fast = SendRetry { backoffs: &[], piece_backoffs: &[], looks: LOOKS, together: TOGETHER };
            let at = s.workspace().display().to_string();
            let seeded = seed_with(&s.sandboxes, &s.provider, "sb-1", &at, std::slice::from_ref(&seed), &[], &s.forge.limits, fast, &SeedTimes::default(), SeedInto::RepoBase).await;
            assert_eq!(seeded.is_err(), needed, "{seeded:?}");
            assert_eq!(w.exists(), needed, "taken out, or its sandbox let go");
        }
    }

    /// A repository no thread needs that its forge fails for a while is not
    /// left out of a warm base: that is not made, to be tried again. One
    /// refused, whatever the note on its key says, is left out, and the base
    /// made; and a sandbox from a base without it says the base lacks it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_warm_base_is_never_made_without_a_repository_missing_for_a_while() {
        let other = Seed { url: "https://forge.invalid/acme/api.git".into(), dir: "api".into(), ..seed_of(None) };
        let noted = |note: &str| Seed { token_note: Some(note.into()), ..other.clone() };
        for (mode, other, made) in [
            ("503", other.clone(), false),
            ("503", noted("authentication failed on the laptop"), false),
            ("403", other.clone(), true),
            ("401", noted("the laptop timed out"), true),
            ("301", other.clone(), true),
            ("410", noted("the laptop timed out"), true),
            ("451", other.clone(), true),
            ("418", other.clone(), false),
        ] {
            let s = Seeding::new("seed-base-without");
            let site = required(URL, "site", None);
            drop(s.forge.fetch(&site).await.unwrap());
            s.forge.fail("clone", mode, None);
            let at = s.workspace().display().to_string();
            let limits = SeedLimits { clone: Duration::from_secs(8), ..s.forge.limits.clone() };
            let sealed = seed_warm_base(&s.sandboxes, &s.provider, "sb-1", &at, &[site, other.clone()], &limits).await;
            assert_eq!(sealed.is_ok(), made, "{mode} {:?}: {sealed:?}", other.token_note);
            if let Err(why) = &sealed {
                assert!(why.contains("acme/api.git could not be seeded") && why.contains(mode), "{why}");
                continue;
            }
            assert!(s.workspace().join("site").join("README.md").exists() && !s.workspace().join("api").exists());
            std::fs::create_dir_all(s.here.join("boxes").join("sb-1").join("home").join(".pill").join("seed")).unwrap();
            s.forge.heal();
            assert_eq!(s.started(&other, SeedInto::RepoBase).await, (false, true, [1, 1, 0]), "sent whole, so the base is behind");
            // Where none was to be there, that says nothing.
            std::fs::remove_dir_all(s.workspace().join("api")).unwrap();
            assert_eq!(s.started(&other, SeedInto::Thread).await, (false, false, [1, 1, 0]));
        }
    }

    /// Files damaged as a base is seeded are written again before it is saved.
    #[tokio::test]
    async fn a_checkout_damaged_in_a_warm_base_is_made_whole_before_it_is_saved() {
        let s = Seeding::new("seed-base-damaged");
        let seed = required(URL, "site", None);
        s.again(&seed).await;
        let (readme, at) = (s.workspace().join("site").join("README.md"), s.workspace().display().to_string());
        std::fs::write(&readme, "brok").unwrap();
        std::fs::write(s.workspace().join("site").join("stray"), "stray").unwrap();
        assert_eq!(seal(&s.sandboxes, &s.provider, "sb-1", &at, std::slice::from_ref(&seed)).await, Ok(()));
        assert_eq!(std::fs::read_to_string(&readme).unwrap(), "hello\n");
        assert!(!s.workspace().join("site").join("stray").exists() && !s.workspace().join("site/.git/pill-index").exists());
        s.current("site");
    }

    /// The forge refusing a repository, or its `HEAD` moving on, at any moment
    /// a tarball of it is put in the cache leaves none of it there; nor does a
    /// slower one of an older commit take the place of a newer's. One left
    /// without its mirror goes at the next prune, whatever the cache's size.
    #[tokio::test]
    async fn a_tarball_is_never_cached_past_its_mirrors_refusal_or_its_next_commit() {
        let f = Remote::new("publish-race");
        let seed = seed_of(None);
        let entry = f.entry(&seed);
        let slot = cache_slot(&entry.dir, &entry.key);
        let packed = f.root.join("packed");
        std::fs::write(&packed, "a clone").unwrap();
        let next = HeadRef { oid: "f".repeat(40), symref: None };
        for refused in [true, false] {
            for at in 1..=2 {
                drop(f.fetch(&seed).await.unwrap());
                let head = entry.load().unwrap().head;
                let looks = std::cell::Cell::new(0);
                let meanwhile = || {
                    looks.set(looks.get() + 1);
                    if looks.get() == at {
                        if refused {
                            let_go(&entry.mirror());
                        } else {
                            CacheEntry::note_head(&entry.mirror(), &next, 1).unwrap();
                        }
                    }
                };
                entry.publish_tar_now(&slot, &packed, &head, meanwhile).unwrap();
                assert_eq!(looks.get(), at, "looked at after each file is named");
                assert!(!entry.tar().exists() && !entry.meta().exists(), "refused: {refused}, at {at}");
                entry.evict();
            }
        }

        // Late: the newer one's is there.
        drop(f.fetch(&seed).await.unwrap());
        let older = entry.load().unwrap().head;
        f.commit("again\n");
        f.unpack(&f.fetch(&seed).await.unwrap()).await;
        let newer = entry.load().unwrap().head;
        let kept = std::fs::read(entry.tar()).unwrap();
        entry.publish_tar(&packed, &older).await.unwrap();
        assert!(entry.load_tar(&newer).is_some() && entry.load_tar(&older).is_none());
        assert_eq!(std::fs::read(entry.tar()).unwrap(), kept);

        // Left without its mirror: kept while its repository is held, and
        // counted; gone at the next prune once it is not.
        std::fs::remove_dir_all(entry.mirror()).unwrap();
        prune_cache(&entry.dir, CACHE_MAX_BYTES, None, false);
        assert!(entry.tar().exists());
        let other = CacheEntry { dir: entry.dir.clone(), key: "a".repeat(64) };
        std::fs::create_dir_all(other.mirror()).unwrap();
        CacheEntry::note_head(&other.mirror(), &older, 1).unwrap();
        prune_cache(&entry.dir, kept.len() as u64 - 1, None, false);
        assert!(!other.mirror().exists(), "it counts towards the cache's size");
        drop(slot);
        prune_cache(&entry.dir, CACHE_MAX_BYTES, None, false);
        assert!(!entry.tar().exists() && !entry.meta().exists());
    }

    /// What changed is weighed against the repository's `HEAD` alone, not all
    /// the commits its mirror keeps; and a failure in the copy made to ask for
    /// a commit the hub does not know says nothing of the mirror.
    #[tokio::test]
    async fn a_delta_is_weighed_against_the_head_alone_and_blames_only_the_mirror_it_used() {
        let f = Remote::new("delta-size");
        let seed = seed_of(None);
        let entry = f.entry(&seed);
        let until = || tokio::time::Instant::now() + Duration::from_secs(30);
        drop(f.fetch(&seed).await.unwrap());
        let (first, cold) = (f.head(), entry.load().unwrap().alone);
        assert!(cold > 0 && cold <= size_of(&entry.mirror()));
        // A large file since: what changed is more than all there was.
        for n in 0..2 {
            std::fs::write(f.src.join("blob"), noise(200_000 + n)).unwrap();
            ok(git(&f.src, &["add", "blob"]));
            f.commit(&format!("blob {n}\n"));
            drop(f.fetch(&seed).await.unwrap());
        }
        let cloned = f.fetch(&seed).await.unwrap();
        let load = entry.load().unwrap();
        assert!(load.alone == cold && load.bytes > 200_000, "kept as it moves on");
        let why = delta_on_hub(&seed, &f.limits, &cloned, cloned.head.get().unwrap(), &first, until()).await.err().unwrap();
        assert_eq!(why, "what changed is no smaller than all of it");

        for known in [false, true] {
            entry.evict();
            let base = if known { f.head() } else { first.clone() };
            drop(f.fetch(&seed).await.unwrap());
            f.commit(&format!("then {known}\n"));
            let cloned = f.fetch(&seed).await.unwrap();
            f.fail("pack-objects", "503", None);
            assert!(delta_on_hub(&seed, &f.limits, &cloned, cloned.head.get().unwrap(), &base, until()).await.is_err());
            std::fs::remove_file(f.ctl.join("pack-objects.mode")).unwrap();
            assert_eq!(entry.load().is_none(), known, "known: {known}");
        }
    }

    /// Where the provider's plugin unpacks archives, a clone goes in one call,
    /// as one file whose name and folder are its own, and nothing of it over
    /// `exec`; so does what changed since, where that is more than one piece.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_clone_is_sent_whole_where_archives_are_taken() {
        let s = Seeding::new("seed-whole");
        let blob = s.large();
        std::fs::write(s.here.join("tar.takes"), "").unwrap();
        let tars = || std::fs::read_to_string(s.here.join("tars")).unwrap_or_default().lines().map(str::to_owned).collect::<Vec<_>>();
        let seed = Seed { identity: Some(GitIdentity { name: "ada".into(), email: "ada@users.noreply.github.com".into() }), ..required(URL, "site", Some("ghp_tokenAlpha123")) };
        assert_eq!(s.again(&seed).await, (false, [0, 1, 0]));
        s.current("site");
        assert!(std::fs::read(s.workspace().join("site").join("blob")).unwrap() == blob);
        let home = s.here.join("boxes").join("sb-1").join("home").join(".pill").display().to_string();
        let [dest] = <[String; 1]>::try_from(tars()).unwrap();
        assert!(dest.starts_with(&format!("{home}/seed/repo-0-")) && dest.ends_with(".tar"), "{dest}");

        // One piece is one call either way.
        s.forge.commit("two\n");
        assert_eq!(s.again(&seed).await, (true, [1, 0, 1]));
        assert_eq!(tars().len(), 1);
        std::fs::write(s.forge.src.join("more"), noise(PIECE + 5)).unwrap();
        ok(git(&s.forge.src, &["add", "more"]));
        s.forge.commit("three\n");
        assert_eq!(s.again(&seed).await, (true, [0, 0, 1]));
        s.current("site");
        assert!(tars().len() == 2 && tars()[1].ends_with(".bundle"), "{:?}", tars());
        // What changed not taken so either: in pieces, still that alone.
        std::fs::write(s.forge.src.join("most"), noise(PIECE + 6)).unwrap();
        ok(git(&s.forge.src, &["add", "most"]));
        s.forge.commit("four\n");
        std::fs::write(s.here.join("tar.says"), "unsafe_archive").unwrap();
        assert_eq!(s.again(&seed).await, (true, [2, 0, 1]));
        s.current("site");
        assert!(!s.forge.work().exists() || files_in(&s.forge.work()).is_empty(), "nothing left on the hub");
    }

    /// Whatever keeps a clone from going whole, it goes in pieces from the one
    /// clone, under another name, and nothing of the try before is left. One
    /// that its plugin said is there and is not is sent so once alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_clone_that_cannot_be_sent_whole_goes_in_pieces() {
        for (says, checkouts) in [("unsupported", 1), ("unsafe_archive", 1), ("network", 1), ("late", 1), ("short", 1), ("nothing", 2)] {
            let s = Seeding::new("seed-whole-not");
            let blob = s.large();
            std::fs::write(s.here.join("tar.takes"), "").unwrap();
            std::fs::write(s.here.join("tar.says"), says).unwrap();
            assert_eq!(s.again(&required(URL, ".", None)).await, (false, [5, checkouts, 0]), "{says}");
            assert!(std::fs::read(s.workspace().join("blob")).unwrap() == blob, "{says}");
            s.current(".");
            assert_eq!(std::fs::read_to_string(s.here.join("tars")).unwrap().lines().count(), 1, "{says}: tried once");
            assert_eq!(s.forge.calls().iter().filter(|call| *call == "clone").count(), 1, "{says}: cloned on the hub once");
        }
    }

    /// Where Pill's own folder is in a sandbox is taken only as a full path,
    /// and only said where there is something to seed.
    #[tokio::test]
    async fn a_sandbox_says_where_an_archive_may_be_unpacked() {
        let times = SeedTimes::default();
        for (said, home) in [("/root/.pill", Some("/root/.pill")), ("/a b/", Some("/a b")), (".pill", None), ("/a/../b", None), ("/", None)] {
            let guest = Guest::said(&format!("pill-zstd\npill-home {said}\n/w\n"), &times, SeedInto::Thread).unwrap();
            assert_eq!((guest.home.as_deref(), guest.found.len()), (home, 0), "{said}");
        }
        let s = Seeding::new("seed-home");
        let at = s.workspace().display().to_string();
        for (seeds, says) in [(&["5", "site", URL, "", ""][..], true), (&[], false)] {
            let command: Vec<&str> = ["sh", "-c", PREPARE, "pill", &at].into_iter().chain(seeds.iter().copied()).collect();
            let (code, out, err) = s.sandboxes.exec_in(&s.provider, "sb-1", &command, None, Duration::from_secs(20)).await.unwrap();
            assert_eq!((code, out.contains("pill-home /")), (Some(0), says), "{err}");
        }
    }

    /// Only the forge's word that a repository is no more there is taken for
    /// it, never an address that reads like one.
    #[test]
    fn a_repository_that_moved_or_is_gone_is_told_by_the_forges_word() {
        for code in ["301", "307", "308", "410", "451"] {
            let said = format!("fatal: unable to access 'https://f.example/a.git/': The requested URL returned error: {code}");
            assert!(says_gone(&said) && !says_refused(&said) && !is_transient_git_error(&said), "{said}");
        }
        for said in ["The requested URL returned error: 503", "The requested URL returned error: 429", "The requested URL returned error: 3010", "error: 301", "unable to access https://f.example/returned error: 5", ""] {
            assert!(!says_gone(said), "{said}");
        }
    }

    /// A repository with no commit yet keeps no other from a warm base, and is
    /// held to all else one is; one its threads need does. A base none of
    /// whose repositories a sandbox is spared is of no use.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_repository_with_no_commit_keeps_no_other_from_a_warm_base() {
        let s = Seeding::new("seed-base-empty");
        let bare = s.forge.root.join("empty.git");
        ok(git(&s.forge.root, &["init", "-q", "--bare", bare.to_str().unwrap()]));
        let (site, empty) = (required(URL, "site", None), Seed { url: format!("file://{}", bare.display()), dir: "empty".into(), ..seed_of(None) });
        let at = s.workspace().display().to_string();
        let made = |seeds: Vec<Seed>| {
            let (s, at) = (&s, &at);
            async move { seed_warm_base(&s.sandboxes, &s.provider, "sb-1", at, &seeds, &s.forge.limits).await }
        };
        made(vec![site.clone(), empty.clone()]).await.unwrap();
        s.current("site");
        let kept = s.workspace().join("empty").join(".git");
        assert!(kept.is_dir() && !kept.join("pill-seeded").exists());
        // Its forge has something by now: sent, and the base no more behind.
        std::fs::create_dir_all(s.here.join("boxes").join("sb-1").join("home").join(".pill").join("seed")).unwrap();
        assert_eq!(s.started(&empty, SeedInto::RepoBase).await, (false, false, [1, 1, 0]));

        let sealed = |seeds: Vec<Seed>| {
            let (s, at) = (&s, &at);
            async move { seal(&s.sandboxes, &s.provider, "sb-1", at, &seeds).await }
        };
        assert_eq!(sealed(vec![site.clone(), empty.clone()]).await, Ok(()));
        assert!(sealed(vec![site.clone(), Seed { required: true, ..empty.clone() }]).await.unwrap_err().contains("empty is not whole"));
        assert_eq!(sealed(vec![empty.clone()]).await, Err(NOTHING_SPARED.into()));
        // One left out may be had again soon: none is saved without it, but
        // that is no word that a base is of no use.
        let none = Seed { dir: "none".into(), ..empty.clone() };
        for seeds in [vec![empty.clone(), none.clone()], vec![none.clone()]] {
            let why = sealed(seeds).await.unwrap_err();
            assert!(why != NOTHING_SPARED && why.contains("that could be had"), "{why}");
        }
        assert_eq!(sealed(vec![site.clone(), none]).await, Ok(()), "beside one that is spared");
        ok(git(&s.workspace().join("empty"), &["config", "http.extraheader", "Authorization: Basic x"]));
        assert!(sealed(vec![site.clone(), empty.clone()]).await.unwrap_err().contains("of a person's or a key's"));
        ok(git(&s.workspace().join("empty"), &["config", "--unset", "http.extraheader"]));
        // One damaged is not one with nothing in it.
        std::fs::remove_file(s.workspace().join("site/.git/pill-seeded")).unwrap();
        assert!(sealed(vec![Seed { required: false, ..site }, empty]).await.unwrap_err().contains("site is not whole"));
    }

    /// One a seeding began with as the cache was being looked through is not
    /// pruned for its size, mirror or none; the next goes in its place.
    #[test]
    fn the_cache_never_lets_go_of_one_begun_as_it_is_pruned() {
        let root = scratch("prune-begun");
        let cache = root.join("cache");
        let key = |c: char| c.to_string().repeat(64);
        for (c, age) in [('a', 3), ('b', 2), ('c', 1)] {
            let mirror = cache.join(format!("{}.git", key(c)));
            std::fs::create_dir_all(&mirror).unwrap();
            std::fs::write(mirror.join(MIRROR_HEAD), "x".repeat(10)).unwrap();
            set_age(&mirror.join(MIRROR_HEAD), Duration::from_secs(3600 * age));
        }
        // No mirror of its own yet, and held as the first look is taken.
        std::fs::write(cache.join(format!("{}.tar", key('d'))), "y".repeat(10)).unwrap();
        let mut held = Some(cache_slot(&cache, &key('d')));
        let begun = std::cell::RefCell::new(Vec::new());
        prune_cache_while(&cache, 15, None, false, || begun.borrow_mut().push(cache_slot(&cache, &key('a'))));
        let left = |c: char, ext: &str| cache.join(format!("{}.{ext}", key(c))).exists();
        assert_eq!([left('a', "git"), left('b', "git"), left('c', "git"), left('d', "tar")], [true, false, false, true]);
        begun.borrow_mut().clear();
        held.take();
        prune_cache(&cache, 15, None, false);
        assert_eq!([left('a', "git"), left('d', "tar")], [true, false]);

        // Nor for its age: another as old, not begun, goes.
        for c in ['e', 'f'] {
            let mirror = cache.join(format!("{}.git", key(c)));
            std::fs::create_dir_all(&mirror).unwrap();
            std::fs::write(mirror.join(MIRROR_HEAD), "x").unwrap();
            set_age(&mirror.join(MIRROR_HEAD), CACHE_MAX_AGE + Duration::from_secs(60));
        }
        prune_cache_while(&cache, u64::MAX, None, false, || begun.borrow_mut().push(cache_slot(&cache, &key('e'))));
        assert_eq!([left('e', "git"), left('f', "git")], [true, false]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Where pieces would fail as the one call did, none is sent, and nothing
    /// tried again: not of what changed, nor of all of it after.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_clone_refused_for_good_is_never_sent_in_pieces() {
        for says in ["not_found", "unauthorized", "forbidden", "no_credential"] {
            let s = Seeding::new("seed-whole-ends");
            s.large();
            std::fs::write(s.here.join("tar.takes"), "").unwrap();
            let seed = required(URL, "site", Some("ghp_tokenAlpha123"));
            let tried = || std::fs::read_to_string(s.here.join("tars")).unwrap_or_default().lines().count();
            let refused = || async {
                std::fs::write(s.here.join("tar.says"), says).unwrap();
                let before = (tried(), ["receive", "checkout", "update", "other"].map(|kind| s.execs(kind)));
                let fail = s.seed(std::slice::from_ref(&seed)).await.unwrap_err();
                assert_eq!(fail.kind, SeedFailKind::Sandbox, "{fail:?}");
                assert!(fail.why.contains(&format!("its clone could not be sent: {says}: ")) && fail.why.contains("not this one"), "{says}: said with its code: {}", fail.why);
                assert_eq!((tried(), ["receive", "checkout", "update", "other"].map(|kind| s.execs(kind))), (before.0 + 1, before.1), "{says}: asked once, and nothing after");
            };
            refused().await;
            s.seed(std::slice::from_ref(&seed)).await.unwrap();
            std::fs::write(s.forge.src.join("more"), noise(PIECE + 5)).unwrap();
            ok(git(&s.forge.src, &["add", "more"]));
            s.forge.commit("more\n");
            refused().await;
        }
    }

    /// A seeding out of time packs nothing to send, and asks nothing of the
    /// sandbox: the clone named here is not even there.
    #[tokio::test]
    async fn nothing_is_packed_to_be_sent_once_a_seeding_is_out_of_time() {
        let s = Seeding::new("seed-whole-late");
        std::fs::write(s.here.join("tar.takes"), "").unwrap();
        let packed = s.forge.root.join("not-there");
        let send_by = |until| {
            let (s, packed) = (&s, &packed);
            async move { send(&s.sandboxes, &s.provider, "sb-1", &seed_of(None), packed, 0, ".tar", Some("/nowhere"), until, &[]).await }
        };
        let Err(Attempt::Final(fail)) = send_by(tokio::time::Instant::now()).await else { panic!("it was sent") };
        assert_eq!(fail, SeedError::sandbox(SEEDING_TIMED_OUT.into()));
        assert!(!s.here.join("tars").exists() && !s.here.join("execs").exists());
        // In time, that is what fails it.
        let Err(Attempt::Final(fail)) = send_by(tokio::time::Instant::now() + Duration::from_secs(30)).await else { panic!("it was sent") };
        assert_eq!(fail.kind, SeedFailKind::Hub, "{fail:?}");
        // Packed too late: not sent either.
        std::fs::write(&packed, "x").unwrap();
        let why = send_whole(&s.sandboxes, &s.provider, "sb-1", &packed, "/nowhere", tokio::time::Instant::now()).await.unwrap().unwrap_err();
        assert_eq!(why.message, SEEDING_TIMED_OUT);
        assert!(!s.here.join("tars").exists());
        assert!(files_in(&s.forge.root).iter().all(|path| !path.file_name().unwrap().to_string_lossy().starts_with("whole-")), "its archive removed");
    }

    /// A clone is sent, whole or in pieces, only with a place among the hub's
    /// bulk uploads: with none by its deadline it is out of time, nothing sent
    /// nor left behind; with one, the only one the hub has, it goes, falls
    /// back to pieces too, and gives it back each time. One of a single piece
    /// needs none.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_clone_is_sent_with_a_place_among_the_hubs_bulk_uploads() {
        let s = Seeding::bounded("seed-bulk", 1);
        std::fs::write(s.here.join("tar.takes"), "").unwrap();
        let packed = s.forge.root.join("packed");
        std::fs::write(&packed, noise(PIECE + 1)).unwrap();
        let little = s.forge.root.join("little");
        std::fs::write(&little, noise(200)).unwrap();
        let any = seed_of(None);
        let bulk = s.sandboxes.bulk_uploads();
        let tars = || std::fs::read_to_string(s.here.join("tars")).unwrap_or_default().lines().count();
        let dest = s.here.join("whole").to_string_lossy().into_owned();
        let soon = |ms| tokio::time::Instant::now() + Duration::from_millis(ms);
        let whole = |until| send_whole(&s.sandboxes, &s.provider, "sb-1", &packed, &dest, until);
        let pieces = |name: &'static str, until| send_in_pieces(&s.sandboxes, &s.provider, "sb-1", &any, &packed, name, until, PIECE / 4, &[]);

        let held = bulk.try_acquire("elsewhere").unwrap();
        let began = std::time::Instant::now();
        let busy = SeedError { kind: SeedFailKind::HubBusy, why: SEEDING_TIMED_OUT.into() };
        assert_eq!(whole(soon(300)).await.unwrap_err(), busy);
        assert_eq!(pieces("x.tar", soon(300)).await.unwrap_err(), busy);
        assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
        assert_eq!((tars(), s.execs("receive")), (0, 0), "nothing sent");
        assert!(files_in(&s.forge.root).iter().all(|path| !path.file_name().unwrap().to_string_lossy().starts_with("whole-")), "its archive removed");

        // One piece or less is sent all the same, either way.
        let within = Duration::from_secs(60);
        let there = s.here.join("little").to_string_lossy().into_owned();
        tokio::time::timeout(within, send_whole(&s.sandboxes, &s.provider, "sb-1", &little, &there, soon(60_000))).await.expect("waits for no place").unwrap().unwrap();
        tokio::time::timeout(within, send_in_pieces(&s.sandboxes, &s.provider, "sb-1", &any, &little, "l.tar", soon(60_000), PIECE, &[])).await.expect("waits for no place").unwrap();
        assert_eq!((tars(), s.execs("receive"), bulk.available()), (1, 1, 0));

        // Its place comes while it waits: sent then, and not before.
        let freed = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!((tars(), s.execs("receive")), (1, 1), "not without its place");
            drop(held);
        };
        let (sent, ()) = tokio::join!(tokio::time::timeout(within, whole(soon(60_000))), freed);
        sent.expect("never waits for itself").unwrap().unwrap();
        assert_eq!((tars(), bulk.available()), (2, 1));
        tokio::time::timeout(within, pieces("y.tar", soon(60_000))).await.expect("never waits for itself").unwrap();
        assert_eq!((s.execs("receive"), bulk.available()), (6, 1));

        // Not taken whole: in pieces, the place of the one let go of first.
        std::fs::write(s.here.join("tar.says"), "unsupported").unwrap();
        let home = s.here.join("boxes/sb-1/home/.pill").to_string_lossy().into_owned();
        let sent = send(&s.sandboxes, &s.provider, "sb-1", &any, &packed, 0, ".tar", Some(&home), soon(60_000), &[]);
        assert!(tokio::time::timeout(within, sent).await.expect("never waits for itself").is_ok());
        assert_eq!((tars(), s.execs("receive"), bulk.available()), (3, 8, 1), "asked whole, then two pieces");
    }

    /// A seeding whose clone had no place to be sent by its deadline says
    /// which it waited for, the hub's or its provider's share of it (the
    /// hub's last place taken too or not), as one that may pass: whether its
    /// repository is needed or not, sent whole or in pieces. It is never left
    /// out for it, nothing is sent, and the sandbox is asked to remove nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_seeding_that_waited_for_its_place_is_not_the_sandboxs_failure() {
        use SeedFailKind::{HubBusy, ShareBusy};
        // By whom the hub's four places are held: its provider, and others.
        let cases = [(true, true, [0, 4], HubBusy), (false, false, [0, 4], HubBusy), (true, false, [3, 0], ShareBusy), (false, true, [3, 0], ShareBusy), (true, true, [3, 1], ShareBusy), (false, false, [3, 1], ShareBusy)];
        futures_util::future::join_all(cases.map(|(whole, needed, [own, others], kind)| async move {
            let s = Seeding::new("seed-no-place");
            if whole {
                std::fs::write(s.here.join("tar.takes"), "").unwrap();
            }
            s.forge.commit_noise(PIECE + 1);
            let seed = Seed { required: needed, ..seed_of(None) };
            // On the hub already: its time goes on the wait alone.
            drop(s.forge.fetch(&seed).await.unwrap());
            let bulk = s.sandboxes.bulk_uploads();
            let mut held: Vec<_> = (0..own).map(|_| bulk.try_acquire(s.provider.id.as_str()).unwrap()).collect();
            held.extend((0..others).map(|n| bulk.try_acquire(["elsewhere", "another"][n % 2]).unwrap()));
            let fail = s.seed_within(std::slice::from_ref(&seed), Duration::from_secs(8), PLENTY).await.unwrap_err();
            assert_eq!(fail.kind, kind, "whole {whole}, needed {needed}: {fail:?}");
            assert!(fail.why.contains("could not be seeded") && fail.why.contains("timed out") && crate::runner::sandbox_says_transient(&fail.why), "{}", fail.why);
            assert_eq!(["receive", "checkout", "other"].map(|kind| s.execs(kind)), [0; 3], "whole {whole}, needed {needed}: only looked at");
            assert!(!s.here.join("tars").exists());
            drop(held);
            s.seed(std::slice::from_ref(&seed)).await.unwrap();
        }))
        .await;
    }

    /// A warm base waits its turn behind another's to be sent its
    /// repositories, and takes no place among the hub's bulk uploads as it
    /// does: threads are sent theirs all the while. Out of time by then, it is
    /// not made, with nothing sent. One of a single piece needs no turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_warm_base_waits_for_anothers_with_the_hubs_bulk_uploads_left_to_threads() {
        let s = Seeding::new("seed-base-turn");
        let base = |sandbox: &'static str, total| {
            let (at, limits) = (s.here.join("boxes").join(sandbox).join("work").display().to_string(), SeedLimits { total, clone: PLENTY, ..s.forge.limits.clone() });
            let (sandboxes, provider) = (&s.sandboxes, &s.provider);
            async move { seed_warm_base(sandboxes, provider, sandbox, &at, &[required(URL, "site", None)], &limits).await }
        };
        let within = Duration::from_secs(60);
        let bulk = s.sandboxes.bulk_uploads();
        let anothers = bulk.base_turn().await;
        base("sb-little", within).await.expect("waits for no turn");

        s.forge.commit_noise(PIECE + 1);
        let seed = seed_of(None);
        // On the hub already: its time goes on the wait alone.
        drop(s.forge.fetch(&seed).await.unwrap());
        let before = s.execs("receive");
        let why = base("sb-late", Duration::from_secs(8)).await.unwrap_err();
        assert!(why.contains("timed out"), "{why}");
        assert_eq!((s.execs("receive"), bulk.available()), (before, bulk.limit()), "nothing sent, no place kept");

        let turned = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            s.seed(std::slice::from_ref(&seed)).await.expect("a thread's is sent meanwhile");
            assert_eq!(bulk.available(), bulk.limit(), "the base waits with no place");
            drop(anothers);
        };
        let (made, ()) = tokio::join!(base("sb-next", within), turned);
        made.expect("sent once its turn came");
        assert_eq!(bulk.available(), bulk.limit());
        drop(bulk.base_turn().await);
    }

    /// A checkout made, or brought forward, is not failed by what it was sent
    /// not being removable: neither is done again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_checkout_made_is_never_failed_by_what_cannot_be_removed() {
        let s = Seeding::new("seed-unremovable");
        let path = std::env::var_os("PATH").unwrap();
        let rm = std::env::split_paths(&path).map(|dir| dir.join("rm")).find(|rm| rm.is_file()).unwrap();
        // Removed all the same, so nothing is left for the next.
        s.tool("rm", &format!("#!/bin/sh\n'{}' \"$@\" || exit\ncase \"$*\" in *'/seed/repo-'*) echo 'rm: cannot remove it' >&2; exit 1 ;; esac\n", rm.display()));
        let seed = required(URL, "site", None);
        assert_eq!(s.again(&seed).await, (false, [1, 1, 0]));
        s.forge.commit("two\n");
        assert_eq!(s.again(&seed).await, (true, [1, 0, 1]));
        s.current("site");
    }
}
