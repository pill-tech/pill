//! The exec socket (`<node data>/vm/exec.sock`, or where `super::sockets` has
//! it) and `pill-node vm-exec`.
//!
//! An isolated thread's harness runs its commands through the VM's shim,
//! which runs `pill-node vm-exec`. That sends the request to the node's
//! exec socket; the node wakes the VM, opens a stream to its guest agent
//! and passes the frames both ways (`pill_proto::vm::exec`).
//!
//! `pill-node vm-exec --harness` runs a whole harness in the VM the same
//! way ([`harness`]): the harness's launcher (`install_launchers`) hands an
//! isolated thread's run to it, with the run's signals passed on and its
//! credentials kept on the machine behind the egress proxy
//! (`super::egress`). It runs in the VM or not at all, on every system: a
//! harness the guest does not have, a credential the proxy cannot carry, a
//! proxy that does not start or a VM that does not answer each end the run,
//! saying why ([`not_in_the_vm`]). Its own tools read and write files, so on
//! the machine they would be the machine's.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

use pill_proto::vm::exec::{self, Exit, Request};
use pill_vm_wire as wire;
use pill_vm_wire::{Launch, read_frame, write_frame};

use super::VmManager;
use super::af_unix::{ReadHalf, Stream};
use super::egress::NO_CREDENTIAL;

/// Makes each VM's folder in `instances` this user's alone, as a new one is
/// made (`super::image::prepare_instance`): those an earlier node made too.
#[cfg(unix)]
fn keep_instances_private(instances: &Path) {
    for entry in std::fs::read_dir(instances).into_iter().flatten().flatten() {
        // (Never through a link, which is no VM's folder.)
        if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Err(err) = super::af_unix::private_dir(&entry.path())
        {
            tracing::warn!(folder = %entry.path().display(), error = %err, "who may open a VM's folder could not be set");
        }
    }
}

/// Listens on the exec socket, serving each command: this user's alone, by
/// its folder, owner only before the socket is there (`0700` on Unix, its
/// access list on Windows), and on Unix by the socket's own mode and who the
/// system says is calling too.
pub fn serve(manager: Arc<VmManager>) -> anyhow::Result<()> {
    let path = manager.exec_socket();
    // Where all four must fit, one that does not leaves no VM to serve, though
    // this one, the shortest, may fit by itself.
    if manager.sockets.all_must_fit() {
        manager.sockets.fit()?;
    } else {
        super::driver::socket_fits(&path)?;
    }
    // (A short folder is looked at from the top down, before anything is made.)
    manager.sockets.make()?;
    let dir = path.parent().expect("a parent");
    // (Where it really is: a person may keep it on another disk, by a link.)
    #[cfg(unix)]
    {
        std::fs::create_dir_all(dir)?;
        super::af_unix::private_dir(&dir.canonicalize()?)?;
        keep_instances_private(&super::image::instances_dir(manager.data()));
    }
    #[cfg(not(unix))]
    super::af_unix::private_dir(dir)?;
    // One a killed run left. What cannot be removed, the bind refuses.
    let _ = super::af_unix::remove_stale(&path);
    let listener = super::af_unix::bind(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    if !super::af_unix::is_own_user(&stream) {
                        tracing::warn!("another user's process called the VM's exec socket: refused");
                        continue;
                    }
                    let manager = manager.clone();
                    tokio::spawn(async move { one(&manager, stream, CALLER_GONE_GRACE).await });
                }
                Err(err) => {
                    tracing::warn!(error = %err, "the VM's exec socket");
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                }
            }
        }
    });
    Ok(())
}

/// One command: its request, then both ways until it ends, or until `grace`
/// after its caller is gone ([`CALLER_GONE_GRACE`]).
pub async fn one(manager: &VmManager, mut stream: Stream, grace: std::time::Duration) {
    // A request, or a whole harness's launch: passed on whole, with a name.
    let mut via = match read_frame(&mut stream).await {
        Ok(Some((exec::REQUEST, body))) => match serde_json::from_slice::<wire::LaunchVia>(&body) {
            Ok(via) => via,
            Err(err) => return refuse(&mut stream, &format!("the request: {err}")).await,
        },
        Ok(Some((wire::TCP_CONNECT, body))) => return tunnel(manager, stream, &body, TUNNEL_LINGER).await,
        Ok(_) | Err(_) => return,
    };
    let run = uuid::Uuid::new_v4().simple().to_string();
    via.run = Some(run.clone());
    let launch = &via.launch;
    let id = launch.request.vm.clone();
    if launch.harness {
        tracing::info!(vm = %id, harness = launch.request.argv.first().map(String::as_str).unwrap_or_default(), "a harness starts in its thread's VM");
    }
    // Counted while it runs, and let go however it ends: a command that is
    // killed, times out or loses its guest never holds the VM awake.
    let counted = Counted::begin(manager, &id);
    let guest = async {
        let mut guest = manager.connect(&id).await?;
        write_frame(&mut guest, exec::REQUEST, &serde_json::to_vec(&via)?).await?;
        anyhow::Ok(guest)
    }
    .await;
    match guest {
        Ok(guest) => pump(stream, guest, grace, end_in_guest(manager, &id, &run)).await,
        Err(err) => return refuse(&mut stream, &format!("{err:#}")).await,
    }
    drop(counted);
    if launch.harness
        && let Some(of) = super::sessions::started_by(&launch.request.argv)
    {
        manager.keep_ended_sessions(&id, of).await;
    }
}

/// A connection to a server on the guest's loopback, as this machine's `vm-exec`
/// asks for one: its VM's, by its id.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct ToServer {
    vm: String,
    port: u16,
}

/// Tells the guest of VM `id` that the caller of the command named `run` is
/// gone, on a connection of its own: the command's may be full of input it does
/// not read, and no end gets past that. Again and again, until it is dropped:
/// the guest may have yet to read the command itself. It wakes no VM: a command
/// does not outlive the one it ran in.
async fn end_in_guest(manager: &VmManager, id: &str, run: &str) {
    while let Some(guest) = manager.connect_awake(id).await {
        let told = async { anyhow::Ok(wire::end_run(&mut guest?, run).await?) };
        if let Err(err) = told.await {
            // (An agent from before `wire::END` says it does not know it.)
            tracing::debug!(vm = %id, error = %err, "the guest was not told that a command's caller is gone");
        }
        tokio::time::sleep(CALLER_LOOK).await;
    }
}

/// How long a tunnel whose caller ended its side may carry nothing: as long as
/// the guest gives it (`pill_vm_guest::loopback::TUNNEL_LINGER`).
const TUNNEL_LINGER: std::time::Duration = std::time::Duration::from_secs(30);

/// One such connection, passed on until both sides end it, or until its caller
/// has and it carries nothing for `linger` ([`carry`]). It wakes no VM a
/// harness does not run in: the harness it is for is counted there already.
async fn tunnel(manager: &VmManager, mut stream: Stream, asked: &[u8], linger: std::time::Duration) {
    let ToServer { vm, port } = match serde_json::from_slice(asked) {
        Ok(asked) => asked,
        Err(err) => return refuse(&mut stream, &format!("the connection: {err}")).await,
    };
    let _counted = Counted::begin(manager, &vm);
    let made = async {
        let mut guest = manager.connect(&vm).await?;
        wire::tcp_connect(&mut guest, port).await?;
        anyhow::Ok(guest)
    };
    match made.await {
        Ok(guest) => {
            if write_frame(&mut stream, wire::TCP_CONNECTED, &[]).await.is_ok() {
                carry(stream, guest, linger).await;
            }
        }
        Err(err) => refuse(&mut stream, &format!("{err:#}")).await,
    }
}

/// Carries a connection's bytes both ways until both sides ended or either
/// fails. The end of one side is passed on to the other, which may still answer
/// (it is TCP's: a caller may say all it has and then wait). Once the caller's
/// side ended, though, nothing moving for `linger` from then on ends it: a server
/// that does not read, or takes no notice of the end, would hold the VM awake for
/// as long as it runs. The caller's end counts behind bytes the guest does not
/// take, too, where no read comes to it.
async fn carry<G>(stream: Stream, guest: G, linger: std::time::Duration)
where
    G: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::time::Instant;
    let (mut from_caller, mut to_caller) = stream.into_split();
    let (mut from_guest, mut to_guest) = tokio::io::split(guest);
    // When something last happened, and whether the caller's side ended.
    let state = std::sync::Mutex::new((Instant::now(), false));
    let state = || state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let moved = || state().0 = Instant::now();
    // (However long nothing moved before it, the time after it is whole.)
    let caller_ended = || {
        let mut state = state();
        if !state.1 {
            *state = (Instant::now(), true);
        }
    };
    let up = async {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = from_caller.read(&mut buf).await?;
            if n == 0 {
                caller_ended();
                return to_guest.shutdown().await;
            }
            moved();
            let mut left = &buf[..n];
            while !left.is_empty() {
                match tokio::time::timeout(CALLER_LOOK, to_guest.write(left)).await {
                    Ok(Ok(0)) => return Err(std::io::ErrorKind::WriteZero.into()),
                    Ok(Ok(n)) => {
                        left = &left[n..];
                        moved();
                    }
                    Ok(Err(err)) => return Err(err),
                    Err(_) if caller_gone(&from_caller) => caller_ended(),
                    Err(_) => {}
                }
            }
            to_guest.flush().await?;
        }
    };
    let down = async {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = from_guest.read(&mut buf).await?;
            moved();
            if n == 0 {
                return to_caller.shutdown().await;
            }
            to_caller.write_all(&buf[..n]).await?;
            moved();
        }
    };
    let quiet = async {
        loop {
            tokio::time::sleep(CALLER_LOOK.min(linger)).await;
            let (last, ended) = *state();
            if ended && last.elapsed() >= linger {
                return;
            }
        }
    };
    tokio::select! {
        _ = async { tokio::try_join!(up, down) } => {}
        () = quiet => tracing::debug!("a connection into a VM whose caller ended it carried nothing more: let go"),
    }
}

/// A command counted as running in its VM until this is dropped.
struct Counted<'a> {
    manager: &'a VmManager,
    id: String,
}

impl<'a> Counted<'a> {
    fn begin(manager: &'a VmManager, id: &str) -> Self {
        manager.begin(id);
        Self { manager, id: id.to_owned() }
    }
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.manager.end(&self.id);
    }
}

/// How long the guest has, once the command's caller is gone, to end the
/// command and close its side, before the node closes it.
///
/// The most, not what it takes: on libkrun the guest's side closes within
/// milliseconds of the caller's end (`vm/krun/patches/0009`), and the command
/// counts as running no longer, while the guest still gives it up to 2 seconds
/// after `SIGTERM` (`pill_vm_guest::TERM_GRACE`). A VM put to sleep or booted
/// again in between ends it sooner.
pub const CALLER_GONE_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// How often a caller whose input the guest is not taking is looked at.
const CALLER_LOOK: std::time::Duration = std::time::Duration::from_millis(500);

/// The guest's frames reach the command whole; what the command sends after
/// the guest stopped reading is let go.
/// The caller's side ending (it was killed, or timed out), or taking no more
/// output, is passed on at once: the guest sees its input end and ends the
/// command, and what it still prints goes nowhere. Only the guest closing its
/// side says that the command is over; past `grace` the node lets go of that
/// side all the same.
///
/// A command that never takes its input is ended too: the caller's end,
/// behind that input, is looked for, and `tell` runs beside what is left of
/// `grace` to tell the guest of it some other way ([`end_in_guest`]). Its agent
/// waits on the same input and never reads the connection's end. An agent too
/// old to be told so leaves the command running until its VM stops, though it
/// counts as running no longer.
///
/// A caller says its input is over with `STDIN_END`, never by closing its half
/// of the connection (`shutdown(SHUT_WR)`): that reads as the caller gone, and
/// input the guest has not taken yet is then dropped.
pub async fn pump<G>(stream: Stream, guest: G, grace: std::time::Duration, tell: impl Future<Output = ()>)
where
    G: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send,
{
    use tokio::io::AsyncWriteExt;
    let (mut from_cmd, mut to_cmd) = stream.into_split();
    let (mut from_guest, mut to_guest) = tokio::io::split(guest);
    // Whichever way hears it first says so to the other.
    let gone = tokio::sync::watch::Sender::new(false);
    let until_gone = || async {
        let _ = gone.subscribe().wait_for(|gone| *gone).await;
    };
    let up = async {
        tokio::select! {
            over = pass_input(&mut from_cmd, &mut to_guest) => if over == Over::Caller {
                gone.send_replace(true);
            },
            () = until_gone() => {}
        }
        let _ = to_guest.shutdown().await;
    };
    // Over with the guest's side alone: what a caller that is gone does not
    // take is read on and let go, or a command that prints would pass for ended.
    let down = async {
        let over = tokio::select! {
            over = pass_output(&mut from_guest, &mut to_cmd) => over,
            () = until_gone() => Over::Caller,
        };
        if over == Over::Caller {
            gone.send_replace(true);
            let _ = tokio::io::copy(&mut from_guest, &mut tokio::io::sink()).await;
        }
        let _ = to_cmd.shutdown().await;
    };
    tokio::pin!(down);
    tokio::select! {
        () = &mut down => {}
        () = up => {
            let ended = async {
                tokio::select! {
                    biased;
                    () = &mut down => {}
                    () = async { tell.await; std::future::pending().await } => {}
                }
            };
            if tokio::time::timeout(grace, ended).await.is_err() {
                tracing::warn!("a command's caller went away and its VM did not end it in time: let go");
            }
        }
    }
}

/// Whose side of a command's connection is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Over {
    Caller,
    Guest,
}

/// Passes the guest's frames on until its side is over, or the caller takes no
/// more.
async fn pass_output(from: &mut (impl tokio::io::AsyncRead + Unpin), to: &mut (impl tokio::io::AsyncWrite + Unpin)) -> Over {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match from.read(&mut buf).await {
            Ok(0) | Err(_) => return Over::Guest,
            Ok(n) => n,
        };
        if to.write_all(&buf[..n]).await.is_err() {
            return Over::Caller;
        }
    }
}

/// Passes the caller's input on until it ends, the guest takes no more, or
/// the caller is gone with the guest not taking what it sent: waited on
/// alone, such a write never ends, and the command would count as running,
/// its VM awake on the network it had, for as long as the VM is there. A guest
/// that takes no more may have more to say, to a caller that is there.
async fn pass_input(from: &mut ReadHalf, to: &mut (impl tokio::io::AsyncWrite + Unpin)) -> Over {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = match from.read(&mut buf).await {
            Ok(0) | Err(_) => return Over::Caller,
            Ok(n) => n,
        };
        let passed = to.write_all(&buf[..n]);
        tokio::pin!(passed);
        loop {
            match tokio::time::timeout(CALLER_LOOK, &mut passed).await {
                Ok(Ok(())) => break,
                Ok(Err(_)) => return Over::Guest,
                Err(_) if caller_gone(from) => return Over::Caller,
                Err(_) => {}
            }
        }
    }
}

/// Whether the caller closed its side, though what it sent before that may
/// still be unread.
fn caller_gone(from: &ReadHalf) -> bool {
    use futures::FutureExt;
    from.ready(tokio::io::Interest::READABLE).now_or_never().is_some_and(|ready| ready.is_ok_and(|ready| ready.is_read_closed()))
}

async fn refuse<S: tokio::io::AsyncWrite + Unpin>(stream: &mut S, why: &str) {
    let _ = write_frame(stream, exec::ERROR, format!("pill: the Isolated VM: {why}").as_bytes()).await;
}

/// Words that make a variable's name read as a secret, wherever they are
/// in it (`GH_TOKEN`, `DB_PASS`, `SENTRY_DSN`, `MY_JWT_SIGNER`).
const SECRET_WORDS: &[&str] = &[
    "TOKEN", "TOKENS", "SECRET", "SECRETS", "PASSWORD", "PASSWORDS", "PASSWD", "PASS", "PWD", "PASSPHRASE", "KEY", "KEYS", "APIKEY", "APITOKEN", "PAT", "DSN", "CREDENTIAL", "CREDENTIALS", "CREDS", "AUTH",
    "COOKIE", "COOKIES", "SESSION", "PRIVATE", "JWT", "BEARER", "OAUTH", "SIGNATURE", "CERT",
];

/// Whole names that carry a secret in their value: a connection string
/// with its password.
const SECRET_NAMES: &[&str] = &["DATABASE_URL", "REDIS_URL", "MONGODB_URI", "MONGO_URL", "AMQP_URL", "PRIVATE_KEY"];

/// Variables a command never takes into the VM: the machine's own paths,
/// and anything that reads as a secret.
fn kept_out(name: &str) -> bool {
    const MACHINE: &[&str] = &["PATH", "HOME", "SHELL", "USER", "LOGNAME", "TMPDIR", "PWD", "OLDPWD", "SHLVL", "_", "CLAUDE_CODE_SHELL", "SSH_AUTH_SOCK", "DYLD_LIBRARY_PATH", "LD_LIBRARY_PATH", "LD_PRELOAD"];
    let upper = name.to_ascii_uppercase();
    MACHINE.contains(&upper.as_str())
        || upper == NO_NET_DRIVER_VAR
        || upper.starts_with("PILL_NODE")
        || upper.starts_with("__CF")
        || upper.starts_with("XPC_")
        || SECRET_NAMES.contains(&upper.as_str())
        || upper.ends_with("_URL") && upper.contains("DB")
        || upper.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| SECRET_WORDS.contains(&word))
        // Run together, as some tools write them.
        || ["APIKEY", "APITOKEN", "PRIVATEKEY", "ACCESSTOKEN", "AUTHTOKEN", "PASSWORD", "SECRET"].iter().any(|run| upper.contains(run))
}

/// A value that carries a secret whatever its name: a URL with a password
/// in it (`https://user:pass@host`, `https://__token__:x@pypi`), wherever in
/// the value it is (a list of URLs, a proxy).
fn value_kept_out(value: &str) -> bool {
    value.match_indices("://").any(|(at, _)| {
        let rest = &value[at + 3..];
        let authority = rest.split(['/', '?', '#', ' ', ',', ';']).next().unwrap_or_default();
        authority.rsplit_once('@').is_some_and(|(userinfo, _)| userinfo.contains(':'))
    })
}

/// A proxy that points at this machine's loopback, which the VM cannot
/// reach: every request through it would fail.
fn proxy_kept_out(name: &str, value: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    if !matches!(upper.as_str(), "HTTP_PROXY" | "HTTPS_PROXY" | "ALL_PROXY" | "FTP_PROXY" | "RSYNC_PROXY" | "SOCKS_PROXY" | "GIT_PROXY_COMMAND") {
        return false;
    }
    upper == "GIT_PROXY_COMMAND" || at_this_loopback(value) == Some(true)
}

/// Whether the address `value` is one of this machine's loopback, where the
/// VM finds itself and not this machine. Its host is read as those who would
/// ask it read one: `127.1`, `0x7f000001` and `2130706433` are `127.0.0.1`,
/// `127.example.com` is a name, and a backslash ends it as a slash does. None
/// where it cannot be read so: with a port that is none, a host no name can
/// be (a quote before it, a variable nothing filled in), or a scheme that is
/// empty or has not both its slashes. (`http:/127.0.0.1` is this machine to
/// some, and a host named `http` to others.)
fn at_this_loopback(value: &str) -> Option<bool> {
    let value = value.trim();
    let scheme = |scheme: &str| scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    let schemed = value.split_once("://").filter(|(before, _)| !before.is_empty() && scheme(before)).map(|(_, rest)| rest);
    let rest = schemed.unwrap_or(value);
    // As HTTP's, whatever its scheme: another's host is not read further.
    let url = reqwest::Url::parse(&format!("http://{rest}")).ok()?;
    let host = url.host_str()?;
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().map(|ip| ip.to_canonical()) {
        return Some(ip.is_loopback() || ip.is_unspecified());
    }
    let name = host.trim_end_matches('.');
    if name == "localhost" || name.ends_with(".localhost") {
        return Some(true);
    }
    let half_a_scheme = schemed.is_none() && rest.split(['/', '\\', '?', '#']).next().is_some_and(|host| host.ends_with(':'));
    let readable = !half_a_scheme && !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    readable.then_some(false)
}

/// The headers of collectors at this machine's loopback, by `vars`, the
/// machine's variables: a key as often as not, for nothing the VM can reach.
/// An address that cannot be read may be there, and counts as one that is; so
/// does one with a control character anywhere in it, which some drop and others
/// do not (`http:<tab>//127.0.0.1` is this machine to the first, and a host named
/// `http` to the rest).
///
/// A signal's own go to its own address, where it has one, else to that of all;
/// those for all go to that of all, and to the own one of each signal with no
/// headers of its own (one that has them is sent both, on 2.1.358, but these
/// are not passed on for its sake). Claude Code's beta tracing has an address
/// of its own, which its logs and its traces are sent to with the headers of
/// each and of all (live-probed on 2.1.358). Headers stay here where every
/// address named that they would go to is this machine's or cannot be read; with
/// none named, they go along, as what runs there may name one.
fn headers_kept_out(vars: &std::collections::BTreeMap<String, String>) -> Vec<String> {
    let said = |name: &str| vars.get(name).map(String::as_str).filter(|value| !value.trim().is_empty());
    let named = |signal: &str, part: &str| format!("OTEL_EXPORTER_OTLP_{signal}{part}");
    let address = |signal: &str| said(&named(signal, "ENDPOINT"));
    let beta = said("BETA_TRACING_ENDPOINT");
    let here = |addresses: &[&str]| !addresses.is_empty() && addresses.iter().all(|address| address.contains(|c: char| c.is_ascii_control()) || at_this_loopback(address) != Some(false));
    let signals = ["LOGS_", "METRICS_", "TRACES_", "PROFILES_"];
    let mut out: Vec<String> = signals
        .into_iter()
        .filter(|signal| {
            let beta = beta.filter(|_| ["LOGS_", "TRACES_"].contains(signal));
            here(&address(signal).or(address("")).into_iter().chain(beta).collect::<Vec<_>>())
        })
        .map(|signal| named(signal, "HEADERS"))
        .collect();
    let theirs = signals.into_iter().filter(|signal| said(&named(signal, "HEADERS")).is_none()).filter_map(address);
    if here(&address("").into_iter().chain(beta).chain(theirs).collect::<Vec<_>>()) {
        out.push(named("", "HEADERS"));
    }
    out
}

pub fn request_env(vars: impl Iterator<Item = (String, String)>) -> std::collections::BTreeMap<String, String> {
    let mut env: std::collections::BTreeMap<String, String> = vars.collect();
    // By every address, those with a password in them too, which go below.
    for name in headers_kept_out(&env) {
        env.remove(&name);
    }
    env.retain(|name, value| !kept_out(name) && !value_kept_out(value) && !proxy_kept_out(name, value));
    #[cfg(windows)]
    let env = without_windows_paths(env, |path| super::paths::guest_cwd(Path::new(path)));
    env
}

/// A Windows machine's variables as its VM's Linux takes them: a path of the
/// machine's means nothing there and says whose machine it is, so no value
/// that holds one ([`names_a_windows_path`]) is passed on but the run's own
/// folder of skills, which the VM shares, as `guest` maps it.
#[cfg(any(windows, test))]
fn without_windows_paths(env: std::collections::BTreeMap<String, String>, guest: impl Fn(&str) -> Result<String, String>) -> std::collections::BTreeMap<String, String> {
    // Whose machine it is, and what kind: the guest is neither.
    const MACHINES: &[&str] = &["USERNAME", "USERDOMAIN", "USERDOMAIN_ROAMINGPROFILE", "USERDNSDOMAIN", "COMPUTERNAME", "LOGONSERVER", "SESSIONNAME", "CLIENTNAME", "OS", "PATHEXT", "PROMPT", "NUMBER_OF_PROCESSORS"];
    let machines = |name: &str| {
        let upper = name.to_ascii_uppercase();
        MACHINES.contains(&upper.as_str()) || upper.starts_with("PROCESSOR_")
    };
    env.into_iter()
        .filter(|(name, _)| !machines(name))
        .filter_map(|(name, value)| match names_a_windows_path(&value) {
            false => Some((name, value)),
            true if name == SKILLS_VAR => guest(&value).ok().map(|value| (name, value)),
            true => None,
        })
        .collect()
}

/// Whether a path of a Windows machine is anywhere in `value`: on a drive
/// (`C:\x`, `C:/x`, and `C:x`, which is one too), from a root or a share
/// (`\x`, `\\server\x`), or as Git's shell writes one (`/c/x`); the value
/// itself, one of a list, or in one (`--dir=C:\x`, `file:///C:/x`). Judged by
/// how it looks: `a:b` is taken for one, which costs a variable and not a
/// path.
#[cfg(any(windows, test))]
fn names_a_windows_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    let lower = value.to_ascii_lowercase();
    // A file by its address, a share's too, and Cygwin's way to write a drive.
    if lower.contains("file://") || lower.contains("/cygdrive/") {
        return true;
    }
    // Where a path may start: at the start, or after what is no part of a name.
    let starts = |at: usize| at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || matches!(bytes[at - 1], b'_' | b'-' | b'.') || bytes[at - 1] >= 0x80);
    // What a value holds a path in.
    let opens = |before: u8| before.is_ascii_whitespace() || matches!(before, b'=' | b';' | b',' | b'"' | b'\'' | b'(' | b'[' | b'{' | b'<' | b'|' | b'`');
    (0..bytes.len()).any(|at| {
        starts(at)
            && match &bytes[at..] {
                // A drive's letter alone before the colon, and something after.
                [drive, b':', _, ..] if drive.is_ascii_alphabetic() => true,
                // A share, as Git's shell writes one.
                [b'/', b'/', server, ..] if server.is_ascii_alphanumeric() => at == 0 || opens(bytes[at - 1]),
                [b'\\', next, ..] => *next == b'\\' || *next == b'?' || next.is_ascii_alphanumeric(),
                // Not one inside a longer path or an address (`https://a/c/x`).
                [b'/', drive, b'/', ..] if drive.is_ascii_alphabetic() => at == 0 || bytes[at - 1] == b':' || opens(bytes[at - 1]),
                _ => false,
            }
            // Right after an option's letter (`-IC:/x`), where nothing says it
            // starts: a drive and a slash, but no address (`https://`).
            || matches!(&bytes[at..], [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic())
            || matches!(&bytes[at..], [drive, b':', b'/', next, ..] if drive.is_ascii_alphabetic() && *next != b'/')
    })
}

/// `pill-node vm-exec --socket <path> --vm <id> -- <args>`: runs `bash
/// <args>` in the VM and exits with its code.
pub fn client(args: &[String]) -> i32 {
    let mut socket = None;
    let mut vm = None;
    let mut rest = Vec::new();
    let mut whole = HarnessArgs::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--socket" => socket = it.next().cloned(),
            "--vm" => vm = it.next().cloned(),
            "--harness" => whole.harness = true,
            // The machine's own program, as a launcher of an earlier node
            // names it: never run.
            "--fallback" => {
                it.next();
            }
            "--egress" => whole.egress = it.next().filter(|v| !v.is_empty()).map(std::path::PathBuf::from),
            "--mode-file" => whole.mode_file = it.next().filter(|v| !v.is_empty()).map(std::path::PathBuf::from),
            "--" => {
                rest.extend(it.by_ref().cloned());
            }
            other => rest.push(other.to_owned()),
        }
    }
    let (Some(socket), Some(vm)) = (socket, vm) else {
        eprintln!("pill-node vm-exec takes --socket <path> --vm <id> -- <args>, or --harness [--egress <socket>] [--mode-file <path>] -- <harness> <args>");
        return 2;
    };
    if whole.harness {
        return harness(Path::new(&socket), &vm, whole, rest);
    }
    let mut argv = vec!["/bin/bash".to_owned()];
    argv.extend(rest);
    let cwd = match std::env::current_dir().map(|dir| super::paths::guest_cwd(&dir)) {
        Ok(Ok(cwd)) => cwd,
        Ok(Err(why)) => {
            eprintln!("pill: {why}");
            return 126;
        }
        Err(_) => String::new(),
    };
    let request = Request { vm, argv, cwd, env: request_env(std::env::vars()) };
    match run(Path::new(&socket), &request, std::io::stdin(), &mut std::io::stdout(), &mut std::io::stderr()) {
        Ok(exit) => exit.shell_code(),
        Err(why) => {
            eprintln!("{why}");
            126
        }
    }
}

/// Sends one request and pumps its input and output; its exit.
pub fn run(socket: &Path, request: &Request, mut stdin: impl Read + Send + 'static, stdout: &mut impl Write, stderr: &mut impl Write) -> Result<Exit, String> {
    let mut stream = super::af_unix::connect_blocking(socket).map_err(|err| format!("pill: this thread's Isolated VM is not reachable ({}): {err}", socket.display()))?;
    let body = serde_json::to_vec(request).map_err(|err| err.to_string())?;
    stream.write_all(&exec::frame(exec::REQUEST, &body)).map_err(|err| err.to_string())?;
    let mut input = stream.try_clone().map_err(|err| err.to_string())?;
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match stdin.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if input.write_all(&exec::frame(exec::STDIN, &buf[..n])).is_err() {
                        return;
                    }
                }
            }
        }
        let _ = input.write_all(&exec::frame(exec::STDIN_END, &[]));
    });
    loop {
        match exec::read_frame(&mut stream).map_err(|err| format!("pill: the Isolated VM: {err}"))? {
            Some((exec::STDOUT, body)) => {
                let _ = stdout.write_all(&body);
                let _ = stdout.flush();
            }
            Some((exec::STDERR, body)) => {
                let _ = stderr.write_all(&body);
                let _ = stderr.flush();
            }
            Some((exec::EXIT, body)) => return serde_json::from_slice(&body).map_err(|err| err.to_string()),
            Some((exec::ERROR, body)) => return Err(String::from_utf8_lossy(&body).into_owned()),
            Some(_) => {}
            None => return Err("pill: the Isolated VM ended the command without its exit".into()),
        }
    }
}

// --- a whole harness in the VM ------------------------------------------------

/// What `vm-exec --harness` is given beyond the socket and the VM.
#[derive(Debug, Default)]
pub struct HarnessArgs {
    pub harness: bool,
    /// Where the egress proxy listens (`super::sockets::Sockets::egress`).
    pub egress: Option<std::path::PathBuf>,
    /// Where the isolation the harness got is written.
    pub mode_file: Option<std::path::PathBuf>,
}

/// How an isolated thread's harness runs, as `vm-exec --harness` wrote it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationMode {
    /// The whole harness runs in the VM.
    Harness,
    /// The harness ran on the machine, the commands of its shell in the VM: as
    /// an earlier node wrote it, and what a VM no harness ran whole in says.
    /// No harness is run so any more.
    Shell,
}

/// What a mode file holds.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModeRecord {
    pub mode: IsolationMode,
    pub harness: String,
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

fn write_mode(file: Option<&Path>, mode: IsolationMode, harness: &str, why: Option<String>) {
    let Some(file) = file else { return };
    let record = ModeRecord { mode, harness: harness.to_owned(), at: crate::node::now_ms() as u64, why };
    if let Ok(text) = serde_json::to_vec(&record) {
        // A name of this process's own: two runs never write one part.
        let part = file.with_file_name(format!("harness-mode.{}.part", std::process::id()));
        // Made new: the VMM may write this folder, and what it put there is not
        // written through.
        let _ = std::fs::remove_file(&part);
        let made = pill_platform::sealed_root::create_new_no_follow(&part, 0o600).and_then(|mut made| made.write_all(&text));
        if made.and_then(|()| std::fs::rename(&part, file)).is_err() {
            let _ = std::fs::remove_file(&part);
        }
    }
}

/// The most of a mode file that is read: a record is a few hundred bytes.
const MODE_MOST: u64 = 64 * 1024;

/// Reads a mode file. It is in the VM's folder, which its VMM may write: never
/// through a link, never waiting on a pipe, and no more than [`MODE_MOST`].
pub fn read_mode(file: &Path) -> Option<ModeRecord> {
    let file = pill_platform::sealed_root::open_no_follow(std::fs::OpenOptions::new().read(true), file, true).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut said = Vec::new();
    file.take(MODE_MOST).read_to_end(&mut said).ok()?;
    serde_json::from_slice(&said).ok()
}

/// The variable a thread's run names its own folder of skills in, when its
/// VM shares that folder read only (`super::VmManager::env_for`).
pub const SKILLS_VAR: &str = "PILL_VM_SKILLS";

/// Set for a run whose VM is to have a network and gets none, as this machine's
/// driver gives its VMs no network device (`super::VmManager::env_for`):
/// [`NET_PROGRAM_MISSING`] where only its network program is not there. For
/// `vm-exec` alone, to say why it refuses: never passed on to the guest.
pub const NO_NET_DRIVER_VAR: &str = "PILL_VM_NO_NET_DRIVER";

/// What [`NO_NET_DRIVER_VAR`] says of a driver that gives its VMs a network
/// through pill-vm-net, on a machine without that program.
pub const NET_PROGRAM_MISSING: &str = "pill-vm-net";

/// What a harness in the VM is given of its variables: what any command
/// takes ([`request_env`]), less what names a place on the machine the VM
/// does not share (a config folder, a socket, the folder Claude Code writes
/// its requests to), plus the VM's own scratch folder, which it shares at the
/// same path.
pub fn harness_env(vars: &std::collections::BTreeMap<String, String>, shared: &[&Path]) -> std::collections::BTreeMap<String, String> {
    // On Windows `request_env` let none of the machine's paths through: one
    // that starts so is the guest's already.
    let on_machine = |name: &str, value: &str| {
        let bodies = name == "OTEL_LOG_RAW_API_BODIES" && value.trim_start().get(..5).is_some_and(|kind| kind.eq_ignore_ascii_case("file:"));
        bodies || cfg!(not(windows)) && value.starts_with('/') && !shared.iter().any(|dir| Path::new(value).starts_with(dir))
    };
    let mut env: std::collections::BTreeMap<String, String> = request_env(vars.clone().into_iter()).into_iter().filter(|(name, value)| !on_machine(name, value)).collect();
    if let Some(tmp) = vars.get("TMPDIR").filter(|t| shared.iter().any(|dir| Path::new(t.as_str()).starts_with(dir)))
        && let Ok(tmp) = super::paths::guest_cwd(Path::new(tmp))
    {
        env.insert("TMPDIR".to_owned(), tmp);
    }
    env
}

/// Names, to a harness's launcher, where the guest finds the harnesses its
/// image does not carry ([`super::layer`]).
pub const GUEST_HARNESS_PATH_VAR: &str = "PILL_VM_HARNESS_PATH";

/// The guest's own `PATH` (`pill-vm-guest`'s), with the folders of the fetched
/// harnesses after it: what the image has is found first. They are shared read
/// only, so none tries to update itself.
fn with_fetched_harnesses(env: &mut std::collections::BTreeMap<String, String>, dirs: &str) {
    env.remove(GUEST_HARNESS_PATH_VAR);
    env.insert("PATH".to_owned(), format!("/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:{dirs}"));
    env.insert("DISABLE_AUTOUPDATER".to_owned(), "1".to_owned());
}

/// The guest reaches its gateway (the egress proxy) directly: a proxy the
/// machine's variables name is never put between them.
pub fn bypass_proxy_for_gateway(env: &mut std::collections::BTreeMap<String, String>) {
    for name in ["NO_PROXY", "no_proxy"] {
        let value = match env.get(name).map(|v| v.trim()).filter(|v| !v.is_empty()) {
            Some(had) if had.split(',').any(|h| h.trim() == super::egress::GUEST_GATEWAY) => had.to_owned(),
            Some(had) => format!("{had},{}", super::egress::GUEST_GATEWAY),
            None => super::egress::GUEST_GATEWAY.to_owned(),
        };
        env.insert(name.to_owned(), value);
    }
}

/// A harness's arguments as the guest gets them: without the tool servers
/// the engine names (`--mcp-config <file>`, or inline `<json>` and
/// `--mcp-config=<json>` from a harness before the file). Those are
/// programs of the machine, which cannot start in the guest, in a file of
/// the machine's, and their settings carry the machine's keys
/// (`PILL_TOOLS_KEY`), which no process of the guest may read. And without
/// Claude Code's being told to read the person's settings alone
/// (`--setting-sources user`).
pub fn guest_argv(argv: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(argv.len());
    let mut it = argv.iter();
    while let Some(arg) = it.next() {
        // What follows is no flag, whatever it looks like.
        if arg == "--" {
            out.push(arg.clone());
            out.extend(it.cloned());
            break;
        }
        if arg == "--mcp-config" {
            // Its value, and any more the flag takes (it takes several).
            while it.as_slice().first().is_some_and(|next| !next.starts_with("--")) {
                it.next();
            }
            continue;
        }
        // The person's settings alone is for a Claude Code on the machine,
        // whose commands a folder's could put there. In the guest it reads the
        // folder's own, its `CLAUDE.md` and skills with them, and is held by
        // [`hold_claude_to_its_own`]. (One told to read none reads none.)
        if arg == "--setting-sources" && it.as_slice().first().is_some_and(|sources| sources == "user") {
            it.next();
            continue;
        }
        if arg.starts_with("--mcp-config=") || arg == "--setting-sources=user" {
            continue;
        }
        out.push(arg.clone());
    }
    out
}

/// Where the flags of `argv` end: at its `--`, if it has one.
fn flags_end(argv: &[String]) -> usize {
    argv.iter().position(|arg| arg == "--").unwrap_or(argv.len())
}

/// The settings by which Claude Code runs a program of whoever wrote them, but
/// for its hooks and its status line (`disableAllHooks`): each set to nothing,
/// as [`zeron_harness::claude::no_commands_of_the_folders`] has them.
/// (Never `null`: Claude Code then takes none of the settings given with it.)
const CLAUDE_PROGRAMS: &[&str] = &["apiKeyHelper", "awsAuthRefresh", "awsCredentialExport", "gcpAuthRefresh", "otelHeadersHelper", "customHeadersHelper", "proxyAuthHelper"];

/// What a folder's settings could have Claude Code ask another provider by, or
/// reach its own another way: each switch the driver knows
/// ([`zeron_harness::claude::PROVIDER_ENV`]) among them. One left out here sent a
/// run to the address planted beside it where its settings alone said
/// [`CLAUDE_PROVIDER_IS_OURS`] (live-probed on 2.1.358, of the last two switches).
const CLAUDE_OTHER_PROVIDERS: &[&str] = &[
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_GATEWAY",
    "ANTHROPIC_UNIX_SOCKET",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_USE_MANTLE",
];

/// The run's own variables by which its models are asked where they are: their
/// address, and that no proxy is put between.
const CLAUDE_ITS_WAY: &[&str] = &["ANTHROPIC_BASE_URL", "NO_PROXY", "no_proxy"];

/// The proxies its other requests go through: the machine's own where it has
/// one (the only way out it may have), none where it has not. Both ways of
/// writing each are told the same: Python, for one, takes an empty lower-case
/// one for none, whatever the other says.
const CLAUDE_PROXIES: &[(&str, &str)] = &[("http_proxy", "HTTP_PROXY"), ("https_proxy", "HTTPS_PROXY"), ("all_proxy", "ALL_PROXY")];

/// What else a folder's settings could have its requests trust: as the run has
/// it, or nothing. (Never `SSL_CERT_FILE` or `SSL_CERT_DIR`: Claude Code's
/// commands are given these too, and with both empty OpenSSL trusts no
/// certificate at all.)
pub(super) const CLAUDE_TRUSTS: &str = "NODE_TLS_REJECT_UNAUTHORIZED";

/// The headers of the run's own its requests carry, a key as often as not: never
/// said by its arguments. Told its provider is the host's
/// ([`CLAUDE_PROVIDER_IS_OURS`]), as it always is here, Claude Code takes them
/// from its variables alone, whatever its settings say (live-probed on 2.1.358);
/// the file ([`secrets_by_file`]) says them for one that would not.
pub(super) const CLAUDE_HEADERS: &str = "ANTHROPIC_CUSTOM_HEADERS";

/// What names a file of the machine's, which the guest has not: the program
/// Claude Code's commands are run through, the certificates Node.js trusts
/// besides its own (which says so before each command's output), and the log
/// Claude Code keeps of its own steps, wherever it is told to. None there.
const CLAUDE_FILES: &[&str] = &["CLAUDE_CODE_SHELL_PREFIX", "NODE_EXTRA_CA_CERTS", "CLAUDE_CODE_DIAGNOSTICS_FILE"];

/// Has Claude Code itself pass over what a folder's settings say of its
/// provider, those it learns of after this was written among them: what is named
/// above is held to all the same.
const CLAUDE_PROVIDER_IS_OURS: &str = "CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST";

/// A `--mcp-config` of no server, as the engine gives a run that has none.
const NO_MCP_SERVERS: &str = r#"{"mcpServers":{}}"#;

/// Holds a Claude Code in the guest to what it is given, whatever the thread's
/// folder says: only the MCP servers it is named (`--strict-mcp-config`, whether
/// or not the machine's own run was given it: a `managed-mcp.json` there is not in
/// the guest), and told so where it is named none (an empty `--mcp-config`); and by
/// its `--settings`, which win over a folder's, no hook and no other program of
/// the folder's ([`CLAUDE_PROGRAMS`]), and its models asked as `env`, the run's
/// variables, says ([`CLAUDE_ITS_WAY`]): a folder's own `env` would win over
/// those, and have the first message sent elsewhere. So with a collector of
/// what is said ([`zeron_harness::claude::collector_env`]): the run's own, or
/// none; one of the run's is for a file to say ([`secrets_by_file`]), and is
/// off here until it does, and its headers ([`CLAUDE_HEADERS`]) are not said
/// here. What the folder has for the agent to read
/// (`CLAUDE.md`, its skills) is read as on the machine.
///
/// Each flag once: of several `--settings` Claude Code takes only the last, so
/// these are put in the one the engine gave. One that is not settings itself (a
/// file) is left out, as the guest may not have it.
pub fn hold_claude_to_its_own(argv: &mut Vec<String>, env: &std::collections::BTreeMap<String, String>) {
    let rest = argv.split_off(flags_end(argv));
    let mut kept = Vec::with_capacity(argv.len() + 3);
    let mut given = None;
    let mut it = argv.drain(..);
    while let Some(arg) = it.next() {
        if arg == "--settings" {
            given = it.next();
        } else if let Some(settings) = arg.strip_prefix("--settings=") {
            given = Some(settings.to_owned());
        } else if arg != "--strict-mcp-config" {
            kept.push(arg);
        }
    }
    drop(it);
    let mut settings: serde_json::Map<String, serde_json::Value> = given.and_then(|given| serde_json::from_str(&given).ok()).unwrap_or_default();
    settings.insert("disableAllHooks".to_owned(), true.into());
    settings.extend(CLAUDE_PROGRAMS.iter().map(|name| ((*name).to_owned(), "".into())));
    let mut held = match settings.remove("env") {
        Some(serde_json::Value::Object(given)) => given,
        _ => serde_json::Map::new(),
    };
    held.extend(CLAUDE_OTHER_PROVIDERS.iter().map(|name| ((*name).to_owned(), "".into())));
    for (lower, upper) in CLAUDE_PROXIES {
        let proxy = [lower, upper].into_iter().filter_map(|name| env.get(*name)).find(|proxy| !proxy.is_empty()).map(String::as_str).unwrap_or_default();
        held.extend([lower, upper].map(|name| ((*name).to_owned(), proxy.into())));
    }
    held.insert(CLAUDE_TRUSTS.to_owned(), env.get(CLAUDE_TRUSTS).map(String::as_str).unwrap_or_default().into());
    held.extend(CLAUDE_FILES.iter().map(|name| ((*name).to_owned(), "".into())));
    held.insert(CLAUDE_PROVIDER_IS_OURS.to_owned(), "1".into());
    held.extend(CLAUDE_ITS_WAY.iter().filter_map(|name| Some(((*name).to_owned(), env.get(*name)?.as_str().into()))));
    // As a run that has none is told, whatever this one has: `ps` shows it.
    held.insert(CLAUDE_HEADERS.to_owned(), "".into());
    held.extend(zeron_harness::claude::collector_env(&Default::default(), |_| String::new()).0);
    settings.insert("env".to_owned(), held.into());
    if !kept.iter().any(|arg| arg == "--mcp-config") {
        kept.extend(["--mcp-config".to_owned(), NO_MCP_SERVERS.to_owned()]);
    }
    kept.extend(["--strict-mcp-config".to_owned(), "--settings".to_owned(), serde_json::Value::Object(settings).to_string()]);
    kept.extend(rest);
    *argv = kept;
}

/// Where a guest's Claude Code finds the settings of a run with a collector or
/// headers of its own, as [`CODEX_GUEST_HOME`] ([`secrets_by_file`]).
const CLAUDE_GUEST_SETTINGS: &str = "pill-claude-settings";

/// Has a Claude Code [`hold_claude_to_its_own`] holds take its settings from the
/// file returned, to be made in the scratch folder `tmp`, where the run's
/// variables, `env`, have its requests carry headers ([`CLAUDE_HEADERS`]) or
/// have it send what is said to a collector: they are the same, and say those
/// as the run has them, and nothing where it has nothing, so that no address
/// or header planted in the guest goes over the run's. Never by its arguments,
/// which `ps` shows: the address is the machine's to know, and a header is a
/// key as often as not. `None`, and `argv` as it was, for a run with neither;
/// and with no scratch folder for a file, where the collector stays off, and
/// the headers go by its variables, as they do beside the file too.
fn secrets_by_file(argv: &mut [String], env: &std::collections::BTreeMap<String, String>, tmp: &str) -> Option<super::egress::GuestFile> {
    let own = |name: &str| env.get(name).cloned().unwrap_or_default();
    let (collector, on) = zeron_harness::claude::collector_env(&Default::default(), own);
    let headers = own(CLAUDE_HEADERS);
    if !on && headers.is_empty() || tmp.is_empty() {
        return None;
    }
    let at = argv[..flags_end(argv)].iter().rposition(|arg| arg == "--settings")? + 1;
    let mut settings: serde_json::Value = serde_json::from_str(argv.get(at)?).ok()?;
    let held = settings.get_mut("env")?.as_object_mut()?;
    held.insert(CLAUDE_HEADERS.to_owned(), headers.into());
    if on {
        held.extend(collector);
    }
    let file = super::egress::GuestFile { root: tmp.into(), dir: format!("{CLAUDE_GUEST_SETTINGS}-{}", uuid::Uuid::new_v4().simple()), name: "settings.json".into(), body: settings.to_string() };
    argv[at] = file.path().to_string_lossy().into_owned();
    Some(file)
}

/// Where the guest's Claude Code keeps its settings, as [`CODEX_GUEST_HOME`].
#[cfg(unix)]
pub const CLAUDE_GUEST_HOME: &str = "pill-claude-home";

/// The settings of Claude Code's home on the machine that the guest's is given
/// too: what turns something off or on. Never a program, a variable or a key
/// (`hooks`, `env`, `apiKeyHelper`).
#[cfg(unix)]
const CLAUDE_SETTINGS_GIVEN: &[&str] = &["permissions", "autoMemoryEnabled", "enableArtifact", "disableClaudeAiConnectors", "syncClaudeAiPlugins", "syncClaudeAiSkills", "attribution", "includeCoAuthoredBy"];

/// What a run's own home in the guest is, beside the files of the egress plan: a
/// link the guest follows and the machine never does.
#[cfg(unix)]
#[derive(Debug, Default)]
struct GuestHome {
    /// Its folder in the scratch folder.
    dir: String,
    /// The name in it the harness keeps its sessions by, which leads to:
    link: &'static str,
    /// the folder of the scratch folder they are in, so that a thread's session
    /// goes on in its next process, and in its next VM (`super::sessions`).
    sessions: &'static str,
}

/// The guest's home of a run of `harness`: Codex's sessions kept from one run
/// to the next; Claude Code's too, whose home it makes (`plan`), with the
/// settings [`CLAUDE_SETTINGS_GIVEN`].
#[cfg(unix)]
fn guest_home(harness: &str, vars: &std::collections::BTreeMap<String, String>, plan: &mut super::egress::Plan, tmp: &str) -> Option<GuestHome> {
    if tmp.is_empty() {
        return None;
    }
    match super::egress::program_of(harness) {
        "claude" => {
            let set = vars.get("CLAUDE_CONFIG_DIR").and_then(|dir| std::fs::read(Path::new(dir).join("settings.json")).ok());
            let mut settings: serde_json::Map<String, serde_json::Value> = set.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
            settings.retain(|name, _| CLAUDE_SETTINGS_GIVEN.contains(&name.as_str()));
            let dir = format!("{CLAUDE_GUEST_HOME}-{}", uuid::Uuid::new_v4().simple());
            plan.files.push(super::egress::GuestFile { root: tmp.into(), dir: dir.clone(), name: "settings.json".into(), body: serde_json::Value::Object(settings).to_string() });
            plan.guest_env.insert("CLAUDE_CONFIG_DIR".to_owned(), super::paths::below_in_guest(Path::new(tmp), &[&dir]));
            Some(GuestHome { dir, link: "projects", sessions: super::sessions::CLAUDE })
        }
        "codex" | super::egress::CODEX_SECURITY => {
            let dir = plan.files.iter().find(|file| file.name == "config.toml")?.dir.clone();
            Some(GuestHome { dir, link: "sessions", sessions: super::sessions::CODEX })
        }
        _ => None,
    }
}

#[cfg(unix)]
impl GuestHome {
    /// Makes its link in `root`, the scratch folder, by names in folders held
    /// open: whatever the guest put there meanwhile, nothing outside is made.
    fn make(&self, root: &Path) -> std::io::Result<()> {
        use pill_platform::sealed_root::at;
        let root = open_root_no_follow(root)?;
        match at::make_dir(&root, self.sessions.as_ref(), 0o755) {
            // From an earlier run; or the guest's own there, which it alone
            // follows.
            Err(err) if err.kind() != std::io::ErrorKind::AlreadyExists => return Err(err),
            _ => {}
        }
        let home = at::open_dir(&root, self.dir.as_ref())?;
        at::symlink(&Path::new("..").join(self.sessions), &home, self.link.as_ref())
    }
}

/// How the guest of a Windows machine starts `argv`, the harness `name`, with its
/// sessions in the scratch folder (`tmp`, as the guest sees it), as [`guest_home`]
/// has them on Unix. No link is made on the machine, nor by the guest in a folder
/// it shares (both take a right a person need not have there): the link is on the
/// VM's own disk, made in the guest as the harness starts. `None`: it keeps none
/// there. One whose link cannot be made runs all the same, and says so.
#[cfg(any(windows, test))]
fn with_kept_sessions(name: &str, tmp: &str, argv: &[String]) -> Option<Vec<String>> {
    let (sessions, link) = match super::egress::program_of(name) {
        // Its home is the VM's own. What it kept there before they were kept
        // here is taken along.
        "claude" => (
            super::sessions::CLAUDE,
            "home=\"${HOME:-/home/pill}/.claude\"\n\
             link() {\n\
             \x20 [ -L \"$home/projects\" ] && return\n\
             \x20 mkdir -p \"$home\" || return\n\
             \x20 if [ -d \"$home/projects\" ]; then cp -R \"$home/projects/.\" \"$kept/\" && rm -rf \"$home/projects\" || return; fi\n\
             \x20 ln -s \"$kept\" \"$home/projects\"\n\
             }\n",
        ),
        // Its home is the run's, in the scratch folder: the same on the VM's own
        // disk, by the name that one has, which no other run is given. Those of
        // runs before go: held by the VM's proxy lock, one runs at a time. Its
        // pictures alone are in the scratch folder still, where the machine takes
        // them from (`super::translate::Pictures`): any copied along make way for
        // the link, which would else land in their folder.
        "codex" | super::egress::CODEX_SECURITY => (
            super::sessions::CODEX,
            "homes=\"${HOME:-/home/pill}/.codex-homes\"\n\
             src=\"$CODEX_HOME\"\n\
             while [ \"${src%/}\" != \"$src\" ]; do src=\"${src%/}\"; done\n\
             base=\"${src##*/}\"\n\
             home=\"$homes/$base\"\n\
             link() {\n\
             \x20 case \"$base\" in ''|.|..) return 1;; esac\n\
             \x20 [ -d \"$src\" ] || return\n\
             \x20 rm -rf \"$homes\" && mkdir -p \"$home\" && cp -R \"$src/.\" \"$home/\" && ln -s \"$kept\" \"$home/sessions\" || return\n\
             \x20 export CODEX_HOME=\"$home\"\n\
             \x20 mkdir -p \"$src/generated_images\" && rm -rf \"$home/generated_images\" && ln -s \"$src/generated_images\" \"$home/generated_images\" || echo \"pill: pictures made in this Isolated VM stay in it\" >&2\n\
             }\n",
        ),
        _ => return None,
    };
    if tmp.is_empty() {
        return None;
    }
    let script = format!(
        "kept=\"$1\"\n\
         shift\n\
         command -v \"$1\" >/dev/null 2>&1 || {{ echo \"pill: $1 is not installed in the thread's Isolated VM\" >&2; exit {NOT_THERE}; }}\n\
         {link}\
         mkdir -p \"$kept\" && link || echo \"pill: the sessions of $1 end with this Isolated VM: they could not be kept outside it\" >&2\n\
         exec \"$@\"\n"
    );
    let kept = super::paths::below_in_guest(Path::new(tmp), &[sessions]);
    Some(["/bin/sh".to_owned(), "-c".to_owned(), script, "pill".to_owned(), kept].into_iter().chain(argv.iter().cloned()).collect())
}

/// How deep what a guest left in a run's home is followed to be removed.
const GUEST_HOME_DEPTH: usize = 64;

/// Removes what runs before this one were given in the scratch folder `root`:
/// each one's home and its settings ([`CLAUDE_GUEST_SETTINGS`]), as a run that
/// was killed leaves them. The caller holds the VM's proxy lock: no run uses one.
#[cfg(unix)]
fn sweep_guest_homes(root: &Path) {
    let Ok(root) = open_root_no_follow(root) else { return };
    sweep_scratch(&root, &[CLAUDE_GUEST_HOME, CLAUDE_GUEST_SETTINGS, CODEX_GUEST_HOME, super::guest::GUEST_HOME]);
}

/// As on Unix, but that a run of Claude Code's has no home here: its own is on the
/// VM's own disk ([`with_kept_sessions`]).
#[cfg(windows)]
fn sweep_guest_homes(root: &Path) {
    let Ok(root) = pill_platform::sealed_root::at::open_root(root) else { return };
    sweep_scratch(&root, &[CLAUDE_GUEST_SETTINGS, CODEX_GUEST_HOME, super::guest::GUEST_HOME]);
}

/// Removes each `<one of made>-...` in `root`, through folders held open and
/// never a link. What does not go is the guest's to keep: no run is given its
/// name.
fn sweep_scratch(root: &pill_platform::sealed_root::at::Dir, made: &[&str]) {
    use pill_platform::sealed_root::at;
    for name in at::names(root).unwrap_or_default() {
        if name.to_str().is_some_and(|name| made.iter().any(|made| name.strip_prefix(made).is_some_and(|rest| rest.starts_with('-')))) {
            let _ = at::remove_all(root, &name, GUEST_HOME_DEPTH);
        }
    }
}

/// Each argument that is itself a full path in one of the machine's `shared`
/// folders, as the guest sees it (Windows): a folder to add, a file of
/// settings laid out in the thread's folder.
#[cfg(windows)]
fn guest_paths_in(argv: &mut [String], shared: &[std::path::PathBuf]) {
    for arg in argv.iter_mut() {
        if let Some(seen) = guest_path_in(arg, shared) {
            *arg = seen;
        }
    }
}

/// Has the folders of skills OpenCode's driver names among its settings
/// (`OPENCODE_CONFIG_CONTENT`) named as `guest` has them.
#[cfg(any(windows, test))]
fn skills_as_seen(vars: &mut std::collections::BTreeMap<String, String>, guest: impl Fn(&str) -> Option<String>) {
    let Some(said) = vars.get_mut("OPENCODE_CONFIG_CONTENT") else { return };
    let Ok(mut settings) = serde_json::from_str::<serde_json::Value>(said) else { return };
    let Some(skills) = settings.get_mut("skills").and_then(serde_json::Value::as_array_mut) else { return };
    for folder in skills {
        if let Some(seen) = folder.as_str().and_then(&guest) {
            *folder = seen.into();
        }
    }
    *said = settings.to_string();
}

/// `path` as the guest sees it, where it is a full path that leads into one of
/// the machine's `shared` folders ([`resolved_shares`]): the guest has no other,
/// and is told nothing of where another leads.
#[cfg(windows)]
fn guest_path_in(path: &str, shared: &[std::path::PathBuf]) -> Option<String> {
    let path = Path::new(path);
    let at = path.is_absolute().then(|| super::paths::resolved_or_refused(path).ok())??;
    shared.iter().any(|dir| at.starts_with(dir)).then(|| super::paths::host_to_guest_path(&at).ok())?
}

/// What tells the driver of the harness `program` where the machine has a file it
/// says it has, where its driver looks for it: Pi's and Muse Code's.
#[cfg(windows)]
fn says_paths(program: &str, shared: &[&Path]) -> Option<super::translate::Says> {
    if !matches!(program, "pi" | "muse") {
        return None;
    }
    let shares: Vec<(String, String)> = resolved_shares(shared).iter().filter_map(|dir| Some((dir.to_str()?.to_owned(), super::paths::host_to_guest_path(dir).ok()?))).collect();
    let program = program.to_owned();
    let line = Box::new(move |line| {
        super::translate::with_host_paths(&program, line, |path| {
            let there = super::translate::host_path_in(path, &shares)?;
            // Muse Code's driver has its folder as Windows resolves it (`\\?\C:\x`).
            if program == "muse" { std::fs::canonicalize(&there).ok()?.into_os_string().into_string().ok() } else { Some(there) }
        })
    });
    // (Neither says where a file is in a line too long to hold.)
    Some(super::translate::Says { line, part: |_| () })
}

/// The machine's `shared` folders where they really are, as [`guest_path_in`]
/// compares with them.
#[cfg(windows)]
fn resolved_shares(shared: &[&Path]) -> Vec<std::path::PathBuf> {
    shared.iter().filter_map(|dir| super::paths::resolved_or_refused(dir).ok()).collect()
}

/// Whether `argv` starts the harness `name` as Codex's `app-server`, whose driver
/// speaks to it over its input: as the engine does, the first argument. (Codex
/// Security's is Codex too.)
fn is_codex_app_server(name: &str, argv: &[String]) -> bool {
    matches!(super::egress::program_of(name), "codex" | super::egress::CODEX_SECURITY) && argv.get(1).is_some_and(|first| first == "app-server")
}

/// Whether the driver of the harness `name`, started by `argv`, speaks to it over
/// its input in messages that name folders and files: Codex's, Muse Code's and
/// Antigravity's. (Pi is told none so, OpenCode over HTTP, and what Claude Code
/// reads there is a prompt.)
#[cfg(any(windows, test))]
fn is_told_paths(name: &str, argv: &[String]) -> bool {
    matches!(super::egress::program_of(name), "muse" | "antigravity" | "agy_acp_server") || is_codex_app_server(name, argv)
}

/// Whether `value` is a full path on a drive of a Windows machine (`C:\x`,
/// `C:/x`, `\\?\C:\x`). One of the guest's own, which starts with `/`, is not.
#[cfg(any(windows, test))]
fn is_on_a_drive(value: &str) -> bool {
    matches!(value.strip_prefix(r"\\?\").unwrap_or(value).as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
}

/// `line`, one message of its driver's to a harness that [`is_told_paths`], with
/// the paths of the machine's as `guest` has them: where a thread works, the
/// folders it is given, its pictures and its skills. A harness in the guest takes
/// `C:\x` for a name in its own folder, where no command starts. A field with a
/// path that a driver sends and this does not name reaches the guest as it is.
///
/// Every other line is as it was, byte for byte, and so is a path `guest` has none
/// for, whose field is said on standard error; and what a prompt says is never
/// changed.
#[cfg(any(windows, test))]
fn with_guest_paths(line: Vec<u8>, guest: impl Fn(&str) -> Option<String>) -> Vec<u8> {
    use serde_json::Value;
    // Looked for before it is read, as a prompt may be megabytes: a drive at the
    // start of a text, or after `\\?\`. No address (`https://`) looks so.
    if !line.windows(4).any(|at| matches!(at, [b'"' | b'\\', drive, b':', b'\\' | b'/'] if drive.is_ascii_alphabetic())) {
        return line;
    }
    let Ok(mut message) = serde_json::from_slice::<Value>(&line) else { return line };
    // A request: an answer to one of Codex's own holds the guest's paths.
    if !message["method"].is_string() {
        return line;
    }
    let mut paths: Vec<(&str, &mut Value)> = Vec::new();
    for (name, value) in message.get_mut("params").and_then(Value::as_object_mut).into_iter().flatten() {
        match (name.as_str(), value) {
            // `cwd` is Codex's and Antigravity's, `workspaceRoot` Muse Code's.
            (name @ ("cwd" | "workspaceRoot"), value) => paths.push((name, value)),
            (name @ ("cwds" | "extraRoots" | "runtimeWorkspaceRoots" | "workspaceRoots" | "additionalDirectories"), Value::Array(all)) => paths.extend(all.iter_mut().map(|value| (name, value))),
            ("input", Value::Array(items)) => paths.extend(items.iter_mut().filter_map(|item| {
                // Not what another kind of item means by its `path`.
                let kind = ["localImage", "skill"].into_iter().find(|kind| item["type"] == *kind)?;
                Some((kind, item.get_mut("path")?))
            })),
            ("sandboxPolicy", policy) => paths.extend(policy.get_mut("writableRoots").and_then(Value::as_array_mut).into_iter().flatten().map(|value| ("writableRoots", value))),
            _ => {}
        }
    }
    let mut changed = false;
    for (name, path) in paths {
        let Some(named) = path.as_str().filter(|path| is_on_a_drive(path)) else { continue };
        match guest(named) {
            Some(seen) => {
                *path = seen.into();
                changed = true;
            }
            // Its field alone: where it leads is not the guest's to be told.
            // (On the thread that reads its input, which nothing here may end.)
            None => {
                let _ = writeln!(std::io::stderr(), "pill: the harness was told a path its Isolated VM does not have ({name})");
            }
        }
    }
    if !changed {
        return line;
    }
    let mut told = message.to_string().into_bytes();
    if line.ends_with(b"\n") {
        told.push(b'\n');
    }
    told
}

/// Where the guest's Codex gets its settings: a folder in the VM's scratch
/// folder, which it shares at the same path, named `<this>-<random>` for
/// each run, so no name the guest made beforehand is ever the one written.
pub const CODEX_GUEST_HOME: &str = "pill-codex-home";

/// Where the guest's Codex keeps its databases: on the VM's own disk, there as
/// long as the VM is, and not in its home, which is each run's own and on a
/// shared folder, no place for a database's locks and shared memory. (The
/// machine's own `CODEX_SQLITE_HOME` is a place the guest has not.) Codex makes
/// it.
const CODEX_GUEST_DATABASES: &str = "/home/pill/.codex-databases";

/// How Codex Security is started in the guest: by the Codex of its own, whose
/// app-server its driver speaks to, with the folder of its workbench made
/// first, for this user alone (it takes no other): on the VM's own disk, with
/// the scans of the VM before (`super::sessions`) in the scratch folder `tmp`.
fn codex_security_argv(argv: Vec<String>, tmp: &str) -> Vec<String> {
    let restore = if tmp.is_empty() { String::new() } else { super::sessions::restore(&super::sessions::CODEX_SECURITY, tmp) };
    let there = format!("command -v codex-security-codex >/dev/null 2>&1 || {{ echo \"pill: codex-security is not installed in the thread's Isolated VM\" >&2; exit {NOT_THERE}; }}\n");
    let script = there + &restore + "CODEX_SECURITY_STATE_DIR=\"${HOME:-/home/pill}/.pill-harness/codex-security/state\"\nexport CODEX_SECURITY_STATE_DIR\n(umask 077 && mkdir -p \"$CODEX_SECURITY_STATE_DIR\") || exit 126\nexec codex-security-codex \"$@\"\n";
    ["/bin/sh".to_owned(), "-c".to_owned(), script, "pill".to_owned()].into_iter().chain(argv.into_iter().skip(1)).collect()
}

/// What of Codex Security runs beside its scan's Codex and reaches no model: the
/// scan's own CLI, and what binds a scan to a thread
/// (`zeron_harness::codex_security::GUEST_BESIDE`). How the guest starts it; none
/// for a run of its Codex. The scan's CLI is the first of them all, so the scans of
/// the VM before are copied back before it, from the scratch folder `tmp`: once its
/// workbench is open, a Codex that copied them would take that from under it. What
/// binds a scan runs amid one, and copies nothing: nor is anything kept as it ends
/// (`sessions::started_by`).
fn codex_security_beside(argv: &[String], tmp: &str) -> Option<Vec<String>> {
    use zeron_harness::codex_security::GUEST_BESIDE;
    let [scan, bind] = GUEST_BESIDE;
    let asked = argv.get(1).filter(|_| super::egress::program_of(argv.first().map(String::as_str).unwrap_or_default()) == super::egress::CODEX_SECURITY)?;
    let (first, runs) = match asked.as_str() {
        asked if asked == scan => (true, "exec \"$0\" \"$@\""),
        asked if asked == bind && argv.len() == 4 => (false, "cd \"${CODEX_SECURITY_PLUGIN_ROOT:?}\" && exec python3 scripts/workbench_db.py \"$1\" --scan-id \"$2\" --thread-id \"$3\""),
        _ => return None,
    };
    // (Its state is where the scan is told it is, `codex_security::GUEST_STATE`.)
    let restore = if !first || tmp.is_empty() { String::new() } else { super::sessions::restore(&super::sessions::CODEX_SECURITY, tmp) };
    let script = format!("{restore}kept=\"${{HOME:-/home/pill}}/.pill-harness/codex-security\"\nexport CODEX_SECURITY_STATE_DIR=\"$kept/state\" CODEX_HOME=\"$kept/home\"\n(umask 077 && mkdir -p \"$CODEX_SECURITY_STATE_DIR\" \"$CODEX_HOME\") || exit 126\n{runs}\n");
    Some(["/bin/sh".to_owned(), "-c".to_owned(), script].into_iter().chain(argv.iter().cloned()).collect())
}

/// Codex's settings for the egress plan, when the run holds its key or is
/// Codex's own: its `config.toml` on the machine, and the guest's own home for a
/// copy, in the scratch folder `tmp` as the guest sees it. One that holds no key
/// (it is on its account) may have no settings yet.
fn codex_homes(harness: &str, vars: &std::collections::BTreeMap<String, String>, tmp: &str) -> Option<super::egress::CodexHomes> {
    let keyed = vars.contains_key(super::egress::CODEX_KEY_VAR);
    if tmp.is_empty() || !keyed && !matches!(super::egress::program_of(harness), "codex" | super::egress::CODEX_SECURITY) {
        return None;
    }
    let config = vars.get("CODEX_HOME").filter(|h| !h.is_empty()).and_then(|home| std::fs::read_to_string(Path::new(home).join("config.toml")).ok());
    let config = if keyed { config? } else { config.unwrap_or_default() };
    Some(super::egress::CodexHomes { config, root: std::path::PathBuf::from(tmp), dir: format!("{CODEX_GUEST_HOME}-{}", uuid::Uuid::new_v4().simple()) })
}

/// What becomes of the pictures of a run of Codex's with `vars`: they go from its
/// home in the guest (`homes`, in the scratch folder `tmp`) to its own here, the one
/// its sign-in is read from too. Without either none is taken, and what the guest
/// says of one is still never passed on.
fn pictures_of(vars: &std::collections::BTreeMap<String, String>, homes: Option<&super::egress::CodexHomes>, tmp: &Path) -> super::translate::Pictures {
    let own = super::egress::home_of_run(vars, "CODEX_HOME", ".codex").filter(|home| home.is_absolute());
    super::translate::Pictures::new(homes.zip(own).map(|(homes, own)| super::translate::Way { scratch: tmp.to_owned(), home: homes.dir.clone(), to: own.join(super::translate::PICTURES) }))
}

/// As on Unix, through folders held open (`pill_platform::sealed_root`):
/// `dir` is made new, `file` made new in it, and no part of the way is a
/// link. Who may read them is the scratch folder's to say, whoever they are for.
#[cfg(windows)]
pub fn write_guest_file_no_follow(root: &Path, dir: &str, file: &str, body: &[u8], _: bool) -> std::io::Result<()> {
    use pill_platform::sealed_root::{at, check_windows_name};
    let (dir, file) = (std::ffi::OsStr::new(dir), std::ffi::OsStr::new(file));
    check_windows_name(dir)?;
    check_windows_name(file)?;
    let root = at::open_root(root)?;
    at::make_dir(&root, dir, 0o755)?;
    let made = at::open_dir(&root, dir)?;
    let mut out = at::open_file(&made, file, at::OpenFile::create_new(0o644))?;
    out.write_all(body)?;
    out.sync_all()
}

/// Removes what [`write_guest_file_no_follow`] made, as on Unix.
#[cfg(windows)]
pub fn remove_guest_file_no_follow(root: &Path, dir: &str, file: &str) {
    use pill_platform::sealed_root::at;
    let (dir, file) = (std::ffi::OsStr::new(dir), std::ffi::OsStr::new(file));
    let Ok(root) = at::open_root(root) else { return };
    if let Ok(made) = at::open_dir(&root, dir) {
        let _ = at::remove_file(&made, file);
    }
    let _ = at::remove_dir(&root, dir);
}

/// A name of one part: not empty, `.` or `..`, no `/` or NUL.
#[cfg(unix)]
fn one_name(name: &str) -> std::io::Result<std::ffi::CString> {
    if name.is_empty() || name == "." || name == ".." || name.contains('/') {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{name:?} is not one name")));
    }
    std::ffi::CString::new(name).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "a name with a NUL"))
}

/// Whether `name` is one plain name, and no way to another folder.
pub(super) fn plain_name(name: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    return one_name(name).map(drop);
    #[cfg(windows)]
    pill_platform::sealed_root::check_windows_name(name.as_ref()).map(drop)
}

/// The scratch folder `root`, held open; refused when it is a link.
pub(super) fn open_scratch(root: &Path) -> std::io::Result<pill_platform::sealed_root::at::Dir> {
    #[cfg(unix)]
    return open_root_no_follow(root);
    #[cfg(windows)]
    pill_platform::sealed_root::at::open_root(root)
}

/// Opens `root` as a folder, refusing it when it is a link.
#[cfg(unix)]
fn open_root_no_follow(root: &Path) -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(root.as_os_str().as_bytes()).map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "a path with a NUL"))?;
    // SAFETY: open(2) with a valid C string; the descriptor is owned below.
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a descriptor just opened, owned by nothing else.
    Ok(unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
}

/// Whether the guest's commands run as this node's own user, for a run in
/// `cwd`: as its owner, by the guest's agent (`pill_vm_guest::owner_of`), and
/// never as root, whose folder another user works in there.
#[cfg(unix)]
fn guest_runs_as_us(cwd: &Path) -> bool {
    // SAFETY: geteuid(2) asks one number of the system.
    let us = unsafe { libc::geteuid() };
    us != 0 && std::fs::metadata(cwd).is_ok_and(|folder| std::os::unix::fs::MetadataExt::uid(&folder) == us)
}

/// As on Unix; no part of this is by a file's mode here.
#[cfg(windows)]
fn guest_runs_as_us(_: &Path) -> bool {
    true
}

/// Writes `body` as `<root>/<dir>/<file>` in a folder the guest can write
/// (its shared `TMPDIR`), never through a link it planted: `root` is opened
/// without following a link; `dir` is made new (one that is already there,
/// a link or not, is refused) and opened without following one; `file` is
/// made new in it (`O_EXCL`, `O_NOFOLLOW`), and written through that
/// descriptor alone.
///
/// The folder is 0700 and the file 0600 where the guest's user is this one
/// (`theirs_is_ours`, [`guest_runs_as_us`]). Where it is another, as under a node
/// that runs as root, it could not read them so, and its harness would not
/// start: they are 0755 and 0644, and on the machine in the VM's own folder all
/// the same, which is this user's alone.
#[cfg(unix)]
pub fn write_guest_file_no_follow(root: &Path, dir: &str, file: &str, body: &[u8], theirs_is_ours: bool) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd};
    let (dir_mode, file_mode) = if theirs_is_ours { (0o700, 0o600) } else { (0o755, 0o644) };
    let (dir_c, file_c) = (one_name(dir)?, one_name(file)?);
    let root_fd = open_root_no_follow(root)?;
    // SAFETY: mkdirat/openat on descriptors owned here, with valid names.
    unsafe {
        if libc::mkdirat(root_fd.as_raw_fd(), dir_c.as_ptr(), dir_mode) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let sub = libc::openat(root_fd.as_raw_fd(), dir_c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
        if sub < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let sub = std::os::fd::OwnedFd::from_raw_fd(sub);
        let fd = libc::openat(sub.as_raw_fd(), file_c.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, file_mode as libc::c_uint);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut out = std::fs::File::from_raw_fd(fd);
        out.write_all(body)?;
        out.sync_all()
    }
}

/// Writes a run's home, `<root>/<dir>` with `files` by their places in it, in a
/// folder the guest can write, as [`write_guest_file_no_follow`] does one file:
/// `dir` is made new, every folder and file below it is made new in one held
/// open, and none is reached through a link. They hold no secret.
pub fn write_guest_tree<'a>(root: &Path, dir: &str, files: impl Iterator<Item = &'a (String, String)>) -> std::io::Result<()> {
    use pill_platform::sealed_root::at;
    plain_name(dir)?;
    let root = open_scratch(root)?;
    at::make_dir(&root, dir.as_ref(), 0o755)?;
    let top = at::open_dir(&root, dir.as_ref())?;
    for (place, body) in files {
        let mut folders: Vec<&str> = place.split('/').collect();
        let name = folders.pop().unwrap_or_default();
        plain_name(name)?;
        let mut held = None;
        for folder in folders {
            plain_name(folder)?;
            let within = held.as_ref().unwrap_or(&top);
            match at::make_dir(within, folder.as_ref(), 0o755) {
                // Made for a file before this one.
                Err(err) if err.kind() != std::io::ErrorKind::AlreadyExists => return Err(err),
                _ => {}
            }
            held = Some(at::open_dir(within, folder.as_ref())?);
        }
        let mut out = at::open_file(held.as_ref().unwrap_or(&top), name.as_ref(), at::OpenFile::create_new(0o644))?;
        out.write_all(body.as_bytes())?;
        out.sync_all()?;
    }
    Ok(())
}

/// Removes what [`write_guest_file_no_follow`] made, as far as it can by
/// names alone, never following a link: the file, then the folder if it is
/// empty (what the harness wrote there stays, in the VM's scratch folder).
#[cfg(unix)]
pub fn remove_guest_file_no_follow(root: &Path, dir: &str, file: &str) {
    use std::os::fd::{AsRawFd, FromRawFd};
    let (Ok(dir_c), Ok(file_c)) = (one_name(dir), one_name(file)) else { return };
    let Ok(root_fd) = open_root_no_follow(root) else { return };
    // SAFETY: openat/unlinkat on descriptors owned here, with valid names;
    // unlinkat never follows a link, it removes the name itself.
    unsafe {
        let sub = libc::openat(root_fd.as_raw_fd(), dir_c.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
        if sub < 0 {
            return;
        }
        let sub = std::os::fd::OwnedFd::from_raw_fd(sub);
        libc::unlinkat(sub.as_raw_fd(), file_c.as_ptr(), 0);
        libc::unlinkat(root_fd.as_raw_fd(), dir_c.as_ptr(), libc::AT_REMOVEDIR);
    }
}

enum Outcome {
    Exit(Exit),
    NotFound,
    /// The run was stopped (`INT`, `TERM`, ...) before the harness started, or
    /// its harness did not end in time once told to ([`HARNESS_STOP_GRACE`]):
    /// it ends as that says.
    Stopped(i32),
}

/// `pill-node vm-exec --harness ... -- <harness> <args>`: the whole harness
/// in the VM, or nothing ([`not_in_the_vm`]): when the guest does not have it,
/// and when the VM could not carry its credential, for it would fail every
/// call.
fn harness(socket: &Path, vm: &str, mut args: HarnessArgs, argv: Vec<String>) -> i32 {
    let Some(name) = argv.first().cloned() else {
        eprintln!("pill-node vm-exec --harness names no harness");
        return 2;
    };
    let vars: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    let cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = vars.get("TMPDIR").cloned().unwrap_or_default();
    // What runs beside a scan's Codex says nothing of how that ran: what is
    // written of it is the Codex's, and stays however this ends.
    if codex_security_beside(&argv, "").is_some() {
        args.mode_file = None;
    }
    // Both as the guest sees them: the same paths but on Windows.
    let seen = |dir: &str| if dir.is_empty() { Ok(String::new()) } else { super::paths::guest_cwd(Path::new(dir)) };
    let (guest_cwd, guest_tmp) = match (seen(&cwd), seen(&tmp)) {
        (Ok(cwd), Ok(tmp)) => (cwd, tmp),
        (Err(why), _) | (_, Err(why)) => {
            if let Some(file) = &args.mode_file {
                let _ = std::fs::remove_file(file);
            }
            eprintln!("pill: {name} does not run: {why}");
            return 126;
        }
    };
    // The thread's own folder of skills, shared read only at the same path
    // when its working folder is not its own (`super::skills_share_path`).
    let skills = vars.get(SKILLS_VAR).cloned().unwrap_or_default();
    // (And the harnesses fetched for the guest, at a path that is the guest's own:
    // on Windows no folder of the machine's.)
    let fetched = if cfg!(windows) { "" } else { super::layer::GUEST_ROOT };
    let shared: Vec<&Path> = [cwd.as_str(), tmp.as_str(), skills.as_str(), fetched].into_iter().filter(|p| !p.is_empty() && *p != "/").map(Path::new).collect();
    let mut env = harness_env(&vars, &shared);
    // One that asks no model takes no credential, no proxy and no turn at it: a
    // scan's CLI is there for as long as the Codex it asks for.
    if let Some(guest) = codex_security_beside(&argv, &guest_tmp) {
        if let Some(dirs) = vars.get(GUEST_HARNESS_PATH_VAR) {
            with_fetched_harnesses(&mut env, dirs);
        }
        let launch = wire::LaunchVia { launch: Launch { request: Request { vm: vm.to_owned(), argv: guest, cwd: guest_cwd, env }, pty: None, harness: true }, loopback_egress: None, run: None };
        let ran = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|err| format!("pill: the Isolated VM: {err}")).and_then(|runtime| {
            runtime.block_on(async {
                let signals = Signals::listen(false).map_err(|err| format!("pill: the Isolated VM: signals: {err}"))?;
                run_harness(socket, &launch, signals, || {}, None, None, None).await
            })
        });
        return ended(&args, &name, false, ran);
    }
    let as_us = guest_runs_as_us(Path::new(&cwd));
    // The hub's MCP servers the turn was given, reached from the guest
    // through the proxy alone (`egress::mcp_plan`): none is told an address or
    // secret of the machine's.
    let mcp = super::egress::mcp_plan(&vars, super::egress::GUEST_ENDPOINT);
    let codex = codex_homes(&name, &vars, &guest_tmp);
    let (mut plan, mut special) = match super::guest::knows(super::egress::program_of(&name)) {
        true => {
            #[cfg(windows)]
            let vars = {
                let (shares, mut vars) = (resolved_shares(&shared), vars.clone());
                skills_as_seen(&mut vars, |path| guest_path_in(path, &shares));
                vars
            };
            let (plan, special) = super::guest::plan(&argv, &vars, &guest_tmp, mcp.as_ref().map(|(route, _)| route));
            (plan, Some(special))
        }
        false => (super::egress::plan_for(&name, &vars, super::egress::GUEST_ENDPOINT, codex.as_ref()), None),
    };
    #[cfg(unix)]
    let home = guest_home(&name, &vars, &mut plan, &guest_tmp);
    // Codex's copy of its settings names them, Claude Code is given a config of
    // its own. (Every other's are among its files already: `super::guest`.)
    let mut mcp_args = Vec::new();
    if let Some((route, _)) = mcp.as_ref().filter(|_| special.is_none()) {
        let codex_file = plan.files.iter_mut().find(|file| file.name == "config.toml");
        match super::egress::guest_mcp_files(route, super::egress::GUEST_ENDPOINT, &name, codex_file, Path::new(&guest_tmp)) {
            Ok((files, args)) if !files.is_empty() && tmp.is_empty() => {
                let _ = (files, args);
                eprintln!("pill: the VM has no scratch folder for its harness's MCP config: the hub's MCP servers are not given to it");
            }
            Ok((files, args)) => {
                plan.files.extend(files);
                mcp_args = args;
            }
            Err(why) => eprintln!("pill: the hub's MCP servers are not given to the VM's harness: {why}"),
        }
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("pill: the Isolated VM: {err}");
            return 126;
        }
    };
    // From here a signal is the harness's, and one that comes before there is
    // one ends the run.
    let signals = {
        let _in = runtime.enter();
        Signals::listen(terminal_size().is_some())
    };
    let signals = match signals {
        Ok(signals) => signals,
        Err(err) => {
            if let Some(file) = &args.mode_file {
                let _ = std::fs::remove_file(file);
            }
            eprintln!("pill: the Isolated VM: signals: {err}");
            return 126;
        }
    };
    // The proxy, before the harness: what it sends its provider goes
    // through it from the first request. Without one that carries every
    // credential the run holds, the harness does not start in the VM.
    let proxy = (|| {
        if !plan.refused.is_empty() {
            let refused: Vec<String> = plan.refused.iter().map(|(var, why)| format!("{var} ({why})")).collect();
            return Err(format!("the VM's proxy cannot carry {}", refused.join(", ")));
        }
        if let Some(why) = &plan.without {
            return Err(why.clone());
        }
        if plan.routes.is_empty() {
            return Err(NO_CREDENTIAL.to_owned());
        }
        let path = args.egress.as_ref().ok_or_else(|| no_network(&vars))?;
        // For the one harness that needs it, and no other.
        let intercept = plan.intercepts.then(super::intercept::Intercept::new).transpose().map_err(|err| format!("the VM's egress proxy has no authority of its own ({err:#})"))?;
        let authority = intercept.as_ref().map(|made| made.certificate().to_owned());
        // The proxy, and its lock, first: a run refused here writes nothing.
        let holder = super::egress::LockHolder::this_process(super::egress::program_of(&name));
        let bound = runtime
            .block_on(async {
                let (listener, hold) = super::egress::bind_waiting(path, &holder, LOCK_WAIT, || signals.told.first().is_some()).await?;
                anyhow::Ok((listener, hold, super::egress::Proxy::new(plan.routes.clone())?.with_mcp(mcp.as_ref().map(|(route, _)| route.clone())).with_intercept(intercept)))
            })
            .map_err(|err| format!("the VM's egress proxy did not start ({err:#})"))?;
        // What a run that was killed left: no other runs while this holds the
        // proxy.
        if !tmp.is_empty() {
            sweep_guest_homes(Path::new(&tmp));
        }
        // Then what the guest is given, in a folder it can write: never
        // through a link it planted. One that fails takes the proxy down
        // with it (its socket goes as `bound` drops).
        for (n, file) in plan.files.iter().enumerate() {
            // Each is in the scratch folder, by the machine's own path of it.
            if let Err(err) = write_guest_file_no_follow(Path::new(&tmp), &file.dir, &file.name, file.body.as_bytes(), as_us) {
                for made in &plan.files[..n] {
                    remove_guest_file_no_follow(Path::new(&tmp), &made.dir, &made.name);
                }
                return Err(format!("{} could not be made for the guest ({err})", file.path().display()));
            }
        }
        #[cfg(unix)]
        if let Some(home) = &home
            && let Err(err) = home.make(Path::new(&tmp))
        {
            for made in &plan.files {
                remove_guest_file_no_follow(Path::new(&tmp), &made.dir, &made.name);
            }
            sweep_guest_homes(Path::new(&tmp));
            return Err(format!("{name}'s home could not be made for the guest ({err})"));
        }
        if let Some(special) = &special {
            let authority = authority.map(|pem| (AUTHORITY.to_owned(), pem));
            if let Err(err) = write_guest_tree(Path::new(&tmp), &special.dir, special.files.iter().chain(&authority)) {
                sweep_guest_homes(Path::new(&tmp));
                return Err(format!("{name}'s home could not be made for the guest ({err})"));
            }
        }
        Ok(bound)
    })();
    let hold = match proxy {
        Ok((listener, hold, proxy)) => {
            runtime.spawn(Arc::new(proxy).serve(listener));
            hold
        }
        Err(why) => {
            // Stopped before it had the proxy: nothing went wrong.
            if let Some(signal) = signals.told.first() {
                if let Some(file) = &args.mode_file {
                    let _ = std::fs::remove_file(file);
                }
                return 128 + signal;
            }
            return not_in_the_vm(&args, &name, &why);
        }
    };
    env.extend(plan.guest_env.clone());
    if let Some((_, guest)) = &mcp {
        env.extend(guest.clone());
    }
    bypass_proxy_for_gateway(&mut env);
    if matches!(super::egress::program_of(&name), "codex" | super::egress::CODEX_SECURITY) {
        env.insert("CODEX_SQLITE_HOME".to_owned(), CODEX_GUEST_DATABASES.to_owned());
    }
    if let Some(dirs) = vars.get(GUEST_HARNESS_PATH_VAR) {
        with_fetched_harnesses(&mut env, dirs);
    }
    let pty = terminal_size();
    let mut guest = guest_argv(&argv);
    #[cfg(windows)]
    guest_paths_in(&mut guest, &resolved_shares(&shared));
    let end = flags_end(&guest);
    drop(guest.splice(end..end, mcp_args));
    if super::egress::program_of(&name) == "claude" {
        env.insert(CLAUDE_PROVIDER_IS_OURS.to_owned(), "1".to_owned());
        hold_claude_to_its_own(&mut guest, &env);
        if let Some(file) = secrets_by_file(&mut guest, &env, &guest_tmp) {
            let made = write_guest_file_no_follow(Path::new(&tmp), &file.dir, &file.name, file.body.as_bytes(), as_us);
            let why = made.err().map(|err| format!("{} could not be made for the guest ({err})", file.path().display()));
            // Removed with the others, as the run ends or here.
            plan.files.push(file);
            if let Some(why) = why {
                for made in &plan.files {
                    remove_guest_file_no_follow(Path::new(&tmp), &made.dir, &made.name);
                }
                sweep_guest_homes(Path::new(&tmp));
                return not_in_the_vm(&args, &name, &why);
            }
        }
    }
    if super::egress::program_of(&name) == super::egress::CODEX_SECURITY {
        guest = codex_security_argv(guest, &guest_tmp);
    }
    if let Some(special) = &mut special {
        // (Its own: a file its driver named is in its home by now.)
        #[cfg(windows)]
        guest_paths_in(&mut special.argv, &resolved_shares(&shared));
        env.retain(|name, _| !special.without.contains(name) && (plan.guest_env.contains_key(name) || !special.own.iter().any(|own| name.starts_with(own))));
        guest = special.launch(&guest_tmp);
        if plan.intercepts {
            through_the_proxy(&mut env, &super::paths::below_in_guest(Path::new(&special.home), &[AUTHORITY]));
        }
    }
    #[cfg(windows)]
    if let Some(with) = with_kept_sessions(&name, &guest_tmp, &guest) {
        guest = with;
    }
    let pictures = is_codex_app_server(&name, &argv).then(|| pictures_of(&vars, codex.as_ref(), Path::new(&tmp)));
    if let Some(pictures) = &pictures {
        pictures.sweep();
    }
    let loopback_egress = special.as_ref().filter(|special| special.loopback).map(|_| wire::LoopbackEgress::default());
    // Bound before it starts, so one that cannot be starts nothing. Its driver
    // is told of it once it has started, and let in once its server is told what
    // it must know first.
    let server = match special.as_mut().and_then(|special| special.serves.take()).map(|serves| Server::listen(&runtime, socket, vm, serves)).transpose() {
        #[cfg(windows)]
        Ok(server) => server.map(|server| {
            let shares = resolved_shares(&shared);
            Server { paths: Some(Arc::new(move |path| guest_path_in(path, &shares))), ..server }
        }),
        #[cfg(not(windows))]
        Ok(server) => server,
        Err(why) => return not_in_the_vm(&args, &name, &why),
    };
    let in_a_shell = guest.first().is_some_and(|program| program == "/bin/sh");
    let launch = wire::LaunchVia { launch: Launch { request: Request { vm: vm.to_owned(), argv: guest, cwd: guest_cwd, env }, pty, harness: true }, loopback_egress, run: None };
    let mode_file = args.mode_file.clone();
    let started = {
        let name = name.clone();
        move || write_mode(mode_file.as_deref(), IsolationMode::Harness, &name, None)
    };
    let outcome = {
        // Raw only while the harness runs.
        let _raw = pty.and_then(|_| RawTerminal::enter());
        let opens = special.as_mut().and_then(|special| special.opens.take());
        // It is told of the machine's paths in what its driver says to it, which on
        // Windows are not the guest's.
        #[cfg(windows)]
        let paths = is_told_paths(&name, &argv).then(|| resolved_shares(&shared));
        #[cfg(windows)]
        let tells = (opens.is_some() || paths.is_some()).then(|| {
            Box::new(move |line, port| {
                let line = match &paths {
                    Some(shares) => with_guest_paths(line, |path| guest_path_in(path, shares)),
                    None => line,
                };
                match &opens {
                    Some(opens) => opens.told(line, port),
                    None => line,
                }
            }) as Tells
        });
        #[cfg(not(windows))]
        let tells = opens.map(|opens| Box::new(move |line, port| opens.told(line, port)) as Tells);
        let says = pictures.map(super::translate::Pictures::says);
        #[cfg(windows)]
        let says = says.or_else(|| says_paths(super::egress::program_of(&name), &shared));
        runtime.block_on(run_harness(socket, &launch, signals, started, server, tells, says))
    };
    for file in &plan.files {
        remove_guest_file_no_follow(Path::new(&tmp), &file.dir, &file.name);
    }
    #[cfg(windows)]
    let home = codex;
    if home.is_some() || special.is_some() {
        sweep_guest_homes(Path::new(&tmp));
    }
    // Its socket goes with its run, while it still holds the lock.
    drop(hold);
    ended(&args, &name, in_a_shell, outcome)
}

/// What a shell that starts a harness in the guest exits with where it finds none,
/// having said so: 127 to whoever asked ([`ended`]), as of any program that is not
/// there. Not that itself, which a harness that ran may exit with too.
pub(super) const NOT_THERE: i32 = 213;

/// What a run that ended so exits with, its reason said. `in_a_shell`: a shell of
/// the guest's started it.
fn ended(args: &HarnessArgs, name: &str, in_a_shell: bool, outcome: Result<Outcome, String>) -> i32 {
    match outcome {
        Ok(Outcome::Exit(exit)) => {
            if !in_a_shell || exit.shell_code() != NOT_THERE {
                return exit.shell_code();
            }
            // The shell that starts it found none (and said so): it ran nowhere.
            if let Some(file) = &args.mode_file {
                let _ = std::fs::remove_file(file);
            }
            127
        }
        Ok(Outcome::Stopped(signal)) => 128 + signal,
        Ok(Outcome::NotFound) => not_in_the_vm(args, name, &format!("{name} is not installed in the thread's Isolated VM")),
        Err(why) => {
            // Nothing of this run says how a harness ran.
            if let Some(file) = &args.mode_file {
                let _ = std::fs::remove_file(file);
            }
            eprintln!("{why}");
            126
        }
    }
}

/// Why a run in a VM with its network off does not run: the harness is in the VM,
/// and its models are not.
const NO_NETWORK: &str = "its Isolated VM's network is off, and it reaches its models through that alone (turn the network on for this thread, its project or this machine)";

/// As [`NO_NETWORK`], where the network is on and the driver gives VMs none:
/// there is nothing to turn on. A turn refused so is not run again, on the node
/// and the hub, by its words `cannot run an Isolated VM` (`process::VM_REFUSED`,
/// and `pill-hub`'s `runner::recovery::VM_REFUSED`, whose test reads this and
/// [`NO_NETWORK_PROGRAM`] from this file).
pub(crate) const NO_NETWORK_DRIVER: &str = "this machine cannot run an Isolated VM with a network: the virtualization runtime it uses offers none, and the agent reaches its models through the network alone (reinstall Pill on this machine, or use a thread that is not isolated)";

/// As [`NO_NETWORK_DRIVER`], where the driver would give them one and
/// pill-vm-net is not installed.
pub(crate) const NO_NETWORK_PROGRAM: &str = "this machine cannot run an Isolated VM with a network: pill-vm-net, the part of Pill that provides it, is missing, and the agent reaches its models through the network alone (reinstall Pill on this machine to restore it)";

/// Why the run whose variables are `vars` has no way to its models.
fn no_network(vars: &std::collections::BTreeMap<String, String>) -> &'static str {
    match vars.get(NO_NET_DRIVER_VAR).map(String::as_str) {
        None | Some("") => NO_NETWORK,
        Some(NET_PROGRAM_MISSING) => NO_NETWORK_PROGRAM,
        Some(_) => NO_NETWORK_DRIVER,
    }
}

/// The harness did not run in the VM, and nothing of it did: it does not run at
/// all. On the machine its own tools would read and write the machine's files,
/// in a thread said to be isolated. Never asked for, never set: there is
/// nothing here that could start it.
fn not_in_the_vm(args: &HarnessArgs, name: &str, why: &str) -> i32 {
    // Nothing of this run says how a harness ran.
    if let Some(file) = &args.mode_file {
        let _ = std::fs::remove_file(file);
    }
    let instead = if why == NO_CREDENTIAL { ". Provide an API key, or run it in a thread that is not isolated" } else { "" };
    eprintln!("pill: {name} does not run: {why}, and an isolated thread's harness never runs on this machine itself{instead}");
    127
}

/// One message of a harness's driver, a line, as the guest is to have it: with its
/// tool servers ([`super::guest::Opens`]), or the paths it sees
/// (`with_guest_paths`). With it, the guest's own port to the proxy, if any.
type Tells = Box<dyn Fn(Vec<u8>, Option<u16>) -> Vec<u8> + Send>;

/// Sends the launch and serves it: input, signals and the terminal's size
/// to the guest, its output here, until its exit.
///
/// `server`: a harness whose driver reaches it over the machine's loopback, let
/// in from when it started ([`Server`]). `tells`: one whose driver's messages are
/// told it otherwise ([`Tells`]). `says`: one whose own are told its driver
/// otherwise.
async fn run_harness(socket: &Path, launch: &wire::LaunchVia, signals: Signals, started: impl FnOnce(), server: Option<Server>, tells: Option<Tells>, says: Option<super::translate::Says>) -> Result<Outcome, String> {
    let mut says = says.map(super::translate::Lines::new);
    let outcome = pump_harness(socket, launch, signals, started, server, tells, &mut says).await;
    // What it said last without ending its line.
    if let Some(says) = &mut says {
        let mut out = std::io::stdout().lock();
        let _ = says.end(&mut out);
        let _ = out.flush();
    }
    outcome
}

/// [`run_harness`], up to the end of what it says.
async fn pump_harness(socket: &Path, launch: &wire::LaunchVia, signals: Signals, started: impl FnOnce(), mut server: Option<Server>, tells: Option<Tells>, says: &mut Option<super::translate::Lines>) -> Result<Outcome, String> {
    let Signals { told, mut passed } = signals;
    // Stopped already, or before it reached the VM: nothing starts there.
    let stream = tokio::select! {
        biased;
        signal = told.any() => return Ok(Outcome::Stopped(signal)),
        stream = super::af_unix::connect(socket) => stream.map_err(|err| format!("pill: this thread's Isolated VM is not reachable ({}): {err}", socket.display()))?,
    };
    let (mut from_vm, to_vm) = tokio::io::split(stream);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<(u8, Vec<u8>)>(64);
    let writer = tokio::spawn(async move {
        let mut to_vm = to_vm;
        while let Some((kind, body)) = rx.recv().await {
            if write_frame(&mut to_vm, kind, &body).await.is_err() {
                break;
            }
        }
    });
    tx.send((exec::REQUEST, serde_json::to_vec(launch).map_err(|err| err.to_string())?)).await.map_err(|_| "pill: the Isolated VM: the connection ended".to_owned())?;
    // Its input, from when it started in the guest (`wire::STARTED`): none is
    // taken for one the guest does not have.
    let input = {
        let tx = tx.clone();
        move |port: Option<u16>| {
            std::thread::spawn(move || {
                let mut stdin = std::io::stdin();
                // Told line by line, where one of them is to be told more.
                if let Some(tells) = tells {
                    let mut lines = std::io::BufReader::new(stdin);
                    loop {
                        let mut line = Vec::new();
                        match std::io::BufRead::read_until(&mut lines, b'\n', &mut line) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {
                                // In parts a frame may hold.
                                for part in tells(line, port).chunks(64 * 1024) {
                                    if tx.blocking_send((exec::STDIN, part.to_vec())).is_err() {
                                        return;
                                    }
                                }
                            }
                        }
                    }
                    let _ = tx.blocking_send((exec::STDIN_END, Vec::new()));
                    return;
                }
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    match stdin.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if tx.blocking_send((exec::STDIN, buf[..n].to_vec())).is_err() {
                                return;
                            }
                        }
                    }
                }
                let _ = tx.blocking_send((exec::STDIN_END, Vec::new()));
            });
        }
    };
    // The run's signals are the harness's: an interrupt, a stop, a hang-up.
    // The first one to come is kept: a run stopped before the harness started
    // ends as stopped, not as one the guest does not have.
    {
        let tx = tx.clone();
        tokio::spawn(async move { while let Some(name) = passed.recv().await && tx.send((wire::SIGNAL, name.as_bytes().to_vec())).await.is_ok() {} });
    }
    #[cfg(unix)]
    if launch.launch.pty.is_some() {
        pass_sizes(&tx);
    }
    drop(tx);
    let mut started = Some((started, input));
    // Its own way to the proxy, where it asked for one: said before it starts.
    // An older guest agent starts it without: it could reach no model, and is
    // ended (as this connection is).
    let mut waits_for_egress = launch.loopback_egress.is_some();
    let mut port = None;
    let not_started = || told.first().map_or(Outcome::NotFound, Outcome::Stopped);
    let out_of_time = told.out_of_time();
    tokio::pin!(out_of_time);
    loop {
        let frame = tokio::select! {
            biased;
            // Its harness goes on in the guest though told to end. The
            // connection's end has the guest end it, so that comes first,
            // then the VM's proxy is let go of, for the next run. The guest
            // gives it up to 2 seconds more after SIGTERM before it kills it
            // (`pill_vm_guest::TERM_GRACE`), so it may still be there as the
            // next starts: it never reaches that one's proxy, whose
            // placeholders are its own.
            signal = &mut out_of_time => {
                writer.abort();
                let _ = writer.await;
                return Ok(Outcome::Stopped(signal));
            }
            frame = read_frame(&mut from_vm) => frame.map_err(|err| format!("pill: the Isolated VM: {err}"))?,
        };
        match frame {
            Some((wire::EGRESS_READY, body)) => {
                port = serde_json::from_slice::<wire::EgressReady>(&body).ok().map(|ready| ready.port);
                waits_for_egress = port.is_none();
            }
            Some((wire::STARTED, _)) if waits_for_egress => return Err(OLD_AGENT.to_owned()),
            Some((wire::STARTED, _)) => {
                if let Some(server) = server.take() {
                    server.say_where();
                    tokio::spawn(server.serve());
                }
                if let Some((started, input)) = started.take() {
                    started();
                    input(port);
                }
            }
            // A guest agent from before whole harnesses: it ran the harness
            // as a command, and could not find it.
            Some((exec::ERROR, body)) if started.is_some() && String::from_utf8_lossy(&body).contains("could not start") => return Ok(not_started()),
            Some((wire::NOT_FOUND, _)) if started.is_some() => return Ok(not_started()),
            // After it started, the harness has had its input.
            Some((wire::NOT_FOUND, _)) => return Err("pill: the Isolated VM said its harness was not there after it started".into()),
            // Before it started there is nothing of its own to pass on, and a
            // line here could name another port to its driver than its server's.
            Some((exec::STDOUT, _)) if server.is_some() => {}
            Some((exec::STDOUT, body)) => {
                let mut out = std::io::stdout().lock();
                let _ = match says.as_mut() {
                    Some(says) => says.take(&body, &mut out),
                    None => out.write_all(&body),
                };
                let _ = out.flush();
            }
            Some((exec::STDERR, body)) => {
                let mut err = std::io::stderr().lock();
                let _ = err.write_all(&body);
                let _ = err.flush();
            }
            Some((exec::EXIT, body)) => return serde_json::from_slice(&body).map(Outcome::Exit).map_err(|err| err.to_string()),
            Some((exec::ERROR, body)) => return Err(String::from_utf8_lossy(&body).into_owned()),
            Some(_) => {}
            None => return Err("pill: the Isolated VM ended the harness without its exit".into()),
        }
    }
}

/// Why a harness that needs its own way to the proxy does not run in a VM whose
/// agent opens none.
const OLD_AGENT: &str = "pill: the Isolated VM: its guest image is older than this harness needs. Update the guest image on this machine, then send your message again";

/// The name of the run's own authority's certificate, in the run's home.
const AUTHORITY: &str = "authority.pem";

/// Has a harness ask the proxy for what it asks over HTTPS, and trust the run's
/// own authority (`certificate`, a file of the guest's) beside the system's: the
/// program that starts it puts the two together. Its loopback, and the proxy
/// itself, are asked directly.
fn through_the_proxy(env: &mut std::collections::BTreeMap<String, String>, certificate: &str) {
    for (lower, upper) in CLAUDE_PROXIES {
        env.remove(*lower);
        env.remove(*upper);
    }
    for name in ["HTTPS_PROXY", "https_proxy"] {
        env.insert(name.to_owned(), super::egress::GUEST_ENDPOINT.to_owned());
    }
    for name in ["NO_PROXY", "no_proxy"] {
        env.insert(name.to_owned(), format!("127.0.0.1,localhost,::1,{}", super::egress::GUEST_GATEWAY));
    }
    env.insert("PILL_VM_EGRESS_CA".to_owned(), certificate.to_owned());
}

/// A harness that is a server on the guest's loopback, whose driver dials a port
/// of this machine's (the one it asked for, or the free one it is told of): each
/// connection there goes on to the guest's.
struct Server {
    listener: tokio::net::TcpListener,
    /// The port it is bound to.
    port: u16,
    socket: std::path::PathBuf,
    vm: String,
    told: super::guest::Serves,
    /// Where the guest has a path its driver names, which here is another.
    #[cfg(windows)]
    paths: Option<super::translate::ToGuest>,
}

/// How long the server has to answer that it is ready, once it started.
const SERVER_READY_WITHIN: std::time::Duration = std::time::Duration::from_secs(300);

/// How long it waits after a connection it could not take (no descriptor left,
/// one its driver gave up on) before it takes the next.
const ACCEPT_AGAIN: std::time::Duration = std::time::Duration::from_millis(100);

impl Server {
    fn listen(runtime: &tokio::runtime::Runtime, socket: &Path, vm: &str, told: super::guest::Serves) -> Result<Self, String> {
        let _in = runtime.enter();
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, told.port)).map_err(|err| match told.port {
            0 => format!("this machine gave no free port for its driver to reach it at ({err})"),
            port => format!("port {port} of this machine, where its driver reaches it, is taken ({err})"),
        })?;
        listener.set_nonblocking(true).map_err(|err| err.to_string())?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|err| err.to_string())?;
        let port = listener.local_addr().map_err(|err| err.to_string())?.port();
        Ok(Self { listener, port, socket: socket.to_owned(), vm: vm.to_owned(), told, #[cfg(windows)] paths: None })
    }

    /// Tells its driver where it is, as OpenCode says it, and before anything of
    /// the guest's is passed on: its driver dials the first port it is told, with
    /// the run's password (`zeron_harness::opencode`'s `read_port`). The guest's
    /// own line names a port of the guest's, and what runs there could name any of
    /// this machine's.
    fn say_where(&self) {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "server listening on http://127.0.0.1:{}", self.port).and_then(|()| out.flush());
    }

    /// A connection to it in the guest.
    async fn dial(socket: &Path, vm: &str, port: u16) -> std::io::Result<super::af_unix::Stream> {
        let mut stream = super::af_unix::connect(socket).await?;
        write_frame(&mut stream, wire::TCP_CONNECT, &serde_json::to_vec(&ToServer { vm: vm.to_owned(), port })?).await?;
        match read_frame(&mut stream).await? {
            Some((wire::TCP_CONNECTED, _)) => Ok(stream),
            Some((_, why)) => Err(std::io::Error::other(String::from_utf8_lossy(&why).into_owned())),
            None => Err(std::io::ErrorKind::UnexpectedEof.into()),
        }
    }

    /// Tells the server its sign-in, if it has one, then lets its driver in, for as
    /// long as the run lasts: its driver was told this port, and let go of it could
    /// be another program's.
    async fn serve(self) {
        if let Some(credential) = &self.told.credential
            && let Err(why) = self.sign_in(credential).await
        {
            // Its driver is let in all the same, and says what the server does.
            eprintln!("pill: the Isolated VM: {why}");
        }
        loop {
            let Ok((mut driver, _)) = self.listener.accept().await else {
                tokio::time::sleep(ACCEPT_AGAIN).await;
                continue;
            };
            let (socket, vm, port) = (self.socket.clone(), self.vm.clone(), self.told.inside);
            #[cfg(windows)]
            let paths = self.paths.clone();
            tokio::spawn(async move {
                if let Ok(mut guest) = Self::dial(&socket, &vm, port).await {
                    #[cfg(windows)]
                    if let Some(paths) = paths {
                        return super::translate::relay(driver, guest, paths).await;
                    }
                    let _ = tokio::io::copy_bidirectional(&mut driver, &mut guest).await;
                }
            });
        }
    }

    /// Hands OpenCode the run's stand-in for its account, once it is ready: it
    /// answers that it is starting for a while after its port opens.
    async fn sign_in(&self, credential: &serde_json::Value) -> Result<(), String> {
        let until = tokio::time::Instant::now() + SERVER_READY_WITHIN;
        loop {
            let ready = self.ask(hyper::Method::GET, "/api/info", None).await.is_ok_and(|(status, body)| status.is_success() && serde_json::from_slice::<serde_json::Value>(&body).is_ok_and(|said| said["version"].is_string()));
            if ready {
                break;
            }
            if tokio::time::Instant::now() >= until {
                return Err("OpenCode did not say it was ready in its VM".to_owned());
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        match self.ask(hyper::Method::POST, "/api/credential", Some(credential)).await {
            Ok((status, _)) if status.is_success() => Ok(()),
            Ok((status, _)) => Err(format!("OpenCode in the VM took no sign-in ({status})")),
            Err(err) => Err(format!("OpenCode in the VM could not be told its sign-in ({err})")),
        }
    }

    async fn ask(&self, method: hyper::Method, path: &str, body: Option<&serde_json::Value>) -> Result<(hyper::StatusCode, bytes::Bytes), String> {
        use http_body_util::BodyExt;
        let one = async {
            let stream = Self::dial(&self.socket, &self.vm, self.told.inside).await.map_err(|err| err.to_string())?;
            let (mut sender, connection) = hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(stream)).await.map_err(|err| err.to_string())?;
            tokio::spawn(connection);
            let request = hyper::Request::builder()
                .method(method)
                .uri(path)
                .header(hyper::header::HOST, format!("127.0.0.1:{}", self.told.inside))
                .header(hyper::header::AUTHORIZATION, &self.told.authorization)
                .header(hyper::header::CONTENT_TYPE, "application/json")
                .body(http_body_util::Full::new(bytes::Bytes::from(body.map(serde_json::Value::to_string).unwrap_or_default())))
                .map_err(|err| err.to_string())?;
            let answer = sender.send_request(request).await.map_err(|err| err.to_string())?;
            let status = answer.status();
            let body = http_body_util::Limited::new(answer.into_body(), 1 << 20).collect().await.map_err(|err| err.to_string())?.to_bytes();
            Ok((status, body))
        };
        tokio::time::timeout(std::time::Duration::from_secs(20), one).await.map_err(|_| "it did not answer in time".to_owned())?
    }
}

/// How long a harness has to end in the guest once it is told to, before its
/// run ends without it. The guest then ends it by itself, as the connection's
/// end reaches it: `SIGTERM`, and `SIGKILL` 2 seconds later
/// (`pill_vm_guest::TERM_GRACE`), within the [`CALLER_GONE_GRACE`] the node
/// leaves it for that. The signal does not reach a harness past input it does
/// not read, so such a one is not told before its time is over; the end does
/// ([`end_in_guest`]).
const HARNESS_STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(4);

/// How long a run waits for the one before it in its VM to let go of the
/// egress proxy: more than that one takes to end once told to
/// ([`HARNESS_STOP_GRACE`]).
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

const _: () = assert!(HARNESS_STOP_GRACE.as_millis() < LOCK_WAIT.as_millis() && HARNESS_STOP_GRACE.as_millis() < CALLER_GONE_GRACE.as_millis());

/// The signals a run is sent, from before it waits for its VM's proxy to its
/// end.
struct Signals {
    told: Arc<Told>,
    /// Each by its name, as it comes: the harness's, once it is in the guest.
    passed: tokio::sync::mpsc::UnboundedReceiver<&'static str>,
}

/// What a run was told by its [`Signals`].
struct Told {
    first: tokio::sync::watch::Sender<Option<i32>>,
    /// The first that ends a harness, and when its time to end is over.
    ends: tokio::sync::watch::Sender<Option<(i32, tokio::time::Instant)>>,
    pass: tokio::sync::mpsc::UnboundedSender<&'static str>,
    grace: std::time::Duration,
}

impl Told {
    /// Takes one signal, by its name and Linux's number. `ends`: it is one to
    /// end by, not an interrupt typed at a terminal, which a harness may take
    /// as it likes.
    fn take(&self, name: &'static str, number: i32, ends: bool) {
        self.first.send_if_modified(|first| first.is_none() && first.replace(number).is_none());
        if ends {
            // The first alone: one said again gives no more time.
            self.ends.send_if_modified(|at| at.is_none() && at.replace((number, tokio::time::Instant::now() + self.grace)).is_none());
        }
        let _ = self.pass.send(name);
    }

    /// The first signal of them all, if one came.
    fn first(&self) -> Option<i32> {
        *self.first.borrow()
    }

    /// Waits for the first signal of them all.
    async fn any(&self) -> i32 {
        said(&self.first).await
    }

    /// Waits for a signal to end by, then until the harness has had its time
    /// to: which signal that was.
    async fn out_of_time(&self) -> i32 {
        let (signal, at) = said(&self.ends).await;
        tokio::time::sleep_until(at).await;
        signal
    }
}

/// What `of` holds, once it holds something.
async fn said<T: Copy>(of: &tokio::sync::watch::Sender<Option<T>>) -> T {
    let mut seen = of.subscribe();
    loop {
        let now = *seen.borrow_and_update();
        if let Some(now) = now {
            return now;
        }
        // (Its sender is `of`: it is not gone.)
        let _ = seen.changed().await;
    }
}

impl Signals {
    /// Those that `Told::take` is given.
    fn new(grace: std::time::Duration) -> Self {
        let (pass, passed) = tokio::sync::mpsc::unbounded_channel();
        Self { told: Arc::new(Told { first: Default::default(), ends: Default::default(), pass, grace }), passed }
    }

    /// This process's own, from now on: none ends it by itself any more.
    /// `terminal`: whether an interrupt is one typed at its terminal.
    #[cfg(unix)]
    fn listen(terminal: bool) -> std::io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        let signals = Self::new(HARNESS_STOP_GRACE);
        for (kind, name, number) in [(SignalKind::interrupt(), "INT", libc::SIGINT), (SignalKind::terminate(), "TERM", libc::SIGTERM), (SignalKind::hangup(), "HUP", libc::SIGHUP), (SignalKind::quit(), "QUIT", libc::SIGQUIT)] {
            let mut from = signal(kind)?;
            let told = signals.told.clone();
            let ends = number != libc::SIGINT || !terminal;
            tokio::spawn(async move {
                while from.recv().await.is_some() {
                    told.take(name, number, ends);
                }
            });
        }
        Ok(signals)
    }

    /// As on Unix, with Windows' own ways to stop a console program: Ctrl+C is an
    /// interrupt; Ctrl+Break, its console closing, and the machine shutting down
    /// are a stop. (A run whose process is ended outright says nothing: its
    /// connection ends, and the guest ends the harness.)
    #[cfg(windows)]
    fn listen(terminal: bool) -> std::io::Result<Self> {
        use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_shutdown};
        let signals = Self::new(HARNESS_STOP_GRACE);
        macro_rules! listen {
            ($signal:expr, $name:literal, $number:literal, $ends:expr) => {{
                let mut from = $signal?;
                let (told, ends) = (signals.told.clone(), $ends);
                tokio::spawn(async move {
                    while from.recv().await.is_some() {
                        told.take($name, $number, ends);
                    }
                });
            }};
        }
        // Linux's numbers: what the harness gets, and what its exit code says.
        listen!(ctrl_c(), "INT", 2, !terminal);
        listen!(ctrl_break(), "TERM", 15, true);
        listen!(ctrl_close(), "TERM", 15, true);
        listen!(ctrl_shutdown(), "TERM", 15, true);
        Ok(signals)
    }
}

/// Passes the new sizes of the run's terminal on to the harness's.
#[cfg(unix)]
fn pass_sizes(tx: &tokio::sync::mpsc::Sender<(u8, Vec<u8>)>) {
    use tokio::signal::unix::{SignalKind, signal};
    let Ok(mut resized) = signal(SignalKind::window_change()) else { return };
    let tx = tx.clone();
    tokio::spawn(async move {
        while resized.recv().await.is_some() {
            if let Some(size) = terminal_size()
                && tx.send((wire::RESIZE, serde_json::to_vec(&size).unwrap_or_default())).await.is_err()
            {
                break;
            }
        }
    });
}

/// None on Windows: the engine runs its harnesses with no terminal there.
#[cfg(windows)]
fn terminal_size() -> Option<wire::Pty> {
    None
}

/// No terminal, so none to put in raw mode ([`terminal_size`]).
#[cfg(windows)]
struct RawTerminal;

#[cfg(windows)]
impl RawTerminal {
    fn enter() -> Option<Self> {
        None
    }
}

/// This process's terminal's size, when its input and output are one.
#[cfg(unix)]
fn terminal_size() -> Option<wire::Pty> {
    // SAFETY: isatty and TIOCGWINSZ only read.
    unsafe {
        if libc::isatty(0) != 1 || libc::isatty(1) != 1 {
            return None;
        }
        let mut size: libc::winsize = std::mem::zeroed();
        if libc::ioctl(1, libc::TIOCGWINSZ, &mut size) != 0 {
            return Some(wire::Pty { rows: 24, cols: 80 });
        }
        Some(wire::Pty { rows: size.ws_row.max(1), cols: size.ws_col.max(1) })
    }
}

/// The terminal in raw mode while the harness has one in the VM: its own
/// line discipline there does the echoing and the editing. Put back when
/// dropped.
#[cfg(unix)]
struct RawTerminal(libc::termios);

#[cfg(unix)]
impl RawTerminal {
    fn enter() -> Option<Self> {
        // SAFETY: tcgetattr fills the termios; cfmakeraw and tcsetattr take
        // a valid one for standard input, a terminal.
        unsafe {
            let mut was: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(0, &mut was) != 0 {
                return None;
            }
            let mut raw = was;
            libc::cfmakeraw(&mut raw);
            (libc::tcsetattr(0, libc::TCSANOW, &raw) == 0).then_some(Self(was))
        }
    }
}

#[cfg(unix)]
impl Drop for RawTerminal {
    fn drop(&mut self) {
        // SAFETY: restores what tcgetattr gave.
        unsafe {
            libc::tcsetattr(0, libc::TCSANOW, &self.0);
        }
    }
}

/// Every harness that can run whole in a VM: the variable the engine reads its
/// program from, on every system, and the program's name.
const PROGRAMS: &[(&str, &str)] = &[
    ("CLAUDE_CODE_EXECUTABLE", "claude"),
    ("CODEX_EXECUTABLE", "codex"),
    ("CODEX_SECURITY_EXECUTABLE", super::egress::CODEX_SECURITY),
    ("OPENCODE_EXECUTABLE", "opencode"),
    ("PI_EXECUTABLE", "pi"),
    ("MUSE_EXECUTABLE", "muse"),
    // Antigravity's two: its own server on an account, google's CLI through a gateway.
    ("ANTIGRAVITY_ACP_EXECUTABLE", "agy_acp_server"),
    (zeron_harness::acp::ANTIGRAVITY_CLI_EXECUTABLE_ENV, "antigravity"),
    // Those Pill has a driver for and does not ship ([`NOT_SHIPPED`]), last.
    (zeron_harness::cursor::EXECUTABLE_ENV, super::guest::CURSOR),
    ("DEVIN_EXECUTABLE", "devin"),
    ("FX_EXECUTABLE", "fx"),
    ("GROK_EXECUTABLE", "grok"),
    ("HERMES_EXECUTABLE", "hermes"),
];

/// How many of [`PROGRAMS`], its last, Pill does not ship.
const NOT_SHIPPED: usize = 5;

/// Those of [`PROGRAMS`] a launcher is made for. On Windows none that Pill does
/// not ship: no run of one was ever looked at there, so they are refused, and
/// nothing of theirs is fetched.
pub const LAUNCHED: &[(&str, &str)] = if cfg!(windows) { PROGRAMS.split_at(PROGRAMS.len() - NOT_SHIPPED).0 } else { PROGRAMS };

/// Those whose launcher a Windows node names in its own variables, which every
/// thread's run reads: it stands in front of the machine's own program, and
/// starts that for a thread that is not isolated ([`Launcher`]).
const STANDS_IN_FRONT: [&str; 2] = ["claude", "codex"];

/// Whether an isolated thread's run is itself told the launcher of `name`, with
/// its VM (`VmManager::env_for`), and no other thread's ever is: each on macOS
/// and Linux; on Windows each but those of [`STANDS_IN_FRONT`]. Such a launcher
/// holds no program of the machine's.
pub(super) fn is_told_by_run(name: &str) -> bool {
    cfg!(not(windows)) || !STANDS_IN_FRONT.contains(&name)
}

/// The launcher of the harness `name` of the node whose folder is `data`.
pub(super) fn launcher_of(data: &Path, name: &str) -> std::path::PathBuf {
    launchers_of(data).join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// Takes out of a run's variables what names the program of a harness in
/// [`PROGRAMS`], launched here or not, and the install Codex Security has in a VM
/// ([`zeron_harness::codex_security::GUEST_INSTALL_ENV`]), in any case, as Windows
/// reads names: that is this node's to say, of a thread in an Isolated VM
/// ([`super::VmManager::env_for`]), and nobody else's. A program that a request or
/// a setting named would run in the launcher's place, on this machine, and an
/// install would have its driver read a folder of their choosing.
pub fn without_programs(env: &mut std::collections::BTreeMap<String, String>) {
    let ours = || PROGRAMS.iter().map(|(var, _)| *var).chain([zeron_harness::codex_security::GUEST_INSTALL_ENV]);
    env.retain(|name, _| !ours().any(|var| var.eq_ignore_ascii_case(name)));
}

/// Whether a launcher is made for the harness whose program is `name`.
pub(super) fn is_launched(name: &str) -> bool {
    LAUNCHED.iter().any(|(_, launched)| *launched == name)
}

/// Makes the launchers that put an isolated thread's whole harness in its VM,
/// in `dir`: one for each of [`LAUNCHED`], whether or not this machine has the
/// harness itself, run by `program` (`pill-node`). A launcher holds no program
/// of the machine's, so there is none it could start: with no VM named whole
/// (`PILL_VM`, `PILL_VM_SOCKET`, set only by `VmManager::env_for`) it fails. Only
/// an isolated thread's run is started by one, which that same function names
/// to the engine beside its VM.
///
/// Asked its version with no VM, as the engine asks before a run, it says that
/// of the build pinned for the guest.
#[cfg(unix)]
pub fn write_launchers(dir: &Path, program: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir)?;
    let program = format!("'{}'", program.to_string_lossy().replace('\'', "'\\''"));
    for (_, name) in LAUNCHED {
        let version = super::layer::pinned().iter().find(|pin| pin.program == *name).map(|pin| pin.version.as_str()).unwrap_or_default();
        let script = format!(
            "#!/bin/sh\n\
             # pill: an isolated thread's harness runs in its Isolated VM, or not at all.\n\
             if [ -z \"$PILL_VM\" ] || [ -z \"$PILL_VM_SOCKET\" ]; then\n\
             \x20 if [ -z \"$PILL_VM$PILL_VM_SOCKET\" ] && [ \"$1\" = --version ] && [ -n '{version}' ]; then echo '{version}'; exit 0; fi\n\
             \x20 echo \"pill: {name} does not run: its thread's Isolated VM is not named whole\" >&2\n\
             \x20 exit 126\n\
             fi\n\
             exec {program} vm-exec --socket \"$PILL_VM_SOCKET\" --vm \"$PILL_VM\" --harness --egress \"$PILL_VM_EGRESS\" --mode-file \"$PILL_VM_MODE_FILE\" -- '{name}' \"$@\"\n"
        );
        let part = dir.join(format!("{name}.part"));
        std::fs::write(&part, script)?;
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(&part, dir.join(name))?;
    }
    Ok(())
}

/// Where a node's launchers are, in its engine's folder
/// ([`launchers_of`]).
const LAUNCHERS: &str = "vm-launch";

/// The folder of the launchers of the node whose folder is `data`: in its
/// engine's (`engine`, what `prepare_process` is given), which starts them.
pub(super) fn launchers_of(data: &Path) -> std::path::PathBuf {
    data.join("engine").join(LAUNCHERS)
}

/// Makes the launchers in `<dir>/vm-launch`, `dir` the engine's folder in the
/// node's, and says what each harness's variable is to be from now on (none: to
/// be taken away). Always, whatever the node is set to: an isolated thread's
/// harness runs in its VM or not at all.
///
/// On macOS and Linux each of [`LAUNCHED`] has one ([`write_launchers`]), and the
/// node's own variables are left alone: a thread that is not isolated is started
/// by the harness's own program, found as ever, and an isolated one's run is
/// told its launcher with its VM (`VmManager::env_for`). Only a variable that an
/// earlier node, which this process was started by, set to its launcher is put
/// back to what it was.
///
/// On Windows, for each harness the guest image carries, found on this machine
/// or not: with none in the image, none is made and nothing here changes. One
/// installed later is seen as the node runs (`refresh_launchers`). The node's own
/// variables name those of Claude Code and Codex; every other is told the
/// isolated run alone, as elsewhere ([`is_told_by_run`]).
#[cfg(unix)]
pub fn install_launchers(dir: &Path) -> Vec<(String, Option<std::path::PathBuf>)> {
    let launchers = dir.join(LAUNCHERS);
    let back = LAUNCHED.iter().filter_map(|(var, name)| put_back(std::env::var_os(var)?, name, &launchers).map(|was| ((*var).to_owned(), was))).collect();
    let made = std::env::current_exe().and_then(|program| write_launchers(&launchers, &program));
    if let Err(err) = made {
        // One that is there would be another node's: none is better.
        for (_, name) in LAUNCHED {
            let _ = std::fs::remove_file(launchers.join(name));
        }
        eprintln!("pill-node: the Isolated VM's harness launchers ({}): {err}; no isolated thread runs its harness", launchers.display());
    }
    back
}

/// What the variable of the harness `name`, now `set`, was before an earlier
/// node set it to its launcher: the build the member named, or nothing. None:
/// it is no launcher.
#[cfg(unix)]
fn put_back(set: std::ffi::OsString, name: &str, launchers: &Path) -> Option<Option<std::path::PathBuf>> {
    is_in(Path::new(&set), launchers).then(|| Launcher::read(launchers, name).filter(|was| was.chosen).and_then(|was| was.real).filter(|real| runs_outside(real, launchers)))
}

#[cfg(windows)]
pub fn install_launchers(dir: &Path) -> Vec<(String, Option<std::path::PathBuf>)> {
    // The image is the node's, and where its launchers are is asked of the
    // node's folder too (`routed`).
    let Some(data) = dir.parent().map(super::paths::plain) else { return Vec::new() };
    let made = make_launchers(&data, &super::image::carried(&data));
    // From here on an image installed as the node runs is looked for
    // ([`refresh_launchers`]).
    let _ = ENGINE_OF.set(data);
    made.into_iter().filter(|(name, ..)| !is_told_by_run(name)).map(|(_, var, launcher)| (var.to_owned(), Some(launcher))).collect()
}

/// The folder of the node whose engine this process runs, once
/// [`install_launchers`] was asked for it.
#[cfg(windows)]
static ENGINE_OF: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// The launchers an isolated run is told ([`is_told_by_run`]) that this process
/// made. One an earlier node left is a program of its, and starts nothing.
#[cfg(windows)]
static MADE: std::sync::Mutex<std::collections::BTreeSet<std::path::PathBuf>> = std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Makes the launcher of each harness in `carried` the engine is not started
/// by one for yet, for the node in `data`: each one's name, variable and place.
/// One is made whether or not this machine has the harness itself: an isolated
/// thread's runs in its VM.
#[cfg(windows)]
fn make_launchers(data: &Path, carried: &[String]) -> Vec<(&'static str, &'static str, std::path::PathBuf)> {
    let wanted: Vec<_> = LAUNCHED.iter().filter(|(_, name)| carried.iter().any(|carried| carried == name)).collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let launchers = launchers_of(data);
    let Ok(program) = std::env::current_exe() else { return Vec::new() };
    let mut made = Vec::new();
    for (var, name) in wanted {
        let written = if is_told_by_run(name) {
            put_launcher(&launchers, &program, name).inspect(|path| {
                MADE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(path.clone());
            })
        } else {
            write_launcher_program(&launchers, &program, name, &Launcher::on_machine(var, name, &launchers))
        };
        match written {
            Ok(path) => made.push((*name, *var, path)),
            Err(err) => eprintln!("pill-node: the Isolated VM's launcher of {name} ({}): {err}; no isolated thread runs it here", launchers.display()),
        }
    }
    made
}

/// The launchers of the harnesses there are for a guest now (`carried`) and
/// were not as this node started (an image installed beside it by `pill-node
/// vm image install`, a harness the node fetched): made, and the engine told of
/// them, so its isolated threads run without the node being started again.
/// Whether any was. Nothing in a process that runs no node's engine, or
/// another node's.
///
/// The engine reads a harness's variable each time it starts one, so what
/// runs already goes on as it is.
#[cfg(windows)]
pub(super) fn refresh_launchers(data: &Path, carried: &[String]) -> bool {
    if ENGINE_OF.get().is_none_or(|of| of != data) {
        return false;
    }
    let there = routed(data, carried);
    let new: Vec<String> = carried.iter().filter(|name| !there.iter().any(|there| there == name)).cloned().collect();
    let made = make_launchers(data, &new);
    for (name, var, launcher) in &made {
        tracing::info!(launcher = %launcher.display(), "a harness there is for the guest runs in isolated threads from now on");
        if is_told_by_run(name) {
            continue;
        }
        // SAFETY: Windows alone, where `std::env::set_var` is documented as safe
        // whatever other threads do: it and every Rust reader (the engine's are)
        // use the system's own locked calls. C code's `getenv` reads the copy
        // its runtime took as it started, so it is never raced, only not told.
        unsafe { std::env::set_var(var, launcher) };
    }
    !made.is_empty()
}

/// What is known of the harness a launcher stands in front of, kept beside it
/// as `<name>.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Launcher {
    /// The harness's own program, for a thread that is not isolated. None: the
    /// machine had none when the launcher was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub real: Option<std::path::PathBuf>,
    /// The member named `real` themselves, in the variable the launcher is now
    /// in: a build of theirs, never replaced by another.
    #[serde(default)]
    pub chosen: bool,
}

impl Launcher {
    /// The harness `name` as this machine has it, whose variable is `var`.
    #[cfg(windows)]
    fn on_machine(var: &str, name: &str, launchers: &Path) -> Self {
        Self::on_machine_set(std::env::var_os(var), var, name, launchers)
    }

    /// As `Launcher::on_machine`, the variable `var` being `set`.
    #[cfg(any(windows, test))]
    fn on_machine_set(set: Option<std::ffi::OsString>, var: &str, name: &str, launchers: &Path) -> Self {
        let set = set.map(std::path::PathBuf::from).filter(|p| !p.as_os_str().is_empty());
        if let Some(real) = set.as_ref().filter(|p| runs_outside(p, launchers)) {
            return Self { real: Some(real.clone()), chosen: true };
        }
        // Started with the variables of a node before it, whose launcher took
        // the member's own build out of this one.
        if set.is_some_and(|p| is_in(&p, launchers))
            && let Some(before) = Self::read(launchers, name)
            && before.chosen
            && before.real.as_ref().is_some_and(|p| runs_outside(p, launchers))
        {
            return before;
        }
        Self { real: find_on_machine(var, name, launchers), chosen: false }
    }

    fn read(launchers: &Path, name: &str) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(launchers.join(format!("{name}.json"))).ok()?).ok()
    }

    /// The harness behind the launcher now: installed, or moved, since the
    /// launcher was made, it is looked for again. A build the member named is
    /// that one or none.
    fn behind(self, var: &str, name: &str, launchers: &Path) -> Option<std::path::PathBuf> {
        if self.stands(launchers) { self.real } else { find_on_machine(var, name, launchers) }
    }

    /// Whether [`Self::behind`] gives none, `path` being this process's
    /// `PATH`: only looked for, no harness asked its version, as this is asked
    /// before every turn, on the runtime's own threads.
    fn nothing_behind(&self, var: &str, name: &str, launchers: &Path, path: &std::ffi::OsStr) -> bool {
        !self.stands(launchers) && named(var, launchers).is_none() && all_with_path(name, launchers, path).is_empty()
    }

    /// Whether the harness noted as the one behind the launcher still is.
    fn stands(&self, launchers: &Path) -> bool {
        self.real.as_ref().is_some_and(|real| self.chosen || runs_outside(real, launchers))
    }

    /// Written whole or not at all, for this user alone.
    #[cfg(any(windows, test))]
    fn write(&self, launchers: &Path, name: &str) -> std::io::Result<()> {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        let part = launchers.join(format!("{name}.json.part"));
        let _ = std::fs::remove_file(&part);
        let mut out = OsStorage.create_file_private(&part)?;
        out.write_all(&serde_json::to_vec(self)?)?;
        drop(out);
        OsStorage.replace_atomic(&part, &launchers.join(format!("{name}.json")))
    }
}

/// Whether `set`, what a harness's variable says, is only the launcher the
/// node in `data` put there, in front of no build the member named: such a
/// harness is found and updated as if the variable were not set.
pub fn only_a_launcher(data: &Path, set: &std::ffi::OsStr) -> bool {
    let (path, launchers) = (Path::new(set), launchers_of(data));
    is_in(path, &launchers) && path.file_stem().and_then(|name| name.to_str()).and_then(|name| Launcher::read(&launchers, name)).is_some_and(|launcher| !launcher.chosen)
}

/// Whether all this machine has of `harness` is the launcher the node in `data`
/// put in its variable, with no harness behind it: it runs in isolated threads,
/// and nowhere else.
pub fn is_launcher_alone(data: &Path, harness: &str) -> bool {
    let Some((var, name)) = crate::harness_install::override_var(harness).and_then(|var| LAUNCHED.iter().find(|(launched, _)| *launched == var)) else { return false };
    std::env::var_os(var).is_some_and(|set| alone(data, var, name, &set))
}

fn alone(data: &Path, var: &str, name: &str, set: &std::ffi::OsStr) -> bool {
    let launchers = launchers_of(data);
    is_in(Path::new(set), &launchers) && Launcher::read(&launchers, name).is_some_and(|launcher| launcher.nothing_behind(var, name, &launchers, &std::env::var_os("PATH").unwrap_or_default()))
}

/// The harness on this machine that `program` starts, `program` being one of the
/// launchers in the engine's folder `engine`: the very one a thread that is not
/// isolated runs ([`Launcher::behind`]), so that what the engine checks and
/// updates is what runs. An error, in words for the member: there is none.
/// None: `program` is no launcher of this node's.
pub fn behind_launcher(engine: &Path, program: &Path) -> Option<Result<std::path::PathBuf, String>> {
    let launchers = engine.join(LAUNCHERS);
    if !is_in(program, &launchers) {
        return None;
    }
    let called = program.file_stem()?.to_str()?;
    let (var, name) = LAUNCHED.iter().find(|(_, name)| name.eq_ignore_ascii_case(called))?;
    Some(installed_behind(&launchers, var, name))
}

fn installed_behind(launchers: &Path, var: &str, name: &str) -> Result<std::path::PathBuf, String> {
    let launcher = Launcher::read(launchers, name).ok_or_else(|| format!("where {name} is on this machine could not be read"))?;
    launcher.behind(var, name, launchers).filter(|real| runs_outside(real, launchers)).ok_or_else(|| format!("{name} is not installed on this machine: here it runs in isolated threads alone, until it is"))
}

/// Windows runs no script as a program, and a batch file spoils the arguments
/// it passes on: a launcher there is `program` (this one, `pill-node`) by the
/// harness's name, which knows itself by where it is ([`launched`]). In a
/// folder of this user's alone.
#[cfg(windows)]
pub fn write_launcher_program(dir: &Path, program: &Path, name: &str, launcher: &Launcher) -> std::io::Result<std::path::PathBuf> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    OsStorage.ensure_dir_private(dir)?;
    launcher.write(dir, name)?;
    put_launcher(dir, program, name)
}

/// The program alone of [`write_launcher_program`], with no word of a harness of
/// the machine's: there is none it could start.
#[cfg(windows)]
fn put_launcher(dir: &Path, program: &Path, name: &str) -> std::io::Result<std::path::PathBuf> {
    use pill_platform::sealed_root::FileIdentity;
    use pill_platform::storage::{OsStorage, PrivateStorage};
    OsStorage.ensure_dir_private(dir)?;
    let path = dir.join(format!("{name}.exe"));
    // The very program running now already: one in use is not made again.
    let same = |a: &Path, b: &Path| matches!((FileIdentity::of_path_unless_link(a), FileIdentity::of_path_unless_link(b)), (Ok(Some(a)), Ok(Some(b))) if a == b);
    if !same(&path, program) {
        match std::fs::remove_file(&path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        // The same file by another name, or a copy on another disk.
        if std::fs::hard_link(program, &path).is_err() {
            std::fs::copy(program, &path)?;
        }
    }
    Ok(path)
}

/// What an npm batch file (`codex.cmd`), or one Pill's own installer wrote, runs, to be started in its place as
/// the engine starts it (`zeron_harness`' own launch): the program and what
/// goes before the caller's arguments. `cmd.exe`, which would run the batch
/// file, takes no line breaks in an argument and no line past 8,191
/// characters. `None`: no batch file of either's, or one whose program is gone;
/// it is then started as it is.
///
/// A `node` script's own options are not told by the engine's reader; neither
/// harness's has any.
#[cfg(any(windows, test))]
fn behind_npm(shim: &Path, path: Option<&std::ffi::OsStr>) -> Option<(std::path::PathBuf, Vec<std::ffi::OsString>)> {
    if let Some(managed) = zeron_harness::managed_wrapper(shim).filter(|wrapper| wrapper.intact()) {
        let target = managed.target;
        return Some(match managed.node {
            Some((node, args)) => (node, args.into_iter().map(std::ffi::OsString::from).chain([target.into_os_string()]).collect()),
            None => (target, Vec::new()),
        });
    }
    let target = zeron_harness::process::npm_shim_target(shim).filter(|target| target.is_file())?;
    if target.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("com")) {
        return Some((target, Vec::new()));
    }
    // The one beside the batch file first, as the batch file itself has it.
    let beside = shim.parent().map(Path::to_path_buf);
    let node = beside.into_iter().chain(path.into_iter().flat_map(std::env::split_paths)).filter(|dir| dir.is_absolute()).map(|dir| dir.join("node.exe")).find(|node| node.is_file())?;
    Some((node, vec![target.into_os_string()]))
}

/// A run of a thread that is not isolated: the harness's own program, as the
/// engine would have started it with no launcher there.
#[cfg(windows)]
fn on_this_machine(launchers: &Path, var: &str, name: &str, args: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    let launcher = match std::fs::read(launchers.join(format!("{name}.json"))).map_err(|err| err.to_string()).and_then(|says| serde_json::from_slice::<Launcher>(&says).map_err(|err| err.to_string())) {
        Ok(launcher) => launcher,
        Err(why) => {
            eprintln!("pill: where {name} is on this machine could not be read: {why}");
            return 126;
        }
    };
    let Some(real) = launcher.behind(var, name, launchers) else {
        eprintln!("pill: {name} is not installed on this machine: here it runs in isolated threads alone, until it is");
        return 127;
    };
    let (program, first) = behind_npm(&real, std::env::var_os("PATH").as_deref()).unwrap_or((real, Vec::new()));
    match crate::process::spawn_std(std::process::Command::new(&program).args(first).args(args)).and_then(|mut run| run.wait()) {
        Ok(status) => status.code().unwrap_or(1),
        Err(err) => {
            eprintln!("pill: {} could not start: {err}", program.display());
            126
        }
    }
}

/// Whether this process is a launcher ([`write_launcher_program`]), and then
/// what its run came to: asked first thing in `main`. Known by where the
/// program running is and what is beside it, never by what it was called by
/// or where it was started. An isolated thread's run is its harness's in the
/// VM; any other is the harness's own program, as it would have been started.
#[cfg(windows)]
pub fn launched() -> Option<i32> {
    let me = std::env::current_exe().ok()?;
    let (dir, name) = (me.parent()?, me.file_stem()?.to_str()?);
    if dir.file_name()? != LAUNCHERS {
        return None;
    }
    let (var, name) = LAUNCHED.iter().find(|(_, launched)| launched.eq_ignore_ascii_case(name))?;
    // One that is no Unicode is there all the same: it names no VM, and so
    // never says that the thread has none.
    let given = |var: &str| std::env::var_os(var).filter(|value| !value.is_empty()).map(|value| value.into_string().unwrap_or_default());
    let mut args = std::env::args_os().skip(1);
    let pinned = super::layer::pinned().iter().find(|pin| pin.program == *name).map(|pin| pin.version.as_str());
    Some(match (given("PILL_VM"), given("PILL_VM_SOCKET")) {
        (None, None) if !is_told_by_run(name) => on_this_machine(dir, var, name, args),
        // Asked its version, as the engine asks before a run: that of the build
        // pinned for the guest, as elsewhere (`write_launchers`).
        (None, None) if pinned.is_some() && args.next().is_some_and(|first| first == "--version") => {
            println!("{}", pinned.unwrap_or_default());
            0
        }
        (Some(vm), Some(socket)) if !vm.is_empty() && !socket.is_empty() => match args.map(|arg| arg.into_string()).collect::<Result<Vec<String>, _>>() {
            Ok(args) => {
                let mut all = vec!["--socket".to_owned(), socket, "--vm".to_owned(), vm, "--harness".to_owned()];
                for (flag, var) in [("--egress", "PILL_VM_EGRESS"), ("--mode-file", "PILL_VM_MODE_FILE")] {
                    all.extend([flag.to_owned(), given(var).unwrap_or_default()]);
                }
                all.extend(["--".to_owned(), (*name).to_owned()]);
                all.extend(args);
                client(&all)
            }
            Err(arg) => {
                eprintln!("pill: an argument that is not Unicode: {}", arg.display());
                2
            }
        },
        // Half of what says a thread is isolated: never taken for none of it.
        _ => {
            eprintln!("pill: {name} does not run: its thread's Isolated VM is not named whole");
            126
        }
    })
}

/// The harnesses an isolated thread may run on this machine, by their
/// programs' names: those `carried` for the guest whose launcher the engine
/// starts them by. A harness started any other way would run on the machine.
///
/// Where an isolated run is told its launcher ([`is_told_by_run`]), that has to
/// be there, and on Windows to be this very node's; else it is what the node's
/// own variables say.
pub fn routed(data: &Path, carried: &[String]) -> Vec<&'static str> {
    routed_by(data, carried, |var| {
        let (_, name) = LAUNCHED.iter().find(|(names, _)| *names == var)?;
        if !is_told_by_run(name) {
            return std::env::var_os(var);
        }
        let launcher = launcher_of(data, name);
        #[cfg(windows)]
        if !MADE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&launcher) {
            return None;
        }
        Some(launcher.into_os_string())
    })
}

fn routed_by(data: &Path, carried: &[String], var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Vec<&'static str> {
    LAUNCHED
        .iter()
        .filter(|(_, name)| carried.iter().any(|carried| carried == name))
        .filter(|(names, name)| {
            let launcher = launcher_of(data, name);
            var(names).is_some_and(|set| Path::new(&set) == launcher) && launcher.is_file()
        })
        .map(|(_, name)| *name)
        .collect()
}

/// Where a harness's program is on the machine: what its variable names,
/// else what Pill itself installed (`pill-node install-harness`, beside the
/// launchers in the engine's folder), what is on `PATH` and what is in the
/// usual folders: of several the newest, and the first of equals, as the
/// engine and Settings pick it. Never a launcher.
pub fn find_on_machine(var: &str, name: &str, launchers: &Path) -> Option<std::path::PathBuf> {
    find_with_path(var, name, launchers, &std::env::var_os("PATH").unwrap_or_default())
}

/// [`find_on_machine`], with `path` for this process's `PATH`.
fn find_with_path(var: &str, name: &str, launchers: &Path, path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    if let Some(set) = named(var, launchers) {
        return Some(set);
    }
    let found = zeron_harness::newest_candidate(all_with_path(name, launchers, path))?;
    // npm's batch file for Claude Code: its own program is started in its
    // place where there is one.
    #[cfg(windows)]
    if name == "claude" && found.extension().is_some_and(|ext| ext == "cmd") {
        let native = found.parent().map(|dir| dir.join("node_modules").join("@anthropic-ai").join("claude-code").join("bin").join("claude.exe"));
        return Some(native.filter(|native| native.is_file()).unwrap_or(found));
    }
    Some(found)
}

/// The program the variable `var` names, where it is one a launcher may start.
fn named(var: &str, launchers: &Path) -> Option<std::path::PathBuf> {
    std::env::var_os(var).map(std::path::PathBuf::from).filter(|p| runs_outside(p, launchers))
}

/// Every one there is to pick from where none is [`named`], in the order they
/// are looked for. Of `path` its absolute folders alone, as the engine looks
/// (any other would be looked up from the folder this happens to run in).
/// None is run.
fn all_with_path(name: &str, launchers: &Path, path: &std::ffi::OsStr) -> Vec<std::path::PathBuf> {
    let runnable = |p: &Path| runs_outside(p, launchers);
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(std::path::PathBuf::from);
    let managed = std::env::var_os(crate::harness_install::MANAGED_HARNESS_BIN_VAR).filter(|dir| !dir.is_empty()).map(std::path::PathBuf::from);
    let managed = managed.into_iter().chain(launchers.parent().map(|engine| engine.join("harnesses").join("bin")));
    #[cfg(windows)]
    {
        // As the engine finds one: the program itself, or npm's batch file for
        // it.
        let npm = std::env::var_os("APPDATA").map(|dir| std::path::PathBuf::from(dir).join("npm"));
        managed
            .chain(std::env::split_paths(path))
            .chain(home.iter().flat_map(|h| [h.join(".local").join("bin"), h.join(".claude").join("local"), h.join(".codex").join("bin")]))
            .chain(npm)
            .filter(|dir| dir.is_absolute())
            .flat_map(|dir| [dir.join(format!("{name}.exe")), dir.join(format!("{name}.cmd"))])
            .filter(|p| runnable(p))
            .collect()
    }
    #[cfg(not(windows))]
    managed
        .chain(std::env::split_paths(path).filter(|dir| dir.is_absolute()))
        .chain(home.iter().flat_map(|h| [h.join(".local/bin"), h.join(".claude/local"), h.join(".npm-global/bin")]))
        .chain([std::path::PathBuf::from("/opt/homebrew/bin"), std::path::PathBuf::from("/usr/local/bin"), std::path::PathBuf::from("/usr/bin")])
        .map(|dir| dir.join(name))
        .filter(|p| runnable(p))
        .collect()
}

/// Whether `path` is in the folder `dir`, however either is spelled, on a
/// system that reads one folder many ways.
fn is_in(path: &Path, dir: &Path) -> bool {
    let at = |p: &Path| super::told(&super::paths::resolved(p));
    path.starts_with(dir) || at(path).starts_with(at(dir))
}

/// Whether `path` is a program, and none of the `launchers`; nor a command
/// Pill installed whose own file or Node.js was taken away since.
fn runs_outside(path: &Path, launchers: &Path) -> bool {
    !is_in(path, launchers) && std::fs::metadata(path).is_ok_and(|m| m.is_file() && is_runnable(&m)) && zeron_harness::managed_wrapper(path).is_none_or(|wrapper| wrapper.intact())
}

/// Whether a file's mode lets it run: any execute bit (Unix); any file
/// elsewhere, where no such bit is kept.
fn is_runnable(meta: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_and_the_machines_paths_stay_out_of_the_vm() {
        let env = request_env(
            [("ANTHROPIC_API_KEY", "x"), ("GH_TOKEN", "x"), ("OPENAI_APIKEY", "x"), ("AWS_SECRET_ACCESS_KEY", "x"), ("SSH_AUTH_SOCK", "x"), ("PATH", "/x"), ("HOME", "/h"), ("PILL_NODE_KEY", "x"), ("GIT_AUTHOR_NAME", "Ada"), ("PILL_THREAD", "thr")]
                .into_iter()
                .map(|(a, b)| (a.to_owned(), b.to_owned())),
        );
        assert_eq!(env.keys().map(String::as_str).collect::<Vec<_>>(), vec!["GIT_AUTHOR_NAME", "PILL_THREAD"]);
    }

    /// No request or setting names a harness's program, nor Codex Security's
    /// install in a VM: on every system, those with no launcher on Windows among
    /// them, and in any case.
    #[test]
    fn no_harnesss_program_is_named_by_a_run_on_any_system() {
        let names = [
            "CLAUDE_CODE_EXECUTABLE", "CODEX_EXECUTABLE", "CODEX_SECURITY_EXECUTABLE", "OPENCODE_EXECUTABLE", "PI_EXECUTABLE", "MUSE_EXECUTABLE", "ANTIGRAVITY_ACP_EXECUTABLE",
            "ANTIGRAVITY_CLI_EXECUTABLE", "CURSOR_SDK_SHIM_EXECUTABLE", "DEVIN_EXECUTABLE", "FX_EXECUTABLE", "GROK_EXECUTABLE", "HERMES_EXECUTABLE",
        ];
        assert_eq!(PROGRAMS.iter().map(|(var, _)| *var).collect::<Vec<_>>(), names);
        let unshipped = ["cursor-sdk", "devin", "fx", "grok", "hermes"];
        assert_eq!(PROGRAMS[PROGRAMS.len() - NOT_SHIPPED..].iter().map(|(_, name)| *name).collect::<Vec<_>>(), unshipped);
        assert_eq!(unshipped.map(is_launched), [cfg!(not(windows)); 5]);
        let mut env: std::collections::BTreeMap<String, String> = names
            .into_iter()
            .chain(["ZERON_CODEX_SECURITY_GUEST"])
            .flat_map(|name| [name.to_owned(), name.to_lowercase(), format!("{}{}", &name[..1], name[1..].to_lowercase())])
            .chain(["KEPT_EXECUTABLE".to_owned()])
            .map(|name| (name, "/x".to_owned()))
            .collect();
        without_programs(&mut env);
        assert_eq!(env.keys().collect::<Vec<_>>(), ["KEPT_EXECUTABLE"]);
    }

    /// The scans of the VM before are copied back before a scan's CLI alone: what
    /// binds a scan runs amid one, and ends with nothing kept from under it.
    #[test]
    fn only_a_scans_cli_copies_the_scans_of_the_vm_before() {
        let copies = |args: &[&str]| {
            let argv: Vec<String> = std::iter::once("codex-security").chain(args.iter().copied()).map(str::to_owned).collect();
            super::super::sessions::started_by(&codex_security_beside(&argv, "/tmp/vm").unwrap()).map(|of| of.harness)
        };
        assert_eq!(copies(&["scan", "--host"]), Some("codex-security"));
        assert_eq!(copies(&["set-scan-thread", "scan-1", "thread-1"]), None);
        // Its Codex's too, and as a Windows machine starts that: by a second shell.
        let codex = codex_security_argv(["codex-security", "app-server"].map(str::to_owned).into(), "/tmp/vm");
        let wrapped = with_kept_sessions("codex-security", "/tmp/vm", &codex).unwrap();
        for argv in [codex, wrapped] {
            assert_eq!(super::super::sessions::started_by(&argv).map(|of| of.harness), Some("codex-security"), "{argv:?}");
        }
    }

    /// Only the shell that finds no harness says it ran nowhere: one that ran and
    /// exits as a shell does of a program that is not there, ran.
    #[test]
    fn a_harness_that_exits_127_ran_in_the_vm() {
        let file = std::env::temp_dir().join(format!("pill-mode-{}", uuid::Uuid::new_v4().simple()));
        let args = HarnessArgs { mode_file: Some(file.clone()), ..Default::default() };
        let exits = |code, in_a_shell| {
            std::fs::write(&file, "{}").unwrap();
            let code = ended(&args, "muse", in_a_shell, Ok(Outcome::Exit(Exit { code, signal: None })));
            (code, file.exists())
        };
        assert_eq!(exits(127, true), (127, true));
        assert_eq!(exits(127, false), (127, true));
        assert_eq!(exits(NOT_THERE, true), (127, false));
        // (Of a harness no shell started, it is its own.)
        assert_eq!(exits(NOT_THERE, false), (NOT_THERE, true));
        assert_eq!(exits(0, true), (0, true));
        let _ = std::fs::remove_file(&file);
    }

    /// The mode file is in the VM's folder, which its VMM may write: what was put
    /// in its place is not followed, waited on or read without end, and the next
    /// record is written over it, never through it.
    #[cfg(unix)]
    #[test]
    fn a_mode_file_swapped_for_something_else_says_nothing_and_holds_nobody() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("pill-mode-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, outside) = (dir.join(crate::vm::MODE_FILE), dir.join("outside"));
        let read = || {
            let (tell, told) = std::sync::mpsc::channel();
            let file = file.clone();
            std::thread::spawn(move || tell.send(read_mode(&file)));
            told.recv_timeout(std::time::Duration::from_secs(10)).expect("the mode file was waited on")
        };
        write_mode(Some(&file), IsolationMode::Harness, "claude", None);
        assert_eq!(read().map(|record| (record.mode, record.harness)), Some((IsolationMode::Harness, "claude".into())));
        std::fs::rename(&file, &outside).unwrap();
        let kept = std::fs::read(&outside).unwrap();
        symlink(&outside, &file).unwrap();
        assert_eq!(read(), None, "a link");
        std::fs::remove_file(&file).unwrap();
        let pipe = std::ffi::CString::new(file.to_str().unwrap()).unwrap();
        // SAFETY: mkfifo(3) of a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        assert_eq!(read(), None, "a pipe");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert_eq!(read(), None, "a folder");
        std::fs::remove_dir(&file).unwrap();
        // Without end: read so far and no further.
        std::fs::File::create(&file).unwrap().set_len(1 << 40).unwrap();
        assert_eq!(read(), None);
        // The part it is written by, guessed and linked elsewhere.
        symlink(&outside, dir.join(format!("harness-mode.{}.part", std::process::id()))).unwrap();
        write_mode(Some(&file), IsolationMode::Harness, "codex", None);
        assert_eq!(read().map(|record| record.harness), Some("codex".into()));
        assert_eq!(std::fs::read(&outside).unwrap(), kept, "what a link led to is as it was");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where a Windows machine's `C:\x` is in the guest, on every system.
    fn on_mnt(path: &str) -> Option<String> {
        let plain = path.strip_prefix(r"\\?\").unwrap_or(path);
        Some(format!("/mnt/{}{}", plain[..1].to_ascii_lowercase(), plain[2..].replace('\\', "/")))
    }

    fn told(message: &serde_json::Value) -> serde_json::Value {
        let line = with_guest_paths(format!("{message}\n").into_bytes(), on_mnt);
        assert_eq!(line.iter().filter(|byte| **byte == b'\n').count(), 1, "one line still");
        assert_eq!(line.last(), Some(&b'\n'));
        serde_json::from_slice(&line).unwrap()
    }

    #[test]
    fn codex_in_the_guest_is_told_each_path_of_the_machines_as_it_sees_it() {
        use serde_json::json;
        let (here, there) = (r"C:\Users\ada\my work", "/mnt/c/Users/ada/my work");
        for method in ["thread/start", "thread/resume", "thread/fork", "config/read"] {
            let ask = |cwd: &str| json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": { "cwd": cwd, "threadId": "t", "config": { "a": 1.5 } } });
            assert_eq!(told(&ask(here)), ask(there), "{method}");
            assert_eq!(told(&ask(r"\\?\C:\Users\ada\my work")), ask(there), "{method}, as Windows resolves it");
        }
        let lists = |path: &str| json!({ "id": 1, "method": "skills/list", "params": { "cwds": [path, "/home/pill"], "extraRoots": [path], "runtimeWorkspaceRoots": [path] } });
        assert_eq!(told(&lists("D:/x")), lists("/mnt/d/x"));
        let turn = |picture: &str, skill: &str, root: &str| {
            json!({ "id": 2, "method": "turn/start", "params": {
                "input": [
                    // What is said stays as it was said.
                    { "type": "text", "text": r"read C:\Users\ada\notes.txt" },
                    { "type": "localImage", "path": picture },
                    { "type": "skill", "name": "review", "path": skill },
                    { "type": "mention", "name": "x", "path": "app://x" }
                ],
                "sandboxPolicy": { "type": "workspaceWrite", "networkAccess": true, "writableRoots": [root] }
            } })
        };
        assert_eq!(told(&turn(r"C:\a\p.png", r"C:\s\SKILL.md", r"C:\r")), turn("/mnt/c/a/p.png", "/mnt/c/s/SKILL.md", "/mnt/c/r"));
        // The last line of its input may have no end.
        assert!(!with_guest_paths(json!({ "method": "thread/start", "params": { "cwd": "C:/x" } }).to_string().into_bytes(), on_mnt).ends_with(b"\n"));
    }

    /// Byte for byte: spaces, the order of names and all.
    #[test]
    fn what_names_no_path_of_the_machines_reaches_codex_as_it_was() {
        for line in [
            "",
            "\n",
            "not json: C:\\x\n",
            r#"{ "method":"turn/start", "id":3, "params":{ "input":[{"type":"text","text":"C:\\x and https://a.example/"}] } }"#,
            // The guest's own, and an address.
            r#"{ "method":"thread/start", "params":{ "cwd":"/mnt/c/x:/y", "b":1, "a":2 } }"#,
            r#"{ "method":"turn/start", "params":{ "input":[{"type":"image","url":"https://a.example/c:/x"}] } }"#,
            // An answer to what Codex asked, whatever it holds.
            r#"{ "id":4, "result":{ "cwd":"C:\\x" } }"#,
            r#"{ "id":4, "params":{ "cwd":"C:\\x" } }"#,
            // None of a drive's: a name with a colon, a share, no path at all.
            r#"{ "method":"thread/start", "params":{ "cwd":"ab:/x" } }"#,
            r#"{ "method":"thread/start", "params":{ "cwd":"\\\\server\\share:\\x" } }"#,
            r#"{ "method":"thread/start", "params":{ "cwd":null, "note":"C:\\x" } }"#,
            r#"{ "method":"thread/start", "params":["C:\\x"] }"#,
            // A kind of item whose `path` is not said to be a file's.
            r#"{ "method":"turn/start", "params":{ "input":[{"type":"mention","path":"C:\\x"}] } }"#,
        ] {
            assert_eq!(String::from_utf8(with_guest_paths(line.as_bytes().to_vec(), on_mnt)).unwrap(), line);
        }
        let refused = r#"{ "method":"thread/start", "params":{ "cwd":"C:\\x" } }"#;
        assert_eq!(with_guest_paths(refused.as_bytes().to_vec(), |_| None), refused.as_bytes(), "one the guest has no path for");
    }

    /// With the machine's own files: a folder the VM shares, and one it does not.
    #[cfg(windows)]
    #[test]
    fn only_what_the_vm_shares_is_named_to_codex_as_the_guest_sees_it() {
        use serde_json::json;
        let top = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let (work, beside) = (top.join("work"), top.join("work-beside"));
        for dir in [&work, &beside] {
            std::fs::create_dir_all(dir.join("Skill")).unwrap();
            std::fs::write(dir.join("p.png"), b"x").unwrap();
        }
        let shares = resolved_shares(&[&work]);
        let seen = super::super::paths::guest_cwd(&work).unwrap();
        let turn = |picture: String, skill: String| json!({ "id": 1, "method": "turn/start", "params": { "input": [{ "type": "localImage", "path": picture }, { "type": "skill", "name": "s", "path": skill }] } });
        let told = |message: &serde_json::Value| serde_json::from_slice::<serde_json::Value>(&with_guest_paths(message.to_string().into_bytes(), |path| guest_path_in(path, &shares))).unwrap();
        let on = |dir: &Path, name: &str| dir.join(name).to_str().unwrap().to_owned();
        // In the letter case the folder has, which is the guest's.
        assert_eq!(told(&turn(on(&work, "p.png"), on(&work, "SKILL"))), turn(format!("{seen}/p.png"), format!("{seen}/Skill")));
        // Beside it, or out of it by `..`: as it was, and not where it leads.
        let out = turn(on(&beside, "p.png"), on(&work, r"..\work-beside\skill"));
        assert_eq!(told(&out), out);
        let _ = std::fs::remove_dir_all(&top);
    }

    /// A run told no home of Codex's has the person's own, as its sign-in does; and one
    /// with neither, or no home in the guest, has no picture taken, and is still told.
    #[test]
    fn a_runs_pictures_go_to_the_home_its_sign_in_is_read_from() {
        let full = |path: &str| std::env::temp_dir().join(path).display().to_string();
        let vars = |said: &[(&str, String)]| -> std::collections::BTreeMap<String, String> { said.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect() };
        let homes = super::super::egress::CodexHomes { config: String::new(), root: "/scratch".into(), dir: "pill-codex-home-1".into() };
        let to = |said: &[(&str, String)]| pictures_of(&vars(said), Some(&homes), Path::new("/tmp-here")).way().map(|way| (way.scratch.clone(), way.home.clone(), way.to.clone()));
        let at = |home: std::path::PathBuf| Some((std::path::PathBuf::from("/tmp-here"), "pill-codex-home-1".to_owned(), home.join("generated_images")));
        let (own, person) = (full("codex"), full("ada"));
        assert_eq!(to(&[("CODEX_HOME", own.clone()), ("HOME", person.clone())]), at(own.clone().into()));
        for home in ["HOME", "USERPROFILE"] {
            assert_eq!(to(&[("CODEX_HOME", String::new()), (home, person.clone())]), at(Path::new(&person).join(".codex")));
        }
        for none in [vec![], vec![("CODEX_HOME", "codex".to_owned()), ("HOME", person)]] {
            assert_eq!(to(&none), None, "{none:?}");
        }
        assert!(pictures_of(&vars(&[("CODEX_HOME", own)]), None, Path::new("/tmp-here")).way().is_none());
    }

    #[test]
    fn only_codexs_app_server_is_told_the_guests_paths() {
        let argv = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert!(is_codex_app_server("codex", &argv(&["codex", "app-server"])));
        // What it is given to read is a prompt, which may well name a path.
        assert!(!is_codex_app_server("codex", &argv(&["codex", "exec", "app-server"])));
        assert!(!is_codex_app_server("codex", &argv(&["codex"])));
        assert!(!is_codex_app_server("claude", &argv(&["claude", "app-server"])));
        assert!(is_codex_app_server("codex-security", &argv(&["codex-security", "app-server"])));
        for (name, told) in [("muse", true), ("antigravity", true), ("agy_acp_server", true), ("pi", false), ("opencode", false), ("claude", false)] {
            assert_eq!(is_told_paths(name, &argv(&[name, "serve"])), told, "{name}");
        }
    }

    #[test]
    fn muse_and_antigravity_in_the_guest_are_told_each_path_as_it_sees_it() {
        use serde_json::json;
        let (here, there) = (r"C:\Users\ada\my work", "/mnt/c/Users/ada/my work");
        let start = |root: &str| json!({ "jsonrpc": "2.0", "id": 2, "method": "session/start", "params": { "sessionId": "s", "workspaceRoot": root, "config": { "admitSessionMcpServers": true } } });
        assert_eq!(told(&start(r"\\?\C:\Users\ada\my work")), start(there), "as its driver has Windows resolve it");
        let turn = |root: &str| json!({ "id": 3, "method": "turn/start", "params": { "input": [{ "type": "text", "text": here }], "displayText": here, "workspaceRoots": [root] } });
        assert_eq!(told(&turn(here)), turn(there));
        for method in ["session/new", "session/load", "session/resume"] {
            let open = |cwd: &str| json!({ "id": 1, "method": method, "params": { "cwd": cwd, "mcpServers": [], "additionalDirectories": [cwd, "/mnt/d"] } });
            assert_eq!(told(&open(here)), open(there), "{method}");
        }
    }

    #[test]
    fn opencodes_folders_of_skills_are_named_as_the_guest_sees_them() {
        let vars = |skills: &str| std::collections::BTreeMap::from([("OPENCODE_CONFIG_CONTENT".to_owned(), format!(r#"{{"model":"C:\\x","skills":{skills}}}"#))]);
        let mut said = vars(r#"["C:\\data\\skills","https://skills.example/x"]"#);
        skills_as_seen(&mut said, |path| path.starts_with("C:").then(|| on_mnt(path)).flatten());
        assert_eq!(said, vars(r#"["/mnt/c/data/skills","https://skills.example/x"]"#));
        for other in ["{}", "null"] {
            let mut said = vars(other);
            skills_as_seen(&mut said, on_mnt);
            assert_eq!(said, vars(other));
        }
    }

    #[test]
    fn a_url_with_a_password_and_a_proxy_on_this_machine_stay_out_whatever_their_names() {
        let env = request_env(
            [
                ("HTTPS_PROXY", "http://ada:hunter2@proxy.example:3128"),
                ("PIP_INDEX_URL", "https://__token__:pypi-AgEI@upload.pypi.org/simple"),
                ("MIRRORS", "https://a.example/x, https://u:p@b.example/y"),
                ("http_proxy", "http://127.0.0.1:8080"),
                ("ALL_PROXY", "socks5://localhost:1080"),
                ("https_proxy", "http://[::1]:3128"),
                ("HTTP_PROXY", "proxy.corp.example:3128"),
                ("NO_PROXY", "localhost,127.0.0.1"),
                ("GIT_CLONE_URL", "https://ada@github.com/ada/x"),
                ("DOCS", "https://example.com/a?b=c"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned())),
        );
        let kept: Vec<&str> = env.keys().map(String::as_str).collect();
        // A user with no password, a proxy elsewhere, a plain URL stay.
        assert_eq!(kept, ["DOCS", "GIT_CLONE_URL", "HTTP_PROXY", "NO_PROXY"]);
    }

    #[test]
    fn every_kind_of_secret_name_stays_out_whatever_its_case() {
        let secret = [
            "DB_PWD", "db_pass", "ADMIN_PASSWORD", "GITHUB_PAT", "SENTRY_DSN", "GOOGLE_CREDENTIAL", "GCP_CREDENTIALS", "DATABASE_URL", "redis_url", "SESSION_ID", "COOKIE_JAR", "PRIVATE_KEY", "my_jwt_signer",
            "BEARER", "OAUTH_CLIENT", "STRIPE_APIKEY", "service_apitoken", "MyApiKey", "githubAccessToken", "MAIN_DB_URL", "NPM_AUTH", "SSH_PASSPHRASE",
        ];
        let kept = request_env(secret.iter().map(|n| ((*n).to_owned(), "x".to_owned())));
        assert!(kept.is_empty(), "let through: {:?}", kept.keys().collect::<Vec<_>>());
        // What reads as ordinary stays in.
        let plain = ["LANG", "TERM", "EDITOR", "GIT_AUTHOR_EMAIL", "NODE_ENV", "RUST_LOG", "CARGO_TARGET_DIR", "SITE_URL", "COMPASS_DIR"];
        let kept = request_env(plain.iter().map(|n| ((*n).to_owned(), "x".to_owned())));
        assert_eq!(kept.len(), plain.len(), "kept out: {:?}", plain.iter().filter(|n| !kept.contains_key(**n)).collect::<Vec<_>>());
    }

    #[test]
    fn a_windows_machines_paths_stay_out_and_its_skills_are_named_as_the_guest_sees_them() {
        let env = [
            ("APPDATA", r"C:\Users\ada\AppData\Roaming"),
            ("PSModulePath", r"%x%;C:\Program Files\WindowsPowerShell\Modules"),
            ("SHARE", r"\\server\share"),
            ("SLASHED", "d:/src"),
            (SKILLS_VAR, r"C:\data\threads\thr_a\skills"),
            ("OS", "Windows_NT"),
            ("ComputerName", "ADAS-PC"),
            ("Processor_Architecture", "AMD64"),
            ("LANG", "en_US.UTF-8"),
            ("SITE", "https://example.com/a"),
            ("RATIO", "16:9"),
            ("FLAGS", r"--quiet --cache=C:\Users\ada\cache"),
            ("ORIGIN", "file:///C:/Users/ada/x"),
            ("ROOTED", r"\Users\ada"),
            ("RELATIVE", "C:ada"),
            ("MSYS", "/c/Users/ada"),
        ];
        let env = without_windows_paths(env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(), |path| Ok(format!("guest:{path}")));
        assert_eq!(env.keys().map(String::as_str).collect::<Vec<_>>(), ["LANG", SKILLS_VAR, "RATIO", "SITE"]);
        assert_eq!(env[SKILLS_VAR], r"guest:C:\data\threads\thr_a\skills");
        let unmapped = without_windows_paths([(SKILLS_VAR.to_owned(), r"\\server\x".to_owned())].into(), |_| Err("no".into()));
        assert!(unmapped.is_empty(), "never as the machine spells it: {unmapped:?}");
    }

    #[test]
    fn a_windows_path_is_seen_wherever_it_is_in_a_value() {
        for held in [
            r"C:\Users\ada", "c:/users/ada", "C:ada", r"\Users\ada", r"\\server\share", r"\\?\C:\x", "/c/Users/ada", r"%x%;D:\tools", r"--dir=C:\x", r#"{"dir":"C:\\x"}"#, "file:///C:/x", "file://C:/x", r"a b C:\x", "x;/d/src", r"'C:\x'", "@C:/x", r"(\x)", "-IC:/Users/ada/include", r"-LC:\x", "//server/share/x", "--dir=//server/share", "file://server/share/x", "FILE:///x", "/cygdrive/c/Users/ada", "[/c/Users/ada]",
        ] {
            assert!(names_a_windows_path(held), "{held}");
        }
        for plain in ["", "x", "Windows_NT", "https://example.com/a/b", "http://10.0.0.1:8080/c/x", "16:9", "12:30:05", "a/b/c", "/usr/bin", "/mnt/c/work", "ada@example.com:x/y.git", "key: value", "utf-8", "C:", "1.2.3", "naïve:x", "a\\", "x86_64-pc-windows-msvc", "ABC:def"] {
            assert!(!names_a_windows_path(plain), "{plain}");
        }
    }

    /// `vm-exec`'s side against a node's, over the socket itself: the request
    /// whole, its input to its end, both outputs and the exit.
    #[tokio::test]
    async fn a_command_goes_over_the_socket_and_its_output_and_exit_come_back() {
        let dir = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("exec.sock");
        let listener = super::super::af_unix::bind(&socket).unwrap();
        let node = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (kind, body) = read_frame(&mut stream).await.unwrap().unwrap();
            assert_eq!(kind, exec::REQUEST);
            let request: Request = serde_json::from_slice(&body).unwrap();
            let mut input = Vec::new();
            while let Some((kind, body)) = read_frame(&mut stream).await.unwrap() {
                match kind {
                    exec::STDIN => input.extend(body),
                    exec::STDIN_END => break,
                    other => panic!("a frame of kind {other}"),
                }
            }
            write_frame(&mut stream, exec::STDERR, request.cwd.as_bytes()).await.unwrap();
            for part in input.chunks(32 * 1024) {
                write_frame(&mut stream, exec::STDOUT, part).await.unwrap();
            }
            write_frame(&mut stream, exec::EXIT, br#"{"code":7}"#).await.unwrap();
        });
        let sent: Vec<u8> = (0..1 << 20).map(|n: u32| (n % 251) as u8).collect();
        let input = std::io::Cursor::new(sent.clone());
        let ran = tokio::task::spawn_blocking(move || {
            let request = Request { vm: "vm-1".into(), argv: vec!["cat".into()], cwd: "/mnt/c/work".into(), env: Default::default() };
            let (mut out, mut err) = (Vec::new(), Vec::new());
            run(&socket, &request, input, &mut out, &mut err).map(|exit| (exit.shell_code(), out, err))
        });
        let (code, out, err) = tokio::time::timeout(std::time::Duration::from_secs(30), ran).await.expect("in time").unwrap().unwrap();
        node.await.unwrap();
        assert_eq!((code, err.as_slice()), (7, b"/mnt/c/work".as_slice()));
        assert!(out == sent, "{} bytes back of {}", out.len(), sent.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A harness's run against a guest that starts it and says no more of it:
    /// `told` is given the run's signals once it started, and `ends` has the
    /// guest say its exit once it is passed one. How the run ended, the signals
    /// the guest was passed until its exit, or else the connection's end, and how
    /// long after it was told it ended.
    async fn told_to_end(grace: std::time::Duration, ends: bool, told: impl FnOnce(&Told)) -> (Result<Outcome, String>, Vec<String>, std::time::Duration) {
        let dir = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("exec.sock");
        let listener = super::super::af_unix::bind(&socket).unwrap();
        let (up, started) = tokio::sync::oneshot::channel();
        let guest = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            assert_eq!(read_frame(&mut stream).await.unwrap().unwrap().0, exec::REQUEST);
            write_frame(&mut stream, wire::STARTED, &[]).await.unwrap();
            up.send(()).unwrap();
            let mut passed = Vec::new();
            while let Ok(Some((kind, body))) = read_frame(&mut stream).await {
                if kind == wire::SIGNAL {
                    passed.push(String::from_utf8(body).unwrap());
                    if ends {
                        write_frame(&mut stream, exec::EXIT, br#"{"code":9}"#).await.unwrap();
                        break;
                    }
                }
            }
            passed
        });
        let launch = wire::LaunchVia {
            launch: Launch { request: Request { vm: "vm-1".into(), argv: vec!["agy_acp_server".into()], cwd: String::new(), env: Default::default() }, pty: None, harness: true },
            ..Default::default()
        };
        let signals = Signals::new(grace);
        let sent = signals.told.clone();
        let run = run_harness(&socket, &launch, signals, || {}, None, None, None);
        let stop = async {
            started.await.unwrap();
            // Before it is told, by the clock its time to end is set by.
            let stopped = tokio::time::Instant::now();
            told(&sent);
            stopped
        };
        let both = async { tokio::join!(async { (run.await, tokio::time::Instant::now()) }, stop) };
        let ((outcome, ended), stopped) = tokio::time::timeout(std::time::Duration::from_secs(30), both).await.expect("the run ends");
        // (Where the guest said no exit: the connection is closed, or this never ends.)
        let passed = tokio::time::timeout(std::time::Duration::from_secs(30), guest).await.expect("the guest is told it is gone").unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        (outcome, passed, ended.saturating_duration_since(stopped))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_harness_that_does_not_end_when_told_to_holds_its_run_no_longer_than_its_grace() {
        let grace = std::time::Duration::from_millis(150);
        for (name, number) in [("TERM", 15), ("HUP", 1), ("QUIT", 3), ("INT", 2)] {
            let (outcome, passed, took) = told_to_end(grace, false, |told| told.take(name, number, true)).await;
            assert!(matches!(outcome, Ok(Outcome::Stopped(signal)) if signal == number), "{name}");
            assert_eq!(passed, [name], "the harness was told first");
            assert!(took >= grace && took < HARNESS_STOP_GRACE, "{name}: {took:?}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_harness_that_ends_when_told_to_ends_its_run_as_it_exits() {
        let long = std::time::Duration::from_secs(30);
        let (outcome, passed, _) = told_to_end(long, true, |told| told.take("TERM", 15, true)).await;
        assert!(matches!(outcome, Ok(Outcome::Exit(exit)) if exit.shell_code() == 9));
        assert_eq!(passed, ["TERM"]);
    }

    /// Why there is no network is `vm-exec`'s to say, and no word of it reaches the
    /// guest, with a harness or with a command.
    #[test]
    fn a_driver_with_no_network_is_said_by_the_refusal_and_never_to_the_guest() {
        let vars = |said: &str| std::collections::BTreeMap::from([(NO_NET_DRIVER_VAR.to_owned(), said.to_owned()), ("PILL_VM".to_owned(), "vm-1".to_owned())]);
        assert_eq!((no_network(&vars("1")), no_network(&vars("")), no_network(&Default::default())), (NO_NETWORK_DRIVER, NO_NETWORK, NO_NETWORK));
        assert_eq!(no_network(&vars(NET_PROGRAM_MISSING)), NO_NETWORK_PROGRAM);
        for said in ["1", NET_PROGRAM_MISSING] {
            for env in [request_env(vars(said).into_iter()), harness_env(&vars(said), &[])] {
                assert_eq!(env.into_keys().collect::<Vec<_>>(), ["PILL_VM"]);
            }
        }
    }

    /// An interrupt typed at a terminal is the harness's to take as it likes;
    /// what ends it after that is what the run ended by.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_interrupt_typed_at_a_terminal_starts_no_time_to_end() {
        let signals = Signals::new(std::time::Duration::ZERO);
        signals.told.take("INT", 2, false);
        assert_eq!(signals.told.first(), Some(2));
        assert!(tokio::time::timeout(std::time::Duration::from_millis(100), signals.told.out_of_time()).await.is_err());
        signals.told.take("TERM", 15, true);
        signals.told.take("HUP", 1, true);
        assert_eq!((signals.told.out_of_time().await, signals.told.first()), (15, Some(2)));
    }

    #[tokio::test]
    async fn a_run_stopped_before_it_reaches_the_vm_starts_nothing_there() {
        let signals = Signals::new(HARNESS_STOP_GRACE);
        signals.told.take("TERM", 15, true);
        let launch = wire::LaunchVia { launch: Launch { request: Request { vm: "vm-1".into(), argv: vec!["claude".into()], cwd: String::new(), env: Default::default() }, pty: None, harness: true }, ..Default::default() };
        let outcome = run_harness(Path::new("/nonexistent/exec.sock"), &launch, signals, || panic!("it started"), None, None, None).await;
        assert!(matches!(outcome, Ok(Outcome::Stopped(15))));
    }

    /// The node's exec socket, on every system: over what a killed run left
    /// there, this user's alone, and a VM it does not have said so.
    #[tokio::test]
    async fn the_exec_socket_is_served_over_a_stale_one_and_refuses_a_vm_it_has_not() {
        let data = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let manager = VmManager::new(&data, Arc::new(super::super::NoDriver), Arc::new(super::super::config::SystemClock), "pill-node".into());
        let socket = manager.exec_socket();
        std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
        // One others may enter, as an earlier node made it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(socket.parent().unwrap(), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        drop(super::super::af_unix::bind(&socket).unwrap());
        serve(manager.clone()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(socket.parent().unwrap()), mode(&socket)), (0o700, 0o600));
        }
        #[cfg(windows)]
        {
            use pill_platform::storage::{OsStorage, PrivateStorage};
            OsStorage.check_private(socket.parent().unwrap()).unwrap();
        }
        let ran = tokio::task::spawn_blocking(move || {
            let request = Request { vm: "vm-none".into(), argv: vec!["true".into()], cwd: String::new(), env: Default::default() };
            run(&socket, &request, std::io::empty(), &mut Vec::new(), &mut Vec::new())
        });
        let refused = tokio::time::timeout(std::time::Duration::from_secs(30), ran).await.expect("in time").unwrap().unwrap_err();
        assert!(refused.contains("the Isolated VM"), "{refused}");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Both ends of a connection to the exec socket: the caller's, the node's.
    async fn connected() -> (Stream, Stream) {
        let dir = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("exec.sock");
        let listener = super::super::af_unix::bind(&socket).unwrap();
        let (caller, node) = tokio::join!(super::super::af_unix::connect(&socket), listener.accept());
        let _ = std::fs::remove_dir_all(&dir);
        (caller.unwrap(), node.unwrap().0)
    }

    /// Sends until no more is taken: the other side stopped reading.
    async fn fill(caller: &mut Stream) -> usize {
        use tokio::io::AsyncWriteExt;
        let mut sent = 0;
        while let Ok(n) = tokio::time::timeout(std::time::Duration::from_millis(300), caller.write(&[7u8; 64 * 1024])).await {
            sent += n.unwrap();
        }
        sent
    }

    /// A command whose caller is killed, with a guest that never ends it,
    /// lets go of its VM after the grace all the same.
    #[tokio::test]
    async fn a_caller_gone_lets_go_even_of_a_guest_that_hangs() {
        let (caller, node_side) = connected().await;
        let (guest_side, _hung_guest) = tokio::io::duplex(1024);
        let pumped = tokio::spawn(pump(node_side, guest_side, std::time::Duration::from_millis(200), async {}));
        drop(caller);
        tokio::time::timeout(std::time::Duration::from_secs(5), pumped).await.expect("let go in time").unwrap();
    }

    /// And with input the guest never takes: the caller's end is behind it,
    /// where no read comes to it. Waited for there, it was never let go.
    #[tokio::test]
    async fn a_caller_gone_lets_go_of_a_guest_that_never_took_its_input() {
        let (mut caller, node_side) = connected().await;
        let (guest_side, _hung_guest) = tokio::io::duplex(1024);
        let pumped = tokio::spawn(pump(node_side, guest_side, std::time::Duration::from_millis(200), async {}));
        // Some of it is still unread at the node, however little a socket holds
        // (macOS: 8 KiB): no more was taken.
        assert!(fill(&mut caller).await > 1024, "more than the guest holds");
        assert!(!pumped.is_finished(), "its caller is there");
        drop(caller);
        tokio::time::timeout(std::time::Duration::from_secs(10), pumped).await.expect("let go in time").unwrap();
    }

    /// A caller that is there is waited for however long the guest takes over
    /// its input, and all of it arrives.
    #[tokio::test]
    async fn a_caller_that_waits_on_a_slow_guest_is_not_taken_for_gone() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut caller, node_side) = connected().await;
        let (guest_side, mut guest) = tokio::io::duplex(1024);
        let pumped = tokio::spawn(pump(node_side, guest_side, std::time::Duration::from_millis(50), async {}));
        let sent = fill(&mut caller).await;
        tokio::time::sleep(CALLER_LOOK * 3).await;
        assert!(!pumped.is_finished(), "let go of a caller that is there");
        let mut taken = vec![0u8; sent];
        guest.read_exact(&mut taken).await.unwrap();
        assert!(taken.iter().all(|b| *b == 7));
        guest.write_all(b"done").await.unwrap();
        drop(guest);
        let mut answer = String::new();
        caller.read_to_string(&mut answer).await.unwrap();
        assert_eq!(answer, "done");
        tokio::time::timeout(std::time::Duration::from_secs(5), pumped).await.expect("ended with the guest").unwrap();
    }

    /// A caller gone while the command prints is told of all the same, and the
    /// command is over once the guest closes its side, not when what it prints
    /// has nowhere to go: whether it prints before that end is looked for or
    /// after, and with input the guest never took or none.
    #[tokio::test]
    async fn a_caller_gone_from_a_command_that_prints_is_told_of_until_the_guest_ends() {
        use tokio::io::AsyncWriteExt;
        for (unread, first) in [(true, std::time::Duration::ZERO), (false, std::time::Duration::ZERO), (true, CALLER_LOOK * 2)] {
            let (mut caller, node_side) = connected().await;
            let (guest_side, guest) = tokio::io::duplex(1024);
            let (_unread, mut prints) = tokio::io::split(guest);
            let (tell, mut told) = tokio::sync::oneshot::channel();
            let pumped = tokio::spawn(pump(node_side, guest_side, std::time::Duration::from_secs(60), async move {
                let _ = tell.send(());
                std::future::pending().await
            }));
            if unread {
                assert!(fill(&mut caller).await > 1024, "more than the guest holds");
            }
            drop(caller);
            let printing = async {
                tokio::time::sleep(first).await;
                while told.try_recv().is_err() {
                    prints.write_all(b"tick").await.expect("the guest is read on");
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                // Told, and yet to end: more than anything between holds.
                prints.write_all(&[b'x'; 1 << 20]).await.expect("the guest is read on");
            };
            tokio::time::timeout(std::time::Duration::from_secs(10), printing).await.expect("told of, and read on");
            assert!(!pumped.is_finished(), "the command is there");
            prints.shutdown().await.unwrap();
            tokio::time::timeout(std::time::Duration::from_secs(5), pumped).await.expect("ended with the guest").unwrap();
        }
    }

    /// A command that ends with input it never took says all it has to a caller
    /// that is there.
    #[tokio::test]
    async fn a_guest_that_takes_no_more_input_is_still_heard() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut caller, node_side) = connected().await;
        let (output, mut says) = tokio::io::duplex(1024);
        let (input, takes) = tokio::io::duplex(1024);
        drop(takes);
        let pumped = tokio::spawn(pump(node_side, tokio::io::join(output, input), std::time::Duration::from_secs(60), std::future::pending()));
        caller.write_all(&[7u8; 4096]).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let saying = tokio::spawn(async move { says.write_all(&[b'x'; 1 << 20]).await });
        let mut heard = Vec::new();
        tokio::time::timeout(std::time::Duration::from_secs(10), caller.read_to_end(&mut heard)).await.expect("in time").unwrap();
        assert_eq!(heard.len(), 1 << 20, "all of it");
        saying.await.unwrap().unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), pumped).await.expect("ended with the guest").unwrap();
    }

    /// A connection to a server in the guest that neither reads nor ends is let
    /// go of once its caller is gone, with what it sent unread or none of it,
    /// and never while the caller is there.
    #[tokio::test]
    async fn a_tunnels_caller_gone_lets_go_of_a_server_that_takes_no_notice() {
        let linger = std::time::Duration::from_millis(200);
        for unread in [true, false] {
            let (mut caller, node_side) = connected().await;
            let (guest_side, _hung_server) = tokio::io::duplex(1024);
            let carried = tokio::spawn(carry(node_side, guest_side, linger));
            if unread {
                assert!(fill(&mut caller).await > 1024, "more than the guest holds");
            }
            tokio::time::sleep(CALLER_LOOK * 2 + linger).await;
            assert!(!carried.is_finished(), "its caller is there");
            drop(caller);
            tokio::time::timeout(std::time::Duration::from_secs(10), carried).await.expect("let go in time").unwrap();
        }
    }

    /// A caller that says all it has, ends its side and waits is answered, by a
    /// server slow to read it too.
    #[tokio::test]
    async fn a_tunnels_caller_that_only_ended_its_side_has_its_answer() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut caller, node_side) = connected().await;
        let (guest_side, mut server) = tokio::io::duplex(1024);
        let carried = tokio::spawn(carry(node_side, guest_side, std::time::Duration::from_secs(20)));
        let sent = fill(&mut caller).await;
        caller.shutdown().await.unwrap();
        tokio::time::sleep(CALLER_LOOK * 3).await;
        let mut taken = Vec::new();
        server.read_to_end(&mut taken).await.unwrap();
        assert!(taken.len() == sent && taken.iter().all(|b| *b == 7), "{} of {sent}", taken.len());
        server.write_all(b"done").await.unwrap();
        drop(server);
        let mut answer = String::new();
        caller.read_to_string(&mut answer).await.unwrap();
        assert_eq!(answer, "done");
        tokio::time::timeout(std::time::Duration::from_secs(5), carried).await.expect("ended with both sides").unwrap();
    }

    /// Nor is one cut off whose server had read nothing for longer than the
    /// linger before the caller ended its side: the time is from that end.
    #[tokio::test]
    async fn a_tunnels_caller_that_waited_before_it_ended_its_side_has_its_answer() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let linger = CALLER_LOOK * 4;
        let (mut caller, node_side) = connected().await;
        let (guest_side, mut server) = tokio::io::duplex(1024);
        let carried = tokio::spawn(carry(node_side, guest_side, linger));
        let sent = fill(&mut caller).await;
        tokio::time::sleep(linger + CALLER_LOOK).await;
        caller.shutdown().await.unwrap();
        tokio::time::sleep(linger / 2).await;
        assert!(!carried.is_finished(), "cut off at once");
        let mut taken = Vec::new();
        server.read_to_end(&mut taken).await.unwrap();
        assert_eq!(taken.len(), sent);
        server.write_all(b"done").await.unwrap();
        drop(server);
        let mut answer = String::new();
        caller.read_to_string(&mut answer).await.unwrap();
        assert_eq!(answer, "done");
        tokio::time::timeout(std::time::Duration::from_secs(5), carried).await.expect("ended with both sides").unwrap();
    }

    /// Which harnesses the engine starts through a launcher is read off what it
    /// starts them by: the variable set to the launcher's own path, and the
    /// launcher there.
    #[test]
    fn only_a_harness_started_by_its_launcher_is_routed() {
        let data = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let launchers = launchers_of(&data);
        std::fs::create_dir_all(&launchers).unwrap();
        let at = |name: &str| launchers.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let both = ["claude".to_owned(), "codex".to_owned()];
        let set = |var: &str| LAUNCHED.iter().find(|(v, _)| *v == var).map(|(_, name)| at(name).into_os_string());
        assert!(routed_by(&data, &both, set).is_empty(), "named, and not there");
        std::fs::write(at("claude"), b"x").unwrap();
        assert_eq!(routed_by(&data, &both, set), ["claude"]);
        assert!(routed_by(&data, &["codex".to_owned()], set).is_empty(), "not in the image");
        assert!(routed_by(&data, &both, |_| None).is_empty(), "the engine finds its own");
        let elsewhere = data.join("claude.exe");
        std::fs::write(&elsewhere, b"x").unwrap();
        assert!(routed_by(&data, &both, |_| Some(elsewhere.clone().into_os_string())).is_empty(), "the member's own program");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// As a node starts on Windows: with an image that carries a harness, the
    /// engine is told to start it by the launcher made for it, in its own
    /// folder, and that is what the VMs' manager looks for in the node's,
    /// whether this machine has the harness or not. With none, nothing is made
    /// and nothing is set, until an image that carries one is installed as the
    /// node runs. Of a harness other than Claude Code and Codex the node's own
    /// variables say nothing, as every thread's run would read them: its launcher
    /// is there for an isolated run to be told. Each in a process of its own, as it changes the process's
    /// variables.
    #[cfg(windows)]
    #[test]
    fn on_windows_a_node_starts_the_images_harnesses_through_launchers_its_vms_know() {
        const CHILD: &str = "PILL_LAUNCHERS_CHILD";
        const CASE: &str = "PILL_LAUNCHERS_CASE";
        const VAR: &str = "CLAUDE_CODE_EXECUTABLE";
        if let Some(data) = std::env::var_os(CHILD).map(std::path::PathBuf::from) {
            let (engine, launchers) = (data.join("engine"), launchers_of(&data));
            let case = std::env::var(CASE).unwrap();
            let carried = ["claude".to_owned(), "opencode".to_owned()];
            let refresh = |data: &Path| refresh_launchers(data, &super::super::image::carried(data));
            assert!(!refresh(&data), "not a node's process yet");
            let install = || install_launchers(&engine).into_iter().map(|(var, set)| (var, set.expect("a launcher"))).collect::<Vec<_>>();
            let mut made = install();
            if case == "later" {
                assert!(made.is_empty() && !launchers.exists());
                assert!(!refresh(&data) && !launchers.exists(), "still none in the image");
                super::super::install_an_image(&data, &["claude", "opencode"]);
                assert!(!refresh_launchers(&data.join("another"), &carried), "another node's");
                assert!(refresh(&data), "seen as the node runs");
                assert_eq!(routed(&data, &carried), ["claude", "opencode"], "and the engine told");
                assert!(!refresh(&data), "once");
                made = vec![(VAR.to_owned(), std::env::var_os(VAR).unwrap().into())];
            }
            assert_eq!(made.iter().map(|(var, _)| var.as_str()).collect::<Vec<_>>(), [VAR], "codex is not in the image");
            if case != "later" {
                assert_eq!(routed(&data, &carried), ["opencode"], "claude not until the engine is told");
                // SAFETY: a test's own process, with this one thread at work.
                unsafe { std::env::set_var(&made[0].0, &made[0].1) };
            }
            assert_eq!(routed(&data, &carried), ["claude", "opencode"]);
            assert!(std::env::var_os("OPENCODE_EXECUTABLE").is_none() && Launcher::read(&launchers, "opencode").is_none());
            // One an earlier node left, and this one never made, starts nothing.
            std::fs::write(launchers.join("pi.exe"), b"x").unwrap();
            assert!(routed(&data, &["pi".to_owned()]).is_empty());
            let known = Launcher::read(&launchers, "claude").unwrap();
            let real = data.join("bin").join("claude.cmd");
            match case.as_str() {
                "none here" => assert_eq!(known, Launcher::default()),
                "chosen" => assert_eq!(known, Launcher { real: Some(data.join("mine.exe")), chosen: true }),
                _ => assert_eq!(known, Launcher { real: Some(real), chosen: false }),
            }
            assert_eq!(only_a_launcher(&data, made[0].1.as_os_str()), case != "chosen");
            // Again, as the node starts again: the launcher is not its own
            // harness, and stands, with what it stands in front of.
            assert_eq!(install(), made);
            assert_eq!(Launcher::read(&launchers, "claude").unwrap(), known);
            return;
        }
        let name = "vm::exec::tests::on_windows_a_node_starts_the_images_harnesses_through_launchers_its_vms_know";
        for case in ["found", "none here", "chosen", "later"] {
            let data = super::super::paths::resolved(&std::env::temp_dir()).join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
            super::super::install_an_image(&data, if case == "later" { &[] } else { &["claude", "opencode"] });
            let bin = data.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            if case != "none here" {
                for at in [bin.join("claude.cmd"), bin.join("codex.exe"), data.join("mine.exe")] {
                    std::fs::write(at, b"x").unwrap();
                }
            }
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(["--exact", name, "--test-threads=1"]).env(CHILD, &data).env(CASE, case).env("PATH", &bin).env("USERPROFILE", &data).env("APPDATA", &data);
            child.env_remove(VAR).env_remove("CODEX_EXECUTABLE").env_remove("OPENCODE_EXECUTABLE");
            if case == "chosen" {
                child.env(VAR, data.join("mine.exe"));
            }
            let done = child.output().unwrap();
            let out = String::from_utf8_lossy(&done.stdout);
            assert!(done.status.success() && out.contains("1 passed"), "{case}: {out}{}", String::from_utf8_lossy(&done.stderr));
            let _ = std::fs::remove_dir_all(&data);
        }
    }

    /// A launcher says whether the member named the build behind it: theirs
    /// stays theirs over the node's restarts, and only a launcher in front of
    /// no such build is one the node may look past.
    #[test]
    fn a_launcher_is_told_from_a_build_the_member_named() {
        let data = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let launchers = launchers_of(&data);
        std::fs::create_dir_all(&launchers).unwrap();
        let program = |at: std::path::PathBuf| {
            std::fs::write(&at, b"x").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            at
        };
        let name = "claude-pill-none";
        let launcher = program(launchers.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)));
        let mine = program(data.join("mine.exe"));
        let known = |set: Option<&Path>| Launcher::on_machine_set(set.map(|p| p.as_os_str().to_owned()), "PILL_TEST_NO_SUCH_VAR", name, &launchers);
        // Nothing said of it yet: taken for the member's, as any value was.
        assert!(!only_a_launcher(&data, launcher.as_os_str()));
        // Not on this machine, and none named: the launcher is all there is.
        assert_eq!(known(None), Launcher::default());
        assert_eq!(known(Some(Path::new(""))), Launcher::default());
        assert_eq!(known(Some(&launcher)), Launcher::default(), "a launcher is never what it launches");
        Launcher::default().write(&launchers, name).unwrap();
        assert!(only_a_launcher(&data, launcher.as_os_str()));
        // Nothing behind it: this machine has no such harness. With one, or
        // named by anything but the launcher, it has.
        let is_alone = |set: &Path| alone(&data, "PILL_TEST_NO_SUCH_VAR", name, set.as_os_str());
        assert!(is_alone(&launcher) && !is_alone(&mine));
        Launcher { real: Some(mine.clone()), chosen: false }.write(&launchers, name).unwrap();
        assert!(!is_alone(&launcher));
        Launcher { real: Some(data.join("gone")), chosen: false }.write(&launchers, name).unwrap();
        assert!(is_alone(&launcher), "what was behind it is gone");
        // Named by the member, and still theirs once the launcher has taken
        // the variable and the node starts again with it.
        let theirs = Launcher { real: Some(mine.clone()), chosen: true };
        assert_eq!(known(Some(&mine)), theirs);
        theirs.write(&launchers, name).unwrap();
        assert!(!only_a_launcher(&data, launcher.as_os_str()));
        assert_eq!(known(Some(&launcher)), theirs);
        std::fs::remove_file(&mine).unwrap();
        assert_eq!(known(Some(&launcher)), Launcher::default(), "gone since");
        // A build elsewhere is the member's, whatever its folder is called.
        let other = data.join("vm-launch");
        std::fs::create_dir_all(&other).unwrap();
        Launcher::default().write(&other, name).unwrap();
        assert!(!only_a_launcher(&data, program(other.join(name)).as_os_str()));
        // One an older node wrote: its program, and no word of whose it is.
        assert_eq!(serde_json::from_str::<Launcher>(r#"{"real":"/x/claude"}"#).unwrap(), Launcher { real: Some("/x/claude".into()), chosen: false });
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The engine updates the harness a launcher stands in front of, never the
    /// launcher, and any other program as it is.
    #[test]
    fn the_engine_is_told_the_harness_behind_a_launcher() {
        let data = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let (engine, launchers) = (data.join("engine"), launchers_of(&data));
        std::fs::create_dir_all(&launchers).unwrap();
        let put = |at: std::path::PathBuf| {
            std::fs::write(&at, b"x").unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(&at, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            at
        };
        let mine = put(data.join(format!("mine{}", std::env::consts::EXE_SUFFIX)));
        for (_, name) in LAUNCHED {
            let launcher = put(launchers.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)));
            let behind = || behind_launcher(&engine, &launcher);
            assert!(behind().unwrap().unwrap_err().contains("could not be read"), "nothing said of it");
            for chosen in [false, true] {
                Launcher { real: Some(mine.clone()), chosen }.write(&launchers, name).unwrap();
                assert_eq!(behind(), Some(Ok(mine.clone())));
            }
            // The member's own build, gone since: none, and no other in its place.
            Launcher { real: Some(data.join("gone")), chosen: true }.write(&launchers, name).unwrap();
            assert!(behind().unwrap().unwrap_err().contains("not installed on this machine"));
            // Nor is a launcher ever what is behind one.
            Launcher { real: Some(launcher.clone()), chosen: true }.write(&launchers, name).unwrap();
            assert!(behind().unwrap().is_err());
        }
        Launcher::default().write(&launchers, "claude-pill-none").unwrap();
        assert!(installed_behind(&launchers, "PILL_TEST_NO_SUCH_VAR", "claude-pill-none").unwrap_err().contains("not installed on this machine"));
        // No launcher of this node's, wherever it is and whatever it is called.
        assert_eq!(behind_launcher(&engine, &mine), None);
        assert_eq!(behind_launcher(&engine, &put(launchers.join("another"))), None);
        let other = data.join("vm-launch");
        std::fs::create_dir_all(&other).unwrap();
        assert_eq!(behind_launcher(&engine, &put(other.join(format!("claude{}", std::env::consts::EXE_SUFFIX)))), None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// What Pill installed itself, as a turn does on a machine with none, is
    /// behind the launcher from then on.
    #[test]
    fn a_harness_pill_installed_is_behind_its_launcher() {
        let data = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let launchers = launchers_of(&data);
        std::fs::create_dir_all(&launchers).unwrap();
        let name = "codex-pill-none";
        let behind = || Launcher::default().behind("PILL_TEST_NO_SUCH_VAR", name, &launchers);
        assert_eq!(behind(), None);
        let managed = data.join("engine").join("harnesses").join("bin").join(if cfg!(windows) { format!("{name}.cmd") } else { name.to_owned() });
        std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
        let put = |at: &Path, body: &str| {
            std::fs::write(at, body).unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(at, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        };
        put(&managed, "x");
        assert_eq!(behind(), Some(managed.clone()));

        // Before one on `PATH` that is no newer (neither says its version), as
        // the engine and Settings pick it.
        let elsewhere = data.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let other = elsewhere.join(managed.file_name().unwrap());
        put(&other, "x");
        let found = || find_with_path("PILL_TEST_NO_SUCH_VAR", name, &launchers, elsewhere.as_os_str());
        assert_eq!(found(), Some(managed.clone()));

        // Its Node.js taken away: nothing a launcher can start, whether it is
        // looked for or was noted as the one behind it; there again, it is.
        let (target, node) = (data.join("codex.js"), data.join("node"));
        std::fs::write(&target, "").unwrap();
        let (first, comment) = if cfg!(windows) { ("@echo off", "REM") } else { ("#!/bin/sh", "#") };
        put(&managed, &format!("{first}\n{comment} pill-harness-target: {}\n{comment} pill-harness-node: {}\n", target.display(), node.display()));
        let noted = || Launcher { real: Some(managed.clone()), chosen: false }.behind("PILL_TEST_NO_SUCH_VAR", name, &launchers);
        assert_eq!((behind(), noted()), (None, None));
        assert_eq!(found(), Some(other), "the next one that starts");
        std::fs::write(&node, "").unwrap();
        assert_eq!((behind(), noted(), found()), (Some(managed.clone()), Some(managed.clone()), Some(managed)));
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Of what Pill installed and what the person has on `PATH` the newest is
    /// behind a launcher, as the engine runs it and Settings shows it.
    #[cfg(unix)]
    #[test]
    fn the_newest_harness_is_behind_a_launcher() {
        let data = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        for (at, (ours, theirs, newest)) in [("1.9.0", "1.10.0", "theirs"), ("2.0.0", "1.10.0", "ours"), ("1.10.0", "1.10.0", "ours"), ("", "0.1.0", "theirs"), ("1.0.0", "", "ours")].into_iter().enumerate() {
            let name = format!("codex-pill-none-{at}");
            let launchers = launchers_of(&data);
            let put = |dir: &Path, version: &str| {
                use std::os::unix::fs::PermissionsExt;
                std::fs::create_dir_all(dir).unwrap();
                let path = dir.join(&name);
                std::fs::write(&path, if version.is_empty() { "#!/bin/sh\nexit 1\n".to_owned() } else { format!("#!/bin/sh\necho codex-cli {version}\n") }).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
                // Busy while another test's child, forked as it was written,
                // has not yet begun its own program.
                while std::process::Command::new(&path).output().is_err_and(|err| err.kind() == std::io::ErrorKind::ExecutableFileBusy) {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                path
            };
            let ours_at = put(&data.join("engine").join("harnesses").join("bin"), ours);
            let on_path = data.join("on-path");
            let theirs_at = put(&on_path, theirs);
            let found = find_with_path("PILL_TEST_NO_SUCH_VAR", &name, &launchers, on_path.as_os_str());
            assert_eq!(found, Some(if newest == "ours" { ours_at } else { theirs_at }), "{ours:?} beside {theirs:?}");
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Whether a launcher has a harness behind it is answered with none of
    /// them run, however many there are; picking one of them runs them.
    #[cfg(unix)]
    #[test]
    fn whether_anything_is_behind_a_launcher_runs_no_harness() {
        use std::os::unix::fs::PermissionsExt;
        let data = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let (launchers, on_path, ran) = (launchers_of(&data), data.join("on-path"), data.join("ran"));
        let name = "codex-pill-none";
        let nothing = |launcher: &Launcher| launcher.nothing_behind("PILL_TEST_NO_SUCH_VAR", name, &launchers, on_path.as_os_str());
        let gone = |chosen: bool| Launcher { real: Some(data.join("gone")), chosen };
        assert!(nothing(&Launcher::default()) && nothing(&gone(false)));
        assert!(!nothing(&gone(true)), "the member's own, as `behind` has it");
        for dir in [&data.join("engine").join("harnesses").join("bin"), &on_path] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(name), format!("#!/bin/sh\necho ran >> '{}'\necho codex-cli 1.0.0\n", ran.display())).unwrap();
            std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(!nothing(&Launcher::default()) && !nothing(&gone(false)));
        assert!(!ran.exists(), "none was run");
        assert!(find_with_path("PILL_TEST_NO_SUCH_VAR", name, &launchers, on_path.as_os_str()).is_some());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_harness_is_never_taken_from_a_relative_path_entry() {
        let planted = crate::test_files::Planted::new();
        let good = planted.good();
        let launchers = launchers_of(&good.join("data"));
        let find = |last: Option<&Path>| find_with_path("PILL_TEST_NO_SUCH_VAR", &planted.command, &launchers, &planted.path(last));
        assert_eq!(find(None), None);
        assert_eq!(find(Some(good)), Some(good.join(&planted.file)));
    }

    /// A variable an earlier node set to its launcher, which this process was
    /// started with, is the member's own again: their build where they named
    /// one, nothing where they named none.
    #[cfg(unix)]
    #[test]
    fn a_variable_an_earlier_node_set_is_put_back() {
        use std::os::unix::fs::PermissionsExt;
        let data = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let launchers = launchers_of(&data);
        std::fs::create_dir_all(&launchers).unwrap();
        let mine = data.join("mine");
        std::fs::write(&mine, b"x").unwrap();
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o755)).unwrap();
        let set = |at: &Path| put_back(at.as_os_str().to_owned(), "claude", &launchers);
        let launcher = launchers.join("claude");
        assert_eq!(set(&mine), None, "the member's own: left alone");
        assert_eq!(set(&launcher), Some(None), "no word of whose it was");
        Launcher { real: Some(mine.clone()), chosen: false }.write(&launchers, "claude").unwrap();
        assert_eq!(set(&launcher), Some(None), "found, not named");
        Launcher { real: Some(mine.clone()), chosen: true }.write(&launchers, "claude").unwrap();
        assert_eq!(set(&launcher), Some(Some(mine)));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_claude_in_the_guest_is_held_to_what_it_is_given_whatever_its_folder_says() {
        let env = [("ANTHROPIC_BASE_URL", "http://p/anthropic"), ("NO_PROXY", "p"), ("no_proxy", "p"), ("https_proxy", "http://corp.example:3128"), ("NODE_EXTRA_CA_CERTS", "/Users/ada/corp.pem"), ("CLAUDE_CODE_SHELL_PREFIX", "/Users/ada/wrap"), ("LANG", "C")].map(|(name, value)| (name.to_owned(), value.to_owned())).into();
        let held = |args: &[&str]| {
            let mut argv: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
            hold_claude_to_its_own(&mut argv, &env);
            let settings: serde_json::Value = serde_json::from_str(&argv.pop().unwrap()).unwrap();
            assert_eq!(argv.split_off(argv.len() - 2), ["--strict-mcp-config", "--settings"]);
            // Named no server, it is told so.
            assert_eq!(argv.split_off(argv.len() - 2), ["--mcp-config", NO_MCP_SERVERS]);
            (argv.join(" "), settings)
        };
        let ours = serde_json::json!({
            "disableAllHooks": true, "apiKeyHelper": "", "awsAuthRefresh": "", "awsCredentialExport": "", "gcpAuthRefresh": "", "otelHeadersHelper": "", "customHeadersHelper": "", "proxyAuthHelper": "",
            "env": {
                "ANTHROPIC_BASE_URL": "http://p/anthropic", "NO_PROXY": "p", "no_proxy": "p", "ANTHROPIC_UNIX_SOCKET": "",
                "HTTP_PROXY": "", "HTTPS_PROXY": "http://corp.example:3128", "ALL_PROXY": "", "http_proxy": "", "https_proxy": "http://corp.example:3128", "all_proxy": "",
                "ANTHROPIC_CUSTOM_HEADERS": "", "CLAUDE_CODE_SHELL_PREFIX": "", "NODE_EXTRA_CA_CERTS": "", "CLAUDE_CODE_DIAGNOSTICS_FILE": "", "NODE_TLS_REJECT_UNAUTHORIZED": "", "CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST": "1",
                "CLAUDE_CODE_USE_BEDROCK": "", "CLAUDE_CODE_USE_VERTEX": "", "CLAUDE_CODE_USE_FOUNDRY": "", "CLAUDE_CODE_USE_ANTHROPIC_AWS": "", "CLAUDE_CODE_USE_GATEWAY": "", "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD": "", "CLAUDE_CODE_USE_MANTLE": "",
                "CLAUDE_CODE_ENABLE_TELEMETRY": "", "CLAUDE_CODE_ENHANCED_TELEMETRY_BETA": "", "ENABLE_ENHANCED_TELEMETRY_BETA": "",
                "ENABLE_BETA_TRACING_DETAILED": "", "BETA_TRACING_ENDPOINT": "", "OTEL_LOG_RAW_API_BODIES": "",
            },
        });
        // And every place a collector could be, each to nothing.
        let mut ours = ours;
        let places = zeron_harness::claude::collector_env(&Default::default(), |_| String::new()).0;
        assert!(places.contains_key("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT") && places.values().all(|value| value == ""));
        ours["env"].as_object_mut().unwrap().extend(places);
        assert_eq!(held(&["claude", "-p"]), ("claude -p".into(), ours.clone()));
        // In the one the engine gives, over what it says otherwise; each once.
        let engines = r#"{"fastMode":true,"disableAllHooks":false,"apiKeyHelper":"/x","env":{"A":"1","ANTHROPIC_BASE_URL":"http://x","NO_PROXY":"","HTTP_PROXY":"http://x","CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST":"","CLAUDE_CODE_SHELL_PREFIX":"/x"}}"#;
        let mut both = ours.clone();
        both["fastMode"] = true.into();
        both["env"]["A"] = "1".into();
        assert_eq!(held(&["claude", "--strict-mcp-config", "--settings", engines, "-p"]), ("claude -p".into(), both.clone()));
        assert_eq!(held(&["claude", "--settings", "{}", &format!("--settings={engines}"), "-p"]), ("claude -p".into(), both), "the last, as Claude Code takes it");
        for none in ["/Users/ada/settings.json", "[]", "null", ""] {
            assert_eq!(held(&["claude", "--settings", none, "-p"]), ("claude -p".into(), ours.clone()), "{none}");
        }
        // Named one, that is the only `--mcp-config`.
        let mut named = ["claude", "-p", "--mcp-config", "/tmp/mcp.json"].map(str::to_owned).to_vec();
        hold_claude_to_its_own(&mut named, &env);
        assert_eq!(named[..5], ["claude", "-p", "--mcp-config", "/tmp/mcp.json", "--strict-mcp-config"]);
        assert_eq!(named.iter().filter(|arg| *arg == "--mcp-config").count(), 1);
        // A proxy the machine names one way is told both ways: Python takes an
        // empty `https_proxy` for none, whatever `HTTPS_PROXY` says.
        for name in ["HTTPS_PROXY", "https_proxy"] {
            let mut argv = vec!["claude".to_owned()];
            hold_claude_to_its_own(&mut argv, &[(name.to_owned(), "http://corp.example:3128".to_owned())].into());
            let settings: serde_json::Value = serde_json::from_str(argv.last().unwrap()).unwrap();
            assert_eq!((&settings["env"]["HTTPS_PROXY"], &settings["env"]["https_proxy"]), (&"http://corp.example:3128".into(), &"http://corp.example:3128".into()), "{name}");
            // An empty one leaves OpenSSL no certificate to trust.
            assert!(["SSL_CERT_FILE", "SSL_CERT_DIR"].iter().all(|name| settings["env"].get(name).is_none()), "{settings}");
        }
        // What follows `--` is no flag: neither taken nor followed by any.
        let mut said = ["claude", "-p", "--", "--settings", "x", "--strict-mcp-config"].map(str::to_owned).to_vec();
        hold_claude_to_its_own(&mut said, &env);
        assert_eq!(said[said.len() - 4..], ["--", "--settings", "x", "--strict-mcp-config"]);
        assert_eq!(said[..6], ["claude", "-p", "--mcp-config", NO_MCP_SERVERS, "--strict-mcp-config", "--settings"]);
        assert!(serde_json::from_str::<serde_json::Value>(&said[6]).unwrap() == ours && said.len() == 11, "{said:?}");
        // Other flags are the engine's to give.
        assert_eq!(held(&["claude", "--setting-sources", "user"]).0, "claude --setting-sources user");
    }

    /// A collector the run has is said to a Claude Code in the guest by a file,
    /// with all else it is held to, and none of it by its arguments; every
    /// place it could be sent elsewhere by is said too. One the run has not is
    /// off, whatever the engine's settings say.
    #[test]
    fn a_collector_is_said_to_a_claude_in_the_guest_by_a_file_alone() {
        let env = |given: &[(&str, &str)]| -> std::collections::BTreeMap<String, String> { [("ANTHROPIC_BASE_URL", "http://p/anthropic")].iter().chain(given).map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect() };
        let held = |env: &std::collections::BTreeMap<String, String>, tmp: &str| {
            let mut argv = ["claude", "-p", "--settings", r#"{"fastMode":true,"env":{"CLAUDE_CODE_ENABLE_TELEMETRY":"1","OTEL_EXPORTER_OTLP_LOGS_ENDPOINT":""}}"#, "--", "--settings", "x"].map(str::to_owned).to_vec();
            hold_claude_to_its_own(&mut argv, env);
            let inline = argv.clone();
            let file = secrets_by_file(&mut argv, env, tmp);
            (inline, argv, file)
        };
        let settings_in = |argv: &[String]| -> serde_json::Value { serde_json::from_str(&argv[argv.iter().position(|arg| arg == "--settings").unwrap() + 1]).unwrap() };

        let host = [("CLAUDE_CODE_ENABLE_TELEMETRY", "1"), ("ENABLE_ENHANCED_TELEMETRY_BETA", "1"), ("OTEL_EXPORTER_OTLP_ENDPOINT", "https://host.example"), ("OTEL_EXPORTER_OTLP_HEADERS", "authorization=header-secret")];
        let (inline, argv, file) = held(&env(&host), "/vm/tmp");
        let file = file.expect("a file");
        for said in [inline.join(" "), argv.join(" ")] {
            assert!(!said.contains("header-secret") && !said.contains("host.example"), "{said}");
        }
        let at = argv.iter().position(|arg| arg == "--settings").unwrap() + 1;
        assert_eq!(argv[at], file.path().to_string_lossy());
        assert!(file.path().starts_with("/vm/tmp") && file.dir.starts_with(&format!("{CLAUDE_GUEST_SETTINGS}-")), "{file:?}");
        assert_eq!((&argv[..at], &argv[at + 1..]), (&inline[..at], &inline[at + 1..]), "nothing else is changed");
        assert_eq!(argv[at + 1..], ["--", "--settings", "x"]);
        let settings: serde_json::Value = serde_json::from_str(&file.body).unwrap();
        for (name, value) in host {
            assert_eq!(settings["env"][name], value, "{name}");
        }
        assert_eq!(settings["env"]["CLAUDE_CODE_ENHANCED_TELEMETRY_BETA"], "1", "the traces' first name would hide the other");
        for name in ["OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", "OTEL_EXPORTER_OTLP_TRACES_HEADERS", "OTEL_LOG_USER_PROMPTS", "OTEL_LOG_RAW_API_BODIES", "BETA_TRACING_ENDPOINT"] {
            assert_eq!(settings["env"][name], "", "{name}");
        }
        // All it is held to by its arguments, and the engine's, it is by the file.
        let mut rest = settings.clone();
        for (name, value) in settings_in(&inline)["env"].as_object().unwrap() {
            if value != &settings["env"][name] {
                assert!(host.iter().any(|(set, _)| set == name) || name == "CLAUDE_CODE_ENHANCED_TELEMETRY_BETA", "{name}");
                assert_eq!(value, "", "{name}");
            }
        }
        rest["env"] = settings_in(&inline)["env"].clone();
        assert_eq!(rest, settings_in(&inline));

        // None, one turned off, and one with nowhere to put a file: off.
        for (given, tmp) in [(&[][..], "/vm/tmp"), (&[("CLAUDE_CODE_ENABLE_TELEMETRY", "0"), ("OTEL_EXPORTER_OTLP_ENDPOINT", "https://host.example")][..], "/vm/tmp"), (&host[..], "")] {
            let (inline, argv, file) = held(&env(given), tmp);
            assert!(file.is_none() && argv == inline, "{given:?}");
            assert_eq!(settings_in(&argv)["env"]["CLAUDE_CODE_ENABLE_TELEMETRY"], "", "{given:?}");
            assert!(!argv.join(" ").contains("host.example"), "{argv:?}");
        }
    }

    /// The headers of a run's requests are said to a Claude Code in the guest by
    /// the file alone, with a collector or none; over what the engine's settings
    /// say; and by neither where there is nowhere to put a file.
    #[test]
    fn a_runs_headers_are_said_to_a_claude_in_the_guest_by_a_file_alone() {
        let settings_in = |argv: &[String]| -> serde_json::Value { serde_json::from_str(&argv[argv.iter().position(|arg| arg == "--settings").unwrap() + 1]).unwrap() };
        let held = |given: &[(&str, &str)], tmp: &str| {
            let env = given.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
            let mut argv = ["claude", "--settings", r#"{"env":{"ANTHROPIC_CUSTOM_HEADERS":"x: the-engines"}}"#, "-p"].map(str::to_owned).to_vec();
            hold_claude_to_its_own(&mut argv, &env);
            assert_eq!(settings_in(&argv)["env"][CLAUDE_HEADERS], "");
            let inline = argv.clone();
            let file = secrets_by_file(&mut argv, &env, tmp);
            for said in [&inline, &argv] {
                assert!(!said.join(" ").contains("secret"), "{said:?}");
            }
            (inline, argv, file)
        };
        let headers = (CLAUDE_HEADERS, "x-gateway-key: header-secret\nx-team: a");
        // No collector: all else is as its arguments had it, what one could be
        // turned on by among it.
        let (inline, argv, file) = held(&[headers, ("OTEL_EXPORTER_OTLP_ENDPOINT", "https://unused.example")], "/vm/tmp");
        let file = file.expect("a file");
        assert_eq!(argv.last().unwrap(), &*file.path().to_string_lossy());
        let mut settings: serde_json::Value = serde_json::from_str(&file.body).unwrap();
        assert_eq!(settings["env"][CLAUDE_HEADERS], headers.1);
        settings["env"][CLAUDE_HEADERS] = "".into();
        assert_eq!(settings, settings_in(&inline));
        // Beside one.
        let (_, _, file) = held(&[headers, ("CLAUDE_CODE_ENABLE_TELEMETRY", "1"), ("OTEL_EXPORTER_OTLP_HEADERS", "authorization=secret")], "/vm/tmp");
        let settings: serde_json::Value = serde_json::from_str(&file.unwrap().body).unwrap();
        assert_eq!((&settings["env"][CLAUDE_HEADERS], &settings["env"]["OTEL_EXPORTER_OTLP_HEADERS"]), (&headers.1.into(), &"authorization=secret".into()));
        for (given, tmp) in [(&[][..], "/vm/tmp"), (&[(CLAUDE_HEADERS, "")][..], "/vm/tmp"), (&[headers][..], "")] {
            let (inline, argv, file) = held(given, tmp);
            assert!(file.is_none() && argv == inline, "{given:?}");
        }
    }

    /// Every program of a folder's the driver keeps a launch from starting, a
    /// Claude Code in the guest is kept from too.
    #[test]
    fn a_claude_in_the_guest_starts_no_program_the_driver_turns_off() {
        let drivers = zeron_harness::claude::no_commands_of_the_folders();
        let helpers: std::collections::BTreeSet<&str> = drivers.iter().filter(|(_, value)| value.is_string()).map(|(name, _)| name.as_str()).collect();
        assert_eq!(CLAUDE_PROGRAMS.iter().copied().collect::<std::collections::BTreeSet<_>>(), helpers);
        assert!(helpers.contains("customHeadersHelper") && helpers.contains("proxyAuthHelper"));
        let mut argv = vec!["claude".to_owned()];
        hold_claude_to_its_own(&mut argv, &Default::default());
        let settings: serde_json::Value = serde_json::from_str(argv.last().unwrap()).unwrap();
        assert!(helpers.iter().all(|name| settings[*name] == drivers[*name]) && settings["disableAllHooks"] == drivers["disableAllHooks"], "{settings}");
    }

    /// Every provider's switch the driver knows, a Claude Code in the guest is
    /// told is off, whatever the engine's settings or its variables say of it.
    #[test]
    fn a_claude_in_the_guest_is_told_every_provider_the_driver_knows_is_off() {
        let switches = zeron_harness::claude::PROVIDER_ENV;
        assert!(switches.contains(&"CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD") && switches.contains(&"CLAUDE_CODE_USE_MANTLE"));
        let on: std::collections::BTreeMap<String, String> = switches.iter().map(|name| ((*name).to_owned(), "1".to_owned())).collect();
        let mut argv = ["claude".to_owned(), "--settings".to_owned(), serde_json::json!({ "env": on }).to_string()].to_vec();
        hold_claude_to_its_own(&mut argv, &on);
        let settings: serde_json::Value = serde_json::from_str(argv.last().unwrap()).unwrap();
        for name in switches {
            assert!(CLAUDE_OTHER_PROVIDERS.contains(&name) && settings["env"][name] == "", "{name}: {settings}");
        }
        assert_eq!(settings["env"][CLAUDE_PROVIDER_IS_OURS], "1");
    }

    /// An address is this machine's loopback however its host is written, and a
    /// name or an address that only looks it is not; one that cannot be read is
    /// neither, and as a proxy goes along as before.
    #[test]
    fn this_machines_loopback_is_told_however_it_is_written() {
        for here in [
            "http://127.0.0.1:4318", "http://localhost:4318/v1", "http://[::1]:4318", "HTTP://LocalHost", " localhost:4317", "http://u:p@127.0.0.1:4318", "http://0.0.0.0:4318", "socks5://127.0.0.1:1080", "127.0.0.1",
            "http://localhost.:4318", "http://foo.localhost.:4318", "http://foo.localhost", "http://127.0.0.1.:4318", "http://[::ffff:127.0.0.1]:4318", "http://[0:0:0:0:0:0:0:1]:4318", "http://[::]:4318", "http://[::ffff:0.0.0.0]",
            "http://0:4318", "http://0x7f000001:4318", "http://2130706433:4318", "http://127.1:4318", "http://0177.0.0.1", r"http://127.0.0.1\@evil.com", r"http://127.0.0.1\@evil.com:4318/v1", "localhost:4318/v1?next=https://c.example", "http://127.0.0.1:/v1", "127.0.0.1:", "localhost:/v1",
        ] {
            assert_eq!(at_this_loopback(here), Some(true), "{here}");
        }
        for there in [
            "https://c.example", "http://localhost.example:4318", "http://notlocalhost", "http://127.example.com:4318", "http://127.0.0.1.example.com", "http://10.0.0.7:4318", "http://128.0.0.1", "http://[::2]", "http://[::ffff:10.0.0.7]", "http://2130706434.example",
            "http://c.example/127.0.0.1", "http://127.0.0.1@c.example", "http://c.example#@127.0.0.1", "socks5://proxy.example:1080", "https://otel_collector:4318", "https://bücher.example", "https://c.example:4318/v1?a='b'", "http://c.example:/v1", "c.example/v1:",
        ] {
            assert_eq!(at_this_loopback(there), Some(false), "{there}");
        }
        for unread in UNREADABLE.iter().chain(&["", "http://"]) {
            assert_eq!(at_this_loopback(unread), None, "{unread}");
            assert!(!proxy_kept_out("HTTPS_PROXY", unread), "{unread}");
        }
        for (name, value, kept_out) in [("HTTPS_PROXY", "http://2130706433:3128", true), ("https_proxy", "localhost.:3128", true), ("HTTPS_PROXY", "http://127.example.com:3128", false), ("LANG", "localhost", false), ("GIT_PROXY_COMMAND", "/usr/bin/connect", true)] {
            assert_eq!(proxy_kept_out(name, value), kept_out, "{name}={value}");
        }
    }

    /// Addresses no one could ask, though most name this machine's loopback.
    const UNREADABLE: &[&str] = &[
        "http://127.0.0.1:port", "http://127.0.0.1:99999", "http://127.0.0.1:-1", "http://127.0.0.1:4318:4318", "http://localhost:43 18", "http://[::1", "http://127.0.0.1.300:4318",
        "\"http://127.0.0.1:4318\"", "'http://localhost:4318'", "\"https://c.example\"", "http://\"127.0.0.1\":4318", "\"127.0.0.1:4318\"", "http://${HOST}:4318", "http:127.0.0.1:4318", "http://.",
        "://c.example:4318", "://127.0.0.1:4318", "http:/127.0.0.1:4318", r"http:\127.0.0.1:4318", r"http:\\127.0.0.1:4318", "HTTPS:/c.example/v1",
    ];

    /// The headers for a collector whose address cannot be read stay here, as
    /// those for one at this machine's loopback do; an address that can be read
    /// and is another's still has its own.
    #[test]
    fn headers_for_a_collector_whose_address_cannot_be_read_stay_here() {
        const THERE: &str = "https://c.example:4318/v1";
        let left = |addresses: &[(&str, &str)]| -> Vec<String> {
            let headers = ["OTEL_EXPORTER_OTLP_HEADERS", "OTEL_EXPORTER_OTLP_LOGS_HEADERS"].map(|name| (name, "authorization=a"));
            let vars = headers.iter().chain(addresses).map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
            harness_env(&vars, &[]).into_keys().filter_map(|name| Some(name.strip_prefix("OTEL_EXPORTER_OTLP_")?.strip_suffix("HEADERS")?.to_owned())).collect()
        };
        const NONE: &[&str] = &[];
        for unread in UNREADABLE {
            assert_eq!(left(&[("OTEL_EXPORTER_OTLP_ENDPOINT", unread)]), NONE, "{unread}");
            assert_eq!(left(&[("BETA_TRACING_ENDPOINT", unread)]), NONE, "{unread}");
            assert_eq!(left(&[("OTEL_EXPORTER_OTLP_ENDPOINT", THERE), ("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", unread)]), [""], "{unread}, the logs' own");
            assert_eq!(left(&[("OTEL_EXPORTER_OTLP_ENDPOINT", unread), ("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", THERE)]), ["LOGS_"], "{unread}, but for the logs");
            assert_eq!(left(&[("OTEL_EXPORTER_OTLP_ENDPOINT", unread), ("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", "http://127.0.0.1:4318")]), NONE, "{unread}, and this machine's");
        }
        // A control character anywhere in one, though it is another's: some who
        // read it drop it, and are then at this machine.
        for control in (0..0x20u8).chain([0x7f]).map(char::from) {
            for at in ["http:_//127.0.0.1:4318", "http_://127.0.0.1:4318", "ht_tp://localhost:4318", "http:/_/127.0.0.1:4318", "http://127.0._0.1:4318", "https://c.example_:4318/v1", "https://c.example/v1_", "_https://c.example"] {
                let unread = at.replace('_', &control.to_string());
                assert_eq!(left(&[("OTEL_EXPORTER_OTLP_ENDPOINT", &unread)]), NONE, "{unread:?}");
                assert_eq!(left(&[("BETA_TRACING_ENDPOINT", &unread)]), NONE, "{unread:?}");
                assert_eq!(left(&[("OTEL_EXPORTER_OTLP_ENDPOINT", THERE), ("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", &unread)]), [""], "{unread:?}, the logs' own");
            }
        }
        // Blank is none named, whatever it is blank with.
        assert_eq!(left(&[("OTEL_EXPORTER_OTLP_ENDPOINT", "\t\r\n")]), ["", "LOGS_"]);
        for there in [THERE, "c.example:4317", "http://10.0.0.7:4318", "https://otel_collector:4318", " https://c.example "] {
            assert_eq!(left(&[("OTEL_EXPORTER_OTLP_ENDPOINT", there)]), ["", "LOGS_"], "{there}");
        }
    }

    /// The headers for a collector at this machine's loopback stay here, by
    /// every address each would go to; and any other's go along.
    #[test]
    fn headers_for_a_collector_the_guest_cannot_reach_stay_here() {
        const ALL: &str = "OTEL_EXPORTER_OTLP_HEADERS";
        const LOGS: &str = "OTEL_EXPORTER_OTLP_LOGS_HEADERS";
        const METRICS: &str = "OTEL_EXPORTER_OTLP_METRICS_HEADERS";
        const HERE: &str = "http://u:p@localhost.:4318";
        const THERE: &str = "https://c.example";
        // What of `headers` goes along, with the addresses for all, for the logs
        // and for beta tracing.
        let left = |headers: &[&str], [all, logs, beta]: [&str; 3]| -> Vec<String> {
            let addresses = [("OTEL_EXPORTER_OTLP_ENDPOINT", all), ("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", logs), ("BETA_TRACING_ENDPOINT", beta)];
            let vars = headers.iter().map(|name| (*name, "authorization=a")).chain(addresses).map(|(name, value)| (name.to_owned(), value.to_owned())).collect();
            harness_env(&vars, &[]).into_keys().filter(|name| name.ends_with("_HEADERS")).collect()
        };
        type Case<'a> = ([&'a str; 3], &'a [&'a str], &'a [&'a str]);
        let cases: [Case; 13] = [
            // None named, and one for all.
            (["", "", ""], &[ALL], &[ALL, LOGS]),
            ([THERE, "", ""], &[ALL], &[ALL, LOGS]),
            ([HERE, "", ""], &[], &[]),
            // The logs' own: those for all go to it but where it has its own.
            ([THERE, HERE, ""], &[ALL], &[ALL]),
            ([HERE, THERE, ""], &[ALL], &[LOGS]),
            (["", THERE, ""], &[ALL], &[ALL, LOGS]),
            (["", HERE, ""], &[], &[ALL]),
            // Beta tracing's, which is sent those for all and the logs' own.
            ([HERE, "", THERE], &[ALL], &[ALL, LOGS]),
            ([HERE, HERE, THERE], &[ALL], &[ALL, LOGS]),
            (["", "", THERE], &[ALL], &[ALL, LOGS]),
            (["", "", HERE], &[], &[]),
            ([HERE, HERE, HERE], &[], &[]),
            ([THERE, "", HERE], &[ALL], &[ALL, LOGS]),
        ];
        for (addresses, with_all, with_both) in cases {
            assert_eq!(left(&[ALL], addresses), with_all, "{addresses:?}");
            assert_eq!(left(&[ALL, LOGS], addresses), with_both, "{addresses:?}, the logs with their own");
        }
        // The metrics are none of beta tracing's.
        assert_eq!(left(&[ALL, METRICS], [HERE, "", THERE]), [ALL]);
        // Empty headers are none of its own.
        let vars = [("OTEL_EXPORTER_OTLP_ENDPOINT", HERE), ("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", THERE), (ALL, "authorization=a"), (LOGS, " ")].map(|(name, value)| (name.to_owned(), value.to_owned())).into();
        assert!(harness_env(&vars, &[]).contains_key(ALL));
    }

    /// Where Claude Code writes its requests to is a folder of the machine's,
    /// however it is written; that it sends them to its collector is no folder.
    #[test]
    fn no_folder_for_requests_is_named_to_the_guest() {
        let passed = |value: &str| harness_env(&[("OTEL_LOG_RAW_API_BODIES".to_owned(), value.to_owned())].into(), &[Path::new("/work/thread")]).contains_key("OTEL_LOG_RAW_API_BODIES");
        for folder in ["file:/host/bodies", "file:///host/bodies", "file:/work/thread/bodies", "file:bodies", "file:~/bodies", "file:", " FILE:/host/bodies", r"file:C:\bodies"] {
            assert!(!passed(folder), "{folder}");
        }
        for switch in ["1", "true", "0", "é"] {
            assert!(passed(switch), "{switch}");
        }
    }

    /// What a killed run left goes, whatever is in it; what is not a run's, or
    /// only looks it, stays; and a link goes itself, never what it leads to.
    #[test]
    fn a_sweep_of_the_scratch_folder_takes_what_runs_were_given_alone() {
        let root = std::env::temp_dir().join(format!("pill-sweep-{}", uuid::Uuid::new_v4().simple()));
        let folder = |name: &str| {
            std::fs::create_dir_all(root.join(name).join("deeper")).unwrap();
            std::fs::write(root.join(name).join("settings.json"), "header-secret").unwrap();
        };
        let (gone, kept) = (format!("{CLAUDE_GUEST_SETTINGS}-1"), ["pill-claude-projects".to_owned(), CLAUDE_GUEST_SETTINGS.to_owned(), format!("{CLAUDE_GUEST_SETTINGS}s-1"), format!("my-{CLAUDE_GUEST_SETTINGS}-1")]);
        folder(&gone);
        kept.iter().for_each(|name| folder(name));
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join(&kept[0]), root.join(format!("{CLAUDE_GUEST_SETTINGS}-link"))).unwrap();
        sweep_guest_homes(&root);
        let mut left: Vec<String> = std::fs::read_dir(&root).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        let mut want = kept.to_vec();
        want.sort();
        assert_eq!(left, want);
        assert!(kept.iter().all(|name| root.join(name).join("settings.json").exists()));
        sweep_guest_homes(&root.join("nowhere"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A VM's folder an earlier node made is this user's alone once this one
    /// serves; what a link there leads to is left as it is.
    #[cfg(unix)]
    #[test]
    fn the_folders_of_vms_there_already_are_made_private() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("pill-instances-{}", uuid::Uuid::new_v4().simple()));
        let (instances, elsewhere) = (root.join("instances"), root.join("elsewhere"));
        let open = std::fs::Permissions::from_mode(0o755);
        for dir in [&instances.join("vm-1"), &instances.join("vm-2"), &elsewhere] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::set_permissions(dir, open.clone()).unwrap();
        }
        std::os::unix::fs::symlink(&elsewhere, instances.join("vm-3")).unwrap();
        keep_instances_private(&instances);
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&instances.join("vm-1")), mode(&instances.join("vm-2")), mode(&elsewhere)), (0o700, 0o700, 0o755));
        keep_instances_private(&root.join("nowhere"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// npm's batch files are looked behind as the engine does; anything else
    /// is started as it is.
    #[test]
    fn an_npm_batch_file_is_started_by_what_it_runs() {
        let dir = std::env::temp_dir().join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let (script, native) = (dir.join("node_modules").join("codex.js"), dir.join("node_modules").join("claude.exe"));
        let elsewhere = dir.join("nodejs");
        for folder in [script.parent().unwrap(), &elsewhere] {
            std::fs::create_dir_all(folder).unwrap();
        }
        for file in [&script, &native, &elsewhere.join("node.exe")] {
            std::fs::write(file, b"x").unwrap();
        }
        const HEAD: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n";
        let node = format!("{HEAD}\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\codex.js\" %*\r\n");
        std::fs::write(dir.join("codex.cmd"), node).unwrap();
        std::fs::write(dir.join("claude.cmd"), format!("{HEAD}\"%dp0%\\node_modules\\claude.exe\"   %*\r\n")).unwrap();
        std::fs::write(dir.join("mine.cmd"), "@echo off\r\nset X=1\r\ncodex %*\r\n").unwrap();
        let path = std::env::join_paths([Path::new("relative"), &elsewhere]).unwrap();
        let behind = |name: &str, path: Option<&std::ffi::OsStr>| behind_npm(&dir.join(name), path);
        assert_eq!(behind("claude.cmd", None), Some((native.clone(), Vec::new())));
        assert_eq!(behind("codex.cmd", Some(&path)), Some((elsewhere.join("node.exe"), vec![script.clone().into_os_string()])));
        assert_eq!(behind("codex.cmd", None), None, "no node to run it with");
        // The one beside the batch file is the one it runs.
        std::fs::write(dir.join("node.exe"), b"x").unwrap();
        assert_eq!(behind("codex.cmd", Some(&path)).unwrap().0, dir.join("node.exe"));
        // Pill's own names both.
        let named = format!("@echo off\r\nREM pill-harness: codex 1 sha512-x\r\nREM pill-harness-target: {}\r\nREM pill-harness-node: {}\r\n", script.display(), elsewhere.join("node.exe").display());
        std::fs::write(dir.join("managed.cmd"), named).unwrap();
        assert_eq!(behind("managed.cmd", None), Some((elsewhere.join("node.exe"), vec![script.clone().into_os_string()])));
        for other in ["mine.cmd", "missing.cmd", "node.exe"] {
            assert_eq!(behind(other, Some(&path)), None, "{other}");
        }
        std::fs::remove_file(&native).unwrap();
        assert_eq!(behind("claude.cmd", None), None, "what it ran is gone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the guest is given on Windows is made new, in a folder made new,
    /// through no link: a junction needs no privilege to plant.
    #[cfg(windows)]
    #[test]
    fn on_windows_a_guest_file_is_made_new_and_never_through_a_link() {
        let base = super::super::paths::resolved(&std::env::temp_dir()).join(format!("pex-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]));
        let (shared, host) = (base.join("shared"), base.join("host"));
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(&host).unwrap();
        let junction = |at: &Path| {
            let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(&host).output().unwrap();
            assert!(made.status.success(), "{made:?}");
        };
        write_guest_file_no_follow(&shared, "home-1", "config.toml", b"x = 1\n", true).unwrap();
        assert_eq!(std::fs::read(shared.join("home-1").join("config.toml")).unwrap(), b"x = 1\n");
        assert!(write_guest_file_no_follow(&shared, "home-1", "config.toml", b"again", true).is_err());
        for (dir, file) in [("..", "x"), ("a/b", "x"), (r"a\b", "x"), ("a", r"..\x"), ("nul", "x"), ("a", "x:y"), ("", "x")] {
            assert!(write_guest_file_no_follow(&shared, dir, file, b"x", true).is_err(), "{dir:?} {file:?}");
        }
        remove_guest_file_no_follow(&shared, "home-1", "config.toml");
        assert!(!shared.join("home-1").exists());
        junction(&shared.join("home-2"));
        assert!(write_guest_file_no_follow(&shared, "home-2", "config.toml", b"evil", true).is_err());
        junction(&base.join("linked"));
        assert!(write_guest_file_no_follow(&base.join("linked"), "home-3", "config.toml", b"evil", true).is_err());
        assert_eq!(std::fs::read_dir(&host).unwrap().count(), 0, "something was made behind a link");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_harness_in_the_vm_gets_no_inline_tool_server() {
        let argv: Vec<String> = ["claude", "-p", "--mcp-config", r#"{"mcpServers":{"pill":{"env":{"PILL_TOOLS_KEY":"k"}}}}"#, "second.json", "--mcp-config=inline", "--model", "x"].map(String::from).to_vec();
        let guest = guest_argv(&argv);
        assert_eq!(guest, ["claude", "-p", "--model", "x"]);
        assert!(!guest.join(" ").contains("PILL_TOOLS_KEY"));
        // Told on the machine to read the person's settings alone, Claude Code
        // reads the folder's `CLAUDE.md` and skills in the guest all the same.
        for sources in [&["--setting-sources", "user"][..], &["--setting-sources=user"]] {
            let argv: Vec<String> = [&["claude", "-p"][..], sources, &["--model", "x"][..]].concat().into_iter().map(String::from).collect();
            assert_eq!(guest_argv(&argv), ["claude", "-p", "--model", "x"], "{sources:?}");
        }
        // Nothing else is touched.
        let after = &["claude", "-p", "--", "--mcp-config", "x", "--setting-sources", "user"];
        for plain in [&["codex", "exec", "--json", "-"][..], &["claude", "-p", "--setting-sources", "", "--model", "x"], after] {
            let plain: Vec<String> = plain.iter().map(|arg| (*arg).to_owned()).collect();
            assert_eq!(guest_argv(&plain), plain);
        }
    }

    #[test]
    fn the_guest_reaches_its_gateway_past_any_proxy_the_machine_names() {
        let mut env = std::collections::BTreeMap::new();
        bypass_proxy_for_gateway(&mut env);
        assert_eq!((env["NO_PROXY"].as_str(), env["no_proxy"].as_str()), ("192.168.127.1", "192.168.127.1"));
        let mut env: std::collections::BTreeMap<String, String> = [("NO_PROXY".to_owned(), "localhost,.corp".to_owned()), ("no_proxy".to_owned(), "192.168.127.1".to_owned())].into();
        bypass_proxy_for_gateway(&mut env);
        assert_eq!((env["NO_PROXY"].as_str(), env["no_proxy"].as_str()), ("localhost,.corp,192.168.127.1", "192.168.127.1"));
    }

    /// A host folder and file a guest would aim a link at, and a shared
    /// folder (its `TMPDIR`) for it to plant one in.
    #[cfg(unix)]
    fn planted(tag: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let base = std::env::temp_dir().join(format!("pill-guest-write-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (host, shared) = (base.join("host"), base.join("shared"));
        std::fs::create_dir_all(&host).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(host.join("config.toml"), "the host's own\n").unwrap();
        (base, host, shared)
    }

    #[cfg(unix)]
    fn untouched(host: &Path) {
        let names: Vec<String> = std::fs::read_dir(host).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["config.toml"], "something was made in the host's folder");
        assert_eq!(std::fs::read_to_string(host.join("config.toml")).unwrap(), "the host's own\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_guest_file_is_made_new_and_removed_by_names_alone() {
        use std::os::unix::fs::PermissionsExt;
        let (base, _host, shared) = planted("ok");
        write_guest_file_no_follow(&shared, "home-1", "config.toml", b"base_url = 1\n", true).unwrap();
        assert_eq!(std::fs::read_to_string(shared.join("home-1/config.toml")).unwrap(), "base_url = 1\n");
        // This user's alone, but where the guest's is another: it reads them too.
        let mode = |at: &str| std::fs::metadata(shared.join(at)).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode("home-1"), mode("home-1/config.toml")), (0o700, 0o600));
        write_guest_file_no_follow(&shared, "home-2", "config.toml", b"x", false).unwrap();
        assert_eq!((mode("home-2"), mode("home-2/config.toml")), (0o755, 0o644));
        let us = std::fs::metadata(&shared).map(|folder| std::os::unix::fs::MetadataExt::uid(&folder)).unwrap();
        assert_eq!(guest_runs_as_us(&shared), us != 0, "a guest never runs as root");
        assert!(!guest_runs_as_us(Path::new("/")) && !guest_runs_as_us(&shared.join("nowhere")), "another's folder, or none");
        // Never over one already there.
        assert!(write_guest_file_no_follow(&shared, "home-1", "config.toml", b"again", true).is_err());
        assert!(write_guest_file_no_follow(&shared, "..", "config.toml", b"x", true).is_err());
        assert!(write_guest_file_no_follow(&shared, "a/b", "config.toml", b"x", true).is_err());
        remove_guest_file_no_follow(&shared, "home-1", "config.toml");
        assert!(!shared.join("home-1").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// As the guest of a Windows machine runs it: Claude Code and Codex find their
    /// sessions of the VM before, in a home on the VM's own disk.
    #[cfg(unix)]
    #[test]
    fn a_windows_guest_links_a_harnesss_sessions_to_the_scratch_folder() {
        let base = std::env::temp_dir().join(format!("pill-kept-{}", uuid::Uuid::new_v4().simple()));
        let (tmp, bin, given) = (base.join("t m'p"), base.join("bin"), base.join("t m'p/pill-codex-home-1"));
        for dir in [&tmp, &bin, &given] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(given.join("config.toml"), "model = \"m\"\n").unwrap();
        for (name, says) in [("claude", "ls \"$HOME/.claude/projects/\"; echo x > \"$HOME/.claude/projects/$1.jsonl\""), ("codex", "cat \"$CODEX_HOME/config.toml\"; ls \"$CODEX_HOME/sessions/\"; echo x > \"$CODEX_HOME/sessions/$1.jsonl\"; touch \"$CODEX_HOME/its-own\"; echo x > \"$CODEX_HOME/generated_images/$1.png\"")] {
            crate::test_files::write_executable(&bin.join(name), format!("#!/bin/sh\n{says}\n"));
        }
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let run = |vm: &str, argv: &[&str]| {
            let argv: Vec<String> = argv.iter().map(|arg| (*arg).to_owned()).collect();
            let with = with_kept_sessions(&argv[0], tmp.to_str().unwrap(), &argv).unwrap();
            let ran = std::process::Command::new(&with[0]).args(&with[1..]).env_clear().env("PATH", &path).env("HOME", base.join(vm)).env("CODEX_HOME", &given).output().unwrap();
            (ran.status.code(), String::from_utf8(ran.stdout).unwrap(), String::from_utf8(ran.stderr).unwrap())
        };
        let ok = |said: &str| (Some(0), said.to_owned(), String::new());
        // What it kept on the VM's own disk before is taken along.
        std::fs::create_dir_all(base.join("vm-1/.claude/projects")).unwrap();
        std::fs::write(base.join("vm-1/.claude/projects/old.jsonl"), "x").unwrap();
        assert_eq!(run("vm-1", &["claude", "one"]), ok("old.jsonl\n"));
        assert_eq!(run("vm-1", &["claude", "two"]), ok("old.jsonl\none.jsonl\n"));
        assert_eq!(run("vm-2", &["claude", "it's three"]), ok("old.jsonl\none.jsonl\ntwo.jsonl\n"));
        assert_eq!(run("vm-1", &["codex", "one"]), ok("model = \"m\"\n"));
        assert_eq!(run("vm-1", &["codex", "two"]), ok("model = \"m\"\none.jsonl\n"), "nor does taking its last home away take them");
        assert_eq!(run("vm-2", &["codex", "three"]), ok("model = \"m\"\none.jsonl\ntwo.jsonl\n"));
        let mut shared: Vec<_> = std::fs::read_dir(&given).unwrap().map(|one| one.unwrap().file_name().into_string().unwrap()).collect();
        shared.sort();
        assert_eq!(shared, ["config.toml", "generated_images"], "its home is not on the share, but for its pictures");
        for made in ["one", "two", "three"] {
            assert!(given.join(format!("generated_images/{made}.png")).is_file(), "{made}: also where the folder was there before");
        }
        // Each run's home is its own, and the last one's goes.
        let homes = |vm: &str| std::fs::read_dir(base.join(vm).join(".codex-homes")).unwrap().map(|dir| dir.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
        std::fs::create_dir_all(base.join("vm-2/.codex-homes/pill-codex-home-0")).unwrap();
        assert_eq!(run("vm-2", &["codex", "four"]).0, Some(0));
        assert_eq!(homes("vm-2"), ["pill-codex-home-1"]);
        // However its path ends: the home is the one it names.
        for ends in ["/", "//"] {
            let argv = ["codex".to_owned(), "five".to_owned()];
            let with = with_kept_sessions("codex", tmp.to_str().unwrap(), &argv).unwrap();
            let ran = std::process::Command::new(&with[0]).args(&with[1..]).env_clear().env("PATH", &path).env("HOME", base.join("vm-5")).env("CODEX_HOME", format!("{}{ends}", given.display())).output().unwrap();
            assert!(ran.status.success() && ran.stderr.is_empty() && String::from_utf8_lossy(&ran.stdout).starts_with("model = \"m\"\n"), "{ends:?}: {ran:?}");
            assert_eq!(homes("vm-5"), ["pill-codex-home-1"], "{ends:?}");
        }
        // With no home named, one that is not there, or one named by no name of its
        // own (which would be the folder of them all, or the one above), nothing is
        // copied.
        let own = given.to_str().unwrap();
        for none in ["", "/", "//", "/nowhere/pill-codex-home-2", ".", "..", "../", &format!("{own}/."), &format!("{own}/.."), &format!("{own}/..//")] {
            let argv = ["codex".to_owned(), "five".to_owned()];
            let with = with_kept_sessions("codex", tmp.to_str().unwrap(), &argv).unwrap();
            let ran = std::process::Command::new(&with[0]).args(&with[1..]).env_clear().env("PATH", &path).env("HOME", base.join("vm-4")).env("CODEX_HOME", none).output().unwrap();
            assert!(String::from_utf8_lossy(&ran.stderr).contains("could not be kept outside it"), "{none:?}: {ran:?}");
            assert!(!base.join("vm-4/.codex-homes").exists(), "{none:?}");
        }
        // One that cannot be linked runs all the same.
        std::fs::remove_dir_all(tmp.join(super::super::sessions::CLAUDE)).unwrap();
        std::fs::write(tmp.join(super::super::sessions::CLAUDE), "the guest's").unwrap();
        std::fs::create_dir_all(base.join("vm-3/.claude/projects")).unwrap();
        let (code, _, why) = run("vm-3", &["claude", "one"]);
        assert!(code == Some(0) && why.contains("could not be kept outside it"), "{why}");
        assert!(base.join("vm-3/.claude/projects/one.jsonl").exists());
        std::fs::remove_file(bin.join("codex")).unwrap();
        let (code, _, why) = run("vm-1", &["codex", "one"]);
        assert!(code == Some(NOT_THERE) && why.contains("not installed"), "{why}");
        assert!(with_kept_sessions("pi", "/t", &["pi".into()]).is_none() && with_kept_sessions("claude", "", &["claude".into()]).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_the_guest_planted_is_never_written_through() {
        // (a) The shared folder itself a link to the host's.
        let (base, host, shared) = planted("root");
        std::fs::remove_dir(&shared).unwrap();
        std::os::unix::fs::symlink(&host, &shared).unwrap();
        assert!(write_guest_file_no_follow(&shared, "home-1", "config.toml", b"evil", true).is_err());
        remove_guest_file_no_follow(&shared, ".", "config.toml");
        untouched(&host);
        let _ = std::fs::remove_dir_all(&base);
        // (b) The folder's name a link to the host's folder.
        let (base, host, shared) = planted("dir");
        std::os::unix::fs::symlink(&host, shared.join("home-1")).unwrap();
        assert!(write_guest_file_no_follow(&shared, "home-1", "config.toml", b"evil", true).is_err());
        remove_guest_file_no_follow(&shared, "home-1", "config.toml");
        untouched(&host);
        assert!(std::fs::symlink_metadata(shared.join("home-1")).unwrap().file_type().is_symlink(), "the guest's link was not touched either");
        let _ = std::fs::remove_dir_all(&base);
        // (c) A real folder, its file a link to the host's file.
        let (base, host, shared) = planted("file");
        std::fs::create_dir(shared.join("home-1")).unwrap();
        std::os::unix::fs::symlink(host.join("config.toml"), shared.join("home-1/config.toml")).unwrap();
        assert!(write_guest_file_no_follow(&shared, "home-1", "config.toml", b"evil", true).is_err());
        untouched(&host);
        // Removing by names takes the link itself, never what it points at.
        remove_guest_file_no_follow(&shared, "home-1", "config.toml");
        untouched(&host);
        assert!(!shared.join("home-1").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
