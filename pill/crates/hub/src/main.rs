//! `pill-hub`: the hub of one workspace, and a small way to talk to it.
//!
//! ```text
//! pill-hub init --workspace <name> --owner <name> [--timezone <IANA|auto>]
//! pill-hub run
//! pill-hub pair <name>                    pairs a node; prints its id and key once
//! pill-hub device <name> [--node <id>]    pairs a device; prints its id and token once.
//!                                         `--node`: the machine it runs on
//! pill-hub reset-devices [--yes]          signs out every paired device, with the
//!                                         hub stopped: the way back in when all
//!                                         of them are lost
//! pill-hub cmd <command> ['<args>']       any command in the record's list
//! pill-hub read <read> ['<args>']         any read beside them: board.read...
//! pill-hub threads index ['<args>']       the work registry: threads.index
//! pill-hub threads register '<args>'      thread.register
//! pill-hub get <what> ['<json>']          row, rows, thread, transcript, changes,
//!                                         events, queue, nodes, status, commands,
//!                                         secrets, requests, gateway, tools,
//!                                         devices, clients, reads
//! pill-hub refresh-connection             looks again at how screens reach the
//!                                         hub, after `tailscale serve` say
//! pill-hub follow [<rev>]                 the change feed, a line at a time
//! pill-hub secret <name> [--drop]         keeps what is read from standard input
//!                                         under a name; the value is never shown.
//!                                         Only before the first device is paired:
//!                                         after, in Settings → Vault
//! pill-hub usage [--range 30d] [--tz <IANA>] [--group-by model] [--json]
//!                                         usage at API list prices
//! pill-hub usage rebuild                  builds the usage rollups again
//! pill-hub gateway stop                   ends the gateway for model requests,
//!                                         which a stopped hub leaves running
//! pill-hub review-link [--url https://…]  a review hub's reviewer pairing
//!                                         link (PILL_HUB_REVIEW_MODE=1)
//! pill-hub self-check [--data <dir>]      what this build is and whether it reads
//!                                         the record there (before a swap)
//! pill-hub --version                      `pill-hub <version>`
//! ```
//!
//! The hub's folder comes from `--data` or `PILL_HUB_DATA`. `cmd` speaks as
//! the workspace's first owner unless `--as-member`, `--as-thread <token>`
//! or `--as-outside <name>` says otherwise. Every answer is one line of
//! JSON, and the exit status says whether it was done. With `--as-thread`,
//! `cmd` and `read` are that thread's tool calls: only its tools answer,
//! and a blocking `thread.ask_peer` waits for the peer's answer, as the tool
//! does.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

mod board_cli;

/// Rust's own allocations on Linux: glibc keeps up to eight arenas a core,
/// each pinned by whatever small thing still lives in it, so a burst over
/// many threads left the hub gigabytes that [`housekeeping`]'s trim could
/// not give back. The bundled SQLite's go to the C library all the same
/// ([`cap_c_arenas`]).
#[cfg(target_os = "linux")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(target_os = "linux")]
extern "C" {
    /// Sets an option of mimalloc's unless its environment variable did.
    fn mi_option_set_default(option: libc::c_int, value: libc::c_long);
    /// Gives back what mimalloc holds free: the calling thread's, and the
    /// pages threads that ended left behind. `force`: all of it at once,
    /// however long it takes.
    fn mi_collect(force: bool);
}

/// mimalloc's `mi_option_purge_delay`, which its crate does not name: how
/// long, in milliseconds, it holds freed pages before the system has them.
#[cfg(target_os = "linux")]
const PURGE_DELAY: libc::c_int = 15;

/// Has mimalloc give freed pages back at once, not a second later and only
/// if something is allocated then, unless `MIMALLOC_PURGE_DELAY` says
/// otherwise. Called before a second thread is started.
#[cfg(target_os = "linux")]
fn purge_at_once() {
    // SAFETY: it only sets a number of the allocator's own; no other thread
    // is running yet to read it.
    unsafe { mi_option_set_default(PURGE_DELAY, 0) };
}
#[cfg(not(target_os = "linux"))]
fn purge_at_once() {}

use pill_hub::clock::SystemClock;
use pill_hub::config::Config;
use pill_hub::{gateway, keys, record, Hub};
use serde_json::{json, Value};

/// The options that take a value.
/// The exit status of a hub that drained for a restart (`EX_TEMPFAIL`).
const EX_TEMPFAIL: u8 = 75;

const VALUED: &[&str] = &["data", "socket", "workspace", "owner", "kind", "label", "timezone", "id", "as-member", "as-thread", "as-outside", "as-thread-id", "expect", "to", "token", "range", "tz", "group-by", "days", "url", "node"];

/// The options that take a value only when one follows (a number): `usage
/// demo --live 5` (or `--live=5`) writes five live turns. After `plugin
/// test` it is a switch alone, wherever it stands, so it never takes the
/// next word, even a path that is a number.
const COUNTED: &[&str] = &["live"];

/// The commands under which a counted option is a switch alone.
const SWITCH_UNDER: &[&str] = &["plugin"];

struct Args {
    words: Vec<String>,
    options: HashMap<String, String>,
    switches: Vec<String>,
}

impl Args {
    fn parse(given: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut args = Args { words: Vec::new(), options: HashMap::new(), switches: Vec::new() };
        let mut given = given.peekable();
        while let Some(word) = given.next() {
            // `--name=value`: the value given with the option itself.
            if let Some((name, value)) = word.strip_prefix("--").and_then(|rest| rest.split_once('=')) {
                if name.is_empty() {
                    return Err(format!("`{word}` names no option"));
                }
                if COUNTED.contains(&name) && value.parse::<u64>().is_err() {
                    return Err(format!("--{name} is a count: `{value}` is not one"));
                }
                args.options.insert(name.to_owned(), value.to_owned());
                continue;
            }
            let switch_only = args.words.first().is_some_and(|first| SWITCH_UNDER.contains(&first.as_str()));
            match word.strip_prefix("--") {
                Some(name) if COUNTED.contains(&name) && switch_only => args.switches.push(name.to_owned()),
                Some(name) if VALUED.contains(&name) => {
                    let value = given.next().ok_or(format!("--{name} needs a value"))?;
                    args.options.insert(name.to_owned(), value);
                }
                Some(name) if COUNTED.contains(&name) => match given.next_if(|next| next.parse::<u64>().is_ok()) {
                    Some(value) => {
                        args.options.insert(name.to_owned(), value);
                    }
                    None => args.switches.push(name.to_owned()),
                },
                Some(name) if !name.is_empty() => args.switches.push(name.to_owned()),
                _ => args.words.push(word),
            }
        }
        Ok(args)
    }

    fn option(&self, name: &str) -> Option<&str> {
        self.options.get(name).map(String::as_str)
    }

    /// Whether a switch was given, with a value or without.
    fn on(&self, name: &str) -> bool {
        self.switches.iter().any(|s| s == name) || self.options.contains_key(name)
    }
}

fn config(args: &Args) -> Result<Config, String> {
    let mut config = match args.option("data") {
        Some(data) => {
            // The folder given on the command line, and everything else as
            // the environment says.
            std::env::set_var("PILL_HUB_DATA", data);
            Config::from_env()?
        }
        None => Config::from_env()?,
    };
    if let Some(socket) = args.option("socket") {
        config.socket = PathBuf::from(socket);
    }
    Ok(config)
}

fn read_trimmed(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map(|text| text.trim().to_owned()).map_err(|err| format!("{}: {err}", path.display()))
}

/// Who the command line speaks as.
fn caller(config: &Config, args: &Args) -> Result<Value, String> {
    if let Some(token) = args.option("as-thread") {
        return Ok(json!({ "kind": "thread", "token": token }));
    }
    let key = read_trimmed(&config.local_key_path())?;
    // A thread's seat, which the hub takes only while PILL_HUB_DEMO_SEATS=1.
    if let Some(thread) = args.option("as-thread-id") {
        return Ok(json!({ "kind": "seat", "thread": thread, "key": key }));
    }
    // The hub's own seat (PILL_HUB_DEMO_SEATS=1): a demo staging what only the hub does.
    if args.on("as-hub") {
        return Ok(json!({ "kind": "hub_seat", "key": key }));
    }
    if let Some(name) = args.option("as-outside") {
        return Ok(json!({ "kind": "outside", "name": name, "key": key }));
    }
    let member = match args.option("as-member") {
        Some(member) => member.to_owned(),
        None => read_trimmed(&config.owner_path())?,
    };
    Ok(json!({ "kind": "member", "member": member, "key": key }))
}

fn json_word(word: Option<&String>, what: &str) -> Result<Value, String> {
    match word {
        Some(text) => serde_json::from_str(text).map_err(|err| format!("{what} is not JSON: {err}")),
        None => Ok(json!({})),
    }
}

/// A connection to the hub's socket at `socket`: on Windows the named pipe
/// its file names, refused unless it is this user's alone before a word
/// (a key, a token) is written to it (`pill_hub::win_os`).
#[cfg(unix)]
fn connect(socket: &Path) -> Result<std::os::unix::net::UnixStream, String> {
    std::os::unix::net::UnixStream::connect(socket).map_err(|err| format!("{}: {err}", socket.display()))
}

#[cfg(windows)]
fn connect(socket: &Path) -> Result<std::fs::File, String> {
    pill_hub::win_os::connect_pipe_from_file_sync(socket, Duration::from_secs(5)).map_err(|err| format!("{}: {err}", socket.display()))
}

/// Sends one request and reads its answer.
fn call(socket: &Path, request: &Value) -> Result<Value, String> {
    let mut stream = connect(socket)?;
    writeln!(stream, "{request}").map_err(|err| err.to_string())?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).map_err(|err| err.to_string())?;
    if line.trim().is_empty() {
        return Err("the hub hung up without an answer".into());
    }
    serde_json::from_str(&line).map_err(|err| format!("the hub's answer is not JSON: {err}"))
}

/// Prints an answer, and says whether it was done.
fn show(answer: &Value) -> ExitCode {
    println!("{answer}");
    if answer["ok"].as_bool() == Some(true) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn init(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let workspace = args.option("workspace").ok_or("--workspace is missing: the workspace's name")?;
    let owner = args.option("owner").ok_or("--owner is missing: its first owner's name")?;
    // Left out, a workspace a person makes reads its clock times where its
    // hub is, not in UTC.
    let timezone = args.option("timezone").unwrap_or(pill_proto::settings::AUTO_TIMEZONE);
    // Refused before anything is made.
    record::check_timezone(timezone).map_err(|err| err.to_string())?;
    std::fs::create_dir_all(&config.data).map_err(|err| format!("{}: {err}", config.data.display()))?;
    if record::is_made(&config.record_path()).map_err(|err| err.to_string())? {
        return Err(format!("{}: a workspace has already been made here", config.data.display()));
    }
    let member = record::init_with_timezone(&config.record_path(), workspace, owner, timezone, &SystemClock).map_err(|err| err.to_string())?;
    std::fs::write(config.owner_path(), member.to_string()).map_err(|err| err.to_string())?;
    keys::local_key(&config.local_key_path())?;
    let mut made = json!({ "ok": true, "owner": member });
    // The folder may have had a workspace, lost to a failed update: the new
    // one is not it. On the line too, for `pill setup`.
    if let Some(left) = pill_hub::left_warning(&config.data) {
        let warning = format!("this workspace is a new, empty one, and there may have been another here: {left}");
        eprintln!("pill-hub: warning: {warning}");
        made["warning"] = json!(warning);
    }
    println!("{made}");
    Ok(ExitCode::SUCCESS)
}

/// Raise the limit on open files as far as the system allows, as the node
/// does: the record opens a connection per reader (shared and short-read
/// pools alike), each holding its files open, and a soft limit at or under
/// `record::FEW_FILES` shrinks both pools. Returns the soft limit before and
/// after. Only `pill-hub run` raises it: test processes keep theirs.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)]
fn raise_open_files() -> (u64, u64) {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `limit` is a valid rlimit for each call to read or write.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
            return (0, 0);
        }
        let before = limit.rlim_cur;
        // Some systems refuse the hard limit itself however high it reads.
        let mut want = limit.rlim_max;
        if cfg!(target_os = "macos") {
            want = want.min(10_240);
        }
        if limit.rlim_cur < want {
            limit.rlim_cur = want;
            if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) != 0 {
                return (before as u64, before as u64);
            }
        }
        (before as u64, limit.rlim_cur as u64)
    }
}

/// Windows has no limit on open files to raise: `(0, 0)`.
#[cfg(not(unix))]
fn raise_open_files() -> (u64, u64) {
    (0, 0)
}

/// The stack of each thread the debug hub's runtime starts, its workers and
/// its blocking threads alike (`thread_stack_size` sets both): unoptimised
/// frames of the hub's own futures (`run`, `on_events`, `dispatch`) come to
/// about 1.9 MiB, close to Rust's 2 MiB default and over it when
/// `RUST_MIN_STACK` lowers that. Pages are only taken as they are touched;
/// release builds keep the default.
#[cfg(debug_assertions)]
const DEBUG_WORKER_STACK_SIZE: usize = 8 * 1024 * 1024;

/// The most threads the runtime keeps for blocking work (tokio's default is
/// 512): what comes past them waits its turn. Downloads of public cards hold
/// one each while they are read, up to 64 (`pill_hub::relay::CARD_TASKS_MOST`).
const MAX_BLOCKING_THREADS: usize = 128;

/// The hub's multi-threaded runtime.
fn hub_runtime() -> Result<tokio::runtime::Runtime, String> {
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    builder.enable_all().max_blocking_threads(MAX_BLOCKING_THREADS);
    #[cfg(debug_assertions)]
    builder.thread_stack_size(DEBUG_WORKER_STACK_SIZE);
    builder.build().map_err(|err| err.to_string())
}

/// The variable that sets, in MiB, how large the hub's standard output and
/// error files grow before they move to `.old` (64 by default, as the
/// node's `PILL_NODE_STDIO_LOG_MAX_MB`); `0` never moves them.
const STDIO_LOG_MAX_MB: &str = "PILL_HUB_STDIO_LOG_MAX_MB";

fn run(args: &Args) -> Result<ExitCode, String> {
    // Before the record opens its readers, which size their pools by it.
    let (_, nofile_after) = raise_open_files();
    let mut config = config(args)?;
    // The master key leaves the environment while the process still has one
    // thread: nothing the hub starts can inherit it.
    config.master_key = keys::kek::take_env()?;
    // So does the desktop app's server and its token.
    config.desktop_control = pill_hub::desktop_control::take_env();
    // The status pipe and the clients' socket of the watchdog that started
    // it, if one did: out of the environment before a second thread.
    pill_hub::phase::init_from_env();
    // The files launchd points its output at (`logs/pill-hub.out.log`,
    // `logs/pill-hub.err.log`) kept bounded as the node's are: `.old`,
    // `.old.2`. A second thread from here on.
    // `writeln!`, not `eprintln!`: a full disk or a broken stderr must not
    // panic the thread that keeps it bounded.
    pill_stdio_log::keep_bounded("pill-hub", STDIO_LOG_MAX_MB, |said| {
        let _ = writeln!(std::io::stderr(), "pill-hub: {said}");
    });
    let runtime = hub_runtime()?;
    housekeeping(config.trim_ms, runtime.handle().clone())?;
    runtime.block_on(async move {
        // SIGHUP's handler goes in before the hub starts: it says `healthy`
        // from inside `Hub::start`, and pill-watchdog may pass on a reload's
        // SIGHUP as soon as it has. One that came before the handler would
        // kill the hub instead of draining it; one that comes while it starts
        // is a reload once it is up. SIGTERM's goes in after, so a stop still
        // ends a slow start (a long migration) at once, as Ctrl-C does: the
        // desktop app waits only so long on quit before it kills the watchdog.
        #[cfg(unix)]
        use tokio::signal::unix::{signal, SignalKind};
        #[cfg(unix)]
        let mut hangup = signal(SignalKind::hangup()).map_err(|err| err.to_string())?;
        // Windows has no SIGHUP: nothing asks it to restart.
        #[cfg(windows)]
        let mut hangup = NoRestart;
        let hub = Hub::start(config, Arc::new(SystemClock)).await?;
        #[cfg(unix)]
        let mut term = signal(SignalKind::terminate()).map_err(|err| err.to_string())?;
        #[cfg(windows)]
        let mut term = Terminate::install()?;
        eprintln!(
            "pill-hub: nodes dial {}; commands come in on {}",
            hub.node_address(),
            hub.config.socket.display()
        );
        eprintln!(
            "pill-hub: record opened with {} shared and {} fast readers (nofile soft limit {})",
            hub.record.readers(),
            hub.record.fast_readers(),
            nofile_after
        );
        match &hub.gateway {
            Some(gateway) => eprintln!("pill-hub: model requests are taken at {}", gateway.address()),
            None => eprintln!("pill-hub: no gateway for model requests is kept (PILL_HUB_GATEWAY names its program)"),
        }
        // SIGTERM and Ctrl-C stop; SIGHUP drains for a restart and exits
        // with EX_TEMPFAIL (75), so a service manager that restarts on a
        // failed exit brings the new hub up. Either way the gateway keeps
        // running, and nodes and clients reconnect.
        // Turned off from Settings: it stops as it would on SIGTERM.
        let mut off = hub.places.turned_off();
        // Its own update staged and checked: it stops for pill-watchdog to
        // swap it (exit 76).
        let mut swap = hub.fleet.swap.subscribe();
        let mut updating = None;
        let restart = tokio::select! {
            _ = tokio::signal::ctrl_c() => false,
            _ = term.recv() => false,
            _ = hangup.recv() => true,
            _ = off.wait_for(|off| *off) => {
                eprintln!("pill-hub: turned off; start it again with pill-hub run");
                false
            }
            to = swap.wait_for(|to| to.is_some()) => {
                updating = to.ok().and_then(|to| to.clone());
                true
            }
        };
        let within = Duration::from_millis(hub.config.drain_ms);
        match &updating {
            Some(pill_hub::fleet::SwapTarget { version: to, hub_only }) => {
                eprintln!("pill-hub: updating to {to}{}; draining", if *hub_only { " (the hub alone: this machine's node runs on)" } else { "" });
                pill_hub::phase::say(pill_hub::phase::Phase::Updating { to: to.clone() });
                if let Some(clients) = &hub.clients {
                    clients.feed.stop_for_update(to);
                }
            }
            None => {
                eprintln!("pill-hub: {}; draining", if restart { "restarting" } else { "stopping" });
                pill_hub::phase::say(pill_hub::phase::Phase::Draining);
            }
        }
        // A second stop while it drains is someone who will not wait: the
        // hub exits at once. What is on disk stays; nodes resend the rest.
        // A restart (a SIGHUP, or the swap to a release that is the hub's
        // alone) leaves this machine's node running, every turn it runs
        // going on, for the hub that comes back. A stop, or a swap that
        // updates the node, stops it: the new hub starts it on the new
        // binary.
        let mode = drain_mode(restart, updating.as_ref());
        // The warm snapshot of the swap asked (its databases pinned so
        // nothing is checkpointed into them): taken before the drain
        // consumes the hub, and held through it.
        let warm_pins = hub.fleet.take_warm_pins();
        tokio::select! {
            _ = hub.drain_with(within, mode) => {}
            _ = tokio::signal::ctrl_c() => eprintln!("pill-hub: stopped again while draining; exiting now"),
            _ = term.recv() => eprintln!("pill-hub: stopped again while draining; exiting now"),
            _ = hangup.recv() => eprintln!("pill-hub: stopped again while draining; exiting now"),
        }
        // Dropped, the runtime waits for what still runs on its blocking
        // threads: never for a clip's smaller copy.
        pill_hub::attachments::stop_media_previews();
        Ok(if updating.is_some() {
            // Never closed here: closing them would checkpoint the log
            // into the databases the warm copies are of. The system closes
            // them as the process ends, and the watchdog takes the copies.
            std::mem::forget(warm_pins);
            ExitCode::from(pill_hub::fleet::EXIT_SWAP)
        } else if restart {
            ExitCode::from(EX_TEMPFAIL)
        } else {
            ExitCode::SUCCESS
        })
    })
}

/// How the hub drains for what ended its run: `restart` (a SIGHUP or a
/// swap), and the swap it stops for, if any.
fn drain_mode(restart: bool, swap: Option<&pill_hub::fleet::SwapTarget>) -> pill_hub::DrainMode {
    match swap {
        Some(target) if !target.hub_only => pill_hub::DrainMode::Stop,
        _ if restart => pill_hub::DrainMode::Restart,
        _ => pill_hub::DrainMode::Stop,
    }
}

/// `pill-hub self-check`: what this build is, and whether it can take over
/// the record in `--data` (its schema is one this build reads). The
/// running hub asks it of a new release before the swap.
fn self_check(args: &Args) -> Result<ExitCode, String> {
    let data = args.option("data").map(PathBuf::from).or_else(|| std::env::var("PILL_HUB_DATA").ok().map(PathBuf::from));
    let report = pill_hub::fleet::self_check_report(data.as_deref());
    println!("{report}");
    Ok(if report["ok"] == true { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn pair(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let name = args.words.get(1).ok_or("pair what? give the node a name")?;
    // The node's key is made here and shown once. The hub keeps its digest.
    let key = keys::random_hex(32)?;
    let mut pairing = json!({ "name": name, "public_key": keys::digest(&key) });
    if let Some(id) = args.option("id") {
        pairing["id"] = json!(id);
    }
    let request = json!({ "do": "command", "as": caller(&config, args)?, "name": "node.pair", "args": pairing });
    let answer = call(&config.socket, &request)?;
    if answer["ok"].as_bool() != Some(true) {
        return Ok(show(&answer));
    }
    let node = answer["result"]["output"]["row"]["id"].clone();
    println!("{}", json!({ "ok": true, "node": node, "key": key }));
    Ok(ExitCode::SUCCESS)
}

/// Pairs a device of the member who asks: a client of the feed.
fn device(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let name = args.words.get(1).ok_or("pair what? give the device a name")?;
    // The device's token is made here and shown once. The hub keeps its digest.
    let token = keys::random_hex(32)?;
    let mut pairing = json!({ "name": name, "public_key": keys::digest(&token) });
    if let Some(id) = args.option("id") {
        pairing["id"] = json!(id);
    }
    // The machine it runs on, where that is one of the hub's nodes.
    if let Some(node) = args.option("node") {
        pairing["node"] = json!(node);
    }
    let request = json!({ "do": "command", "as": caller(&config, args)?, "name": "device.pair", "args": pairing });
    let answer = call(&config.socket, &request)?;
    if answer["ok"].as_bool() != Some(true) {
        return Ok(show(&answer));
    }
    let device = answer["result"]["output"]["row"]["id"].clone();
    println!("{}", json!({ "ok": true, "device": device, "token": token }));
    Ok(ExitCode::SUCCESS)
}

/// `pill-hub reset-devices`: every paired device signed out, with the hub
/// stopped ([`pill_hub::reset_devices`]), for an owner who lost them all.
/// Asks first, as `plugin test --live` does: `--yes` answers for a script.
fn reset_devices(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    if !args.on("yes") {
        if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
            return Err("this signs out every device paired with this hub, and there is no terminal to ask at: pass --yes".into());
        }
        eprint!("This signs out every device paired with the hub in {}. Go on? [y/N] ", config.data.display());
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map_err(|err| err.to_string())?;
        if !matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            return Err("not confirmed: nothing was changed".into());
        }
    }
    let revoked = pill_hub::reset_devices::reset_devices(&config, &SystemClock)?;
    let names: Vec<&str> = revoked.iter().map(|device| device.name.as_str()).collect();
    println!(
        "{}",
        json!({
            "ok": true,
            "signed_out": names,
            "next": "start the hub again. The desktop app signs itself in when it is opened. For another screen: `pill-hub cmd device.pair_link '{}'`, open the link there, then `pill-hub read device.pairing_requests` and `pill-hub cmd device.approve_pairing '{\"request\":\"<its id>\"}'`",
        })
    );
    Ok(ExitCode::SUCCESS)
}

/// A review hub's reviewer pairing link (`PILL_HUB_REVIEW_MODE`), for its
/// owner on its machine: `<address>/#k=<hub key>&t=<token>`, the address the
/// workspace's connection names (`workspace.set_connection {custom}`) unless
/// `--url` gives one. The token is `PILL_HUB_REVIEW_TOKEN`'s, else the one
/// the hub keeps in its folder; it is printed here and nowhere else.
fn review_link(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let token = match std::env::var("PILL_HUB_REVIEW_TOKEN").ok().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()) {
        Some(token) => token,
        None => read_trimmed(&config.data.join(pill_hub::places::REVIEW_TOKEN_FILE)).map_err(|err| format!("{err}: is this a review hub (PILL_HUB_REVIEW_MODE=1) that has started?"))?,
    };
    let hub_key = pill_hub::places::hub_key_of(&read_trimmed(&config.local_key_path())?);
    let url = match args.option("url") {
        Some(given) => format!("{}/#k={hub_key}&t={token}", pill_hub::places::review_link_base(given)?),
        None => {
            let answer = call(&config.socket, &json!({ "do": "rows", "kind": "workspace", "as": caller(&config, args)? }))?;
            let connection: pill_proto::places::HubConnection = serde_json::from_value(answer["result"][0]["row"]["connection"].clone()).map_err(|err| format!("the workspace's connection is not read: {err}"))?;
            if connection.custom.is_none() {
                return Err("the workspace names no https address: set one (`pill-hub cmd workspace.set_connection '{\"custom\":\"https://…\"}'`) or give --url".into());
            }
            connection.pair_link(pill_proto::places::Via::Custom, &hub_key, &token).0
        }
    };
    println!("{}", json!({ "ok": true, "url": url, "hub_key": hub_key }));
    Ok(ExitCode::SUCCESS)
}

fn cmd(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let name = args.words.get(1).ok_or("which command? `pill-hub get commands` lists them")?;
    let mut request = json!({
        "do": "command",
        "as": caller(&config, args)?,
        "name": name,
        "args": json_word(args.words.get(2), "the command's arguments")?,
    });
    if let Some(id) = args.option("id") {
        request["id"] = json!(id);
    }
    if let Some(expect) = args.option("expect") {
        request["expect"] = serde_json::from_str(expect).map_err(|err| format!("--expect is not JSON: {err}"))?;
    }
    Ok(show(&call(&config.socket, &request)?))
}

/// `pill-hub board ...`: the agent board from a shell ([`board_cli`]).
fn board() -> Result<ExitCode, String> {
    let line = board_cli::Line::parse(std::env::args().skip(1))?;
    // The hub's folder and socket, and who speaks, read as `cmd` reads them.
    let mut globals = Vec::new();
    let mut given = std::env::args().skip(1);
    while let Some(word) = given.next() {
        if let Some(name) = word.strip_prefix("--").filter(|name| VALUED.contains(name)) {
            if let Some(value) = given.next() {
                globals.push(format!("--{name}"));
                globals.push(value);
            }
        }
    }
    let args = Args::parse(globals.into_iter())?;
    let config = config(&args)?;
    let env_token = std::env::var("PILL_THREAD_TOKEN").ok();
    let env_thread = std::env::var("PILL_THREAD").ok();
    let token = board_cli::thread_token(args.option("as-thread"), env_token.as_deref(), env_thread.as_deref(), args.option("as-thread-id").is_some())?;
    let caller = match token {
        Some(token) => json!({ "kind": "thread", "token": token }),
        None => caller(&config, &args)?,
    };
    let thread = args.option("as-thread-id").map(str::to_owned).or_else(|| std::env::var("PILL_THREAD").ok());
    board_cli::run(&config, caller, thread, &line)
}

/// Does one of the reads offered beside the commands (`pill_proto::reads`):
/// it changes nothing.
fn read(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let name = args.words.get(1).ok_or("which read? `pill-hub get reads` lists them")?;
    let request = json!({
        "do": "read",
        "as": caller(&config, args)?,
        "name": name,
        "args": json_word(args.words.get(2), "the read's arguments")?,
    });
    Ok(show(&call(&config.socket, &request)?))
}

/// The work registry, short: `threads index ['<args>']` reads
/// `threads.index`, `threads register '<args>'` sends `thread.register`.
fn threads(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let request = match args.words.get(1).map(String::as_str) {
        Some("index") => json!({
            "do": "read",
            "as": caller(&config, args)?,
            "name": "threads.index",
            "args": json_word(args.words.get(2), "the read's arguments")?,
        }),
        Some("register") => {
            let mut request = json!({
                "do": "command",
                "as": caller(&config, args)?,
                "name": "thread.register",
                "args": json_word(args.words.get(2), "the command's arguments")?,
            });
            if let Some(id) = args.option("id") {
                request["id"] = json!(id);
            }
            request
        }
        _ => return Err("threads what? `pill-hub threads index ['<json>']` or `pill-hub threads register '<json>'`".into()),
    };
    Ok(show(&call(&config.socket, &request)?))
}

fn get(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let what = args.words.get(1).ok_or(
        "get what? row, rows, thread, transcript, changes, events, queue, nodes, status, commands, secrets, requests, gateway, tools, devices, clients, reads",
    )?;
    let mut request = json_word(args.words.get(2), "the request")?;
    if !request.is_object() {
        return Err("the request is a JSON object".into());
    }
    request["do"] = json!(what);
    request["as"] = caller(&config, args)?;
    Ok(show(&call(&config.socket, &request)?))
}

/// `pill-hub refresh-connection`: the hub looks again at how screens reach
/// it, with no restart, and says how they do now.
fn refresh_connection(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let request = json!({ "do": "connection_refresh", "as": caller(&config, args)? });
    Ok(show(&call(&config.socket, &request)?))
}

/// Usage at API list prices: the dashboard's figures, as text or JSON.
fn usage(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let mut request = json!({ "do": "usage", "as": caller(&config, args)? });
    match args.words.get(1).map(String::as_str) {
        Some("rebuild") => request["rebuild"] = json!(true),
        // The demo workspace's turns (`client/app/demo`): its history, or a few live ones.
        Some("demo") => request["demo"] = match args.option("days") {
            Some(days) => json!({ "days": days.parse::<i64>().map_err(|_| format!("--days is a number of days, not {days:?}"))? }),
            None => json!({ "live": args.option("live").and_then(|n| n.parse::<u64>().ok()).unwrap_or(3) }),
        },
        Some(other) => return Err(format!("usage what? `pill-hub usage`, `pill-hub usage rebuild` or `pill-hub usage demo`, not {other:?}")),
        None => {
            request["range"] = json!(args.option("range").unwrap_or("30d"));
            if let Some(tz) = args.option("tz") {
                request["tz"] = json!(tz);
            }
            if let Some(group) = args.option("group-by") {
                request["group_by"] = json!(group);
            }
        }
    }
    let answer = call(&config.socket, &request)?;
    if args.switches.iter().any(|switch| switch == "json") || request["rebuild"] == json!(true) || !request["demo"].is_null() || answer["ok"] != json!(true) {
        return Ok(show(&answer));
    }
    print!("{}", usage_text(&answer["result"]));
    Ok(ExitCode::SUCCESS)
}

/// The dashboard in a few lines.
fn usage_text(view: &Value) -> String {
    let money = |v: &Value| format!("${:.2}", v.as_f64().unwrap_or(0.0));
    let count = |v: &Value| {
        let n = v.as_f64().unwrap_or(0.0);
        if n >= 1e9 {
            format!("{:.2}B", n / 1e9)
        } else if n >= 1e6 {
            format!("{:.1}M", n / 1e6)
        } else if n >= 1e3 {
            format!("{:.1}K", n / 1e3)
        } else {
            format!("{n}")
        }
    };
    let t = &view["totals"];
    let tokens: f64 = ["input", "output", "cacheRead", "cacheWriteShort", "cacheWriteLong"].iter().map(|k| t[*k].as_f64().unwrap_or(0.0)).sum();
    let mut out = format!(
        "{} at API list prices, {} ({})\n{} tokens, {} turns, {} saved by the cache\n",
        money(&t["usd"]),
        view["range"]["name"].as_str().unwrap_or(""),
        view["tz"].as_str().unwrap_or(""),
        count(&json!(tokens)),
        count(&t["events"]),
        money(&t["usdSaved"]),
    );
    let names: HashMap<u64, String> = view["dims"]["models"]
        .as_array()
        .map(|models| models.iter().filter_map(|m| Some((m[0].as_u64()?, m[2].as_str()?.to_owned()))).collect())
        .unwrap_or_default();
    for row in view["breakdown"]["model"].as_array().into_iter().flatten().take(8) {
        let id = row[0].as_u64().unwrap_or(0);
        let tokens: f64 = (2..=5).map(|i| row[i].as_f64().unwrap_or(0.0)).sum();
        let value = if row[7].as_u64().unwrap_or(0) > 0 && row[6].as_f64() == Some(0.0) { "unpriced".to_owned() } else { money(&row[6]) };
        out.push_str(&format!("  {:<24} {:>12} {:>10} tokens\n", names.get(&id).cloned().unwrap_or_default(), value, count(&json!(tokens))));
    }
    out.push_str(&format!("List prices as of {}\n", view["pricesAsOf"].as_str().unwrap_or("")));
    out
}

/// Keeps a secret under a name. The value comes on standard input, so it is
/// in no command line and no shell history.
fn secret(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let name = args.words.get(1).ok_or("which secret? give the name it is kept under")?;
    let mut request = json!({ "do": "secret", "as": caller(&config, args)?, "name": name });
    if args.switches.iter().any(|switch| switch == "drop") {
        request["drop"] = json!(true);
    } else {
        let mut value = String::new();
        std::io::stdin().read_line(&mut value).map_err(|err| err.to_string())?;
        let value = value.trim_end_matches(['\n', '\r']);
        if value.is_empty() {
            return Err("nothing came on standard input: the secret's value is read from there".into());
        }
        request["value"] = json!(value);
    }
    Ok(show(&call(&config.socket, &request)?))
}

/// `pill-hub vault-import <name> --kind card`: the owner's local import of
/// one typed secret into the vault (VC-1, for VC-5's Keychain move): its
/// payload read from standard input alone (never an argument, never
/// echoed), checked here, and sent to the hub as `secret.save` over its
/// local socket. What it prints is the hub's answer: the name, version and
/// safe metadata (a card's brand and last four), never the value.
/// `--replace` writes over one kept under the name as Settings does: of the
/// same kind, a login's notes and TOTP key and a card's billing details and
/// notes stay where the payload leaves them out (`SecretSave::replace`).
fn vault_import(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let name = args.words.get(1).ok_or("which name? `pill-hub vault-import <name> --kind card` (the secret is read from standard input)")?;
    let kind = args.option("kind").ok_or("--kind is missing: generic, api_key, password, totp, card or custom")?;
    let replace = args.switches.iter().any(|switch| switch == "replace");
    // Typed at a terminal, the payload would show on screen: it comes
    // through a pipe or a file alone.
    if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        return Err("pipe the secret in (`... | pill-hub vault-import <name> --kind card`) or redirect a file: it is never typed at a terminal, where it would show".into());
    }
    let caller = caller(&config, args)?;
    let request = pill_hub::vault::import_request(&caller, name, kind, args.option("label"), args.option("owner"), replace, std::io::stdin().lock())?;
    let mut stream = connect(&config.socket)?;
    stream.write_all(request.as_bytes()).and_then(|()| stream.write_all(b"\n")).map_err(|err| err.to_string())?;
    drop(request);
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).map_err(|err| err.to_string())?;
    let answer: Value = serde_json::from_str(&line).map_err(|_| "the hub's answer is not JSON".to_owned())?;
    Ok(show(&answer))
}

/// The cutover of a move, on the hub that is left: it is paused, its
/// folder copied to `<folder>` (or `--to`), and then it is demoted.
fn snapshot(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    if args.words.get(1).map(String::as_str) != Some("export") {
        return Err("snapshot what? `pill-hub snapshot export <folder>`".into());
    }
    let to = args.words.get(2).map(String::as_str).or(args.option("to")).ok_or("name the folder to copy the hub into: `pill-hub snapshot export <folder>`")?;
    let to = std::path::absolute(to).map_err(|err| err.to_string())?;
    let request = json!({ "do": "snapshot", "as": caller(&config, args)?, "to": to });
    Ok(show(&call(&config.socket, &request)?))
}

/// The new machine takes the snapshot of a hub that moves here.
fn move_in(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let from = args.words.get(1).ok_or("which snapshot? name its folder")?;
    let token = args.option("token").ok_or("--token is missing: the move's token (hm_...)")?;
    use pill_hub::mobility::Mode;
    let modes: Vec<Mode> = [("standalone", Mode::Standalone), ("with-node", Mode::WithNode), ("existing-node", Mode::ExistingNode)]
        .into_iter()
        .filter(|(flag, _)| args.switches.iter().any(|s| s == flag))
        .map(|(_, mode)| mode)
        .collect();
    let [mode] = modes[..] else {
        return Err("say how this machine runs, once: --standalone (the hub alone), --with-node (the hub and a new node) or --existing-node (the hub beside the node this machine runs already)".into());
    };
    let done = pill_hub::mobility::import(Path::new(from), &config.data, token, mode)?;
    let next = match mode {
        Mode::ExistingNode => format!(
            "pill-hub run; then start this machine's node again pointed at it (PILL_HUB=ws://$(cat {}/nodes.addr)): it keeps its own identity",
            config.data.display()
        ),
        _ => "pill-hub run".to_owned(),
    };
    println!("{}", json!({ "ok": true, "result": done, "next": next }));
    Ok(ExitCode::SUCCESS)
}

/// `pill-hub plugin test`: the conformance checks of a sandbox plugin.
/// `--live` runs only once they all pass, and asks first: it makes a
/// sandbox on the real account (`--yes` answers for a script).
fn plugin(args: &Args) -> Result<ExitCode, String> {
    if args.words.get(1).map(String::as_str) != Some("test") {
        return Err("plugin what? `pill-hub plugin test <path>`".into());
    }
    let path = args.words.get(2).ok_or("which plugin? name its program")?;
    let program = std::path::absolute(path).map_err(|err| err.to_string())?;
    let live = args.on("live");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|err| err.to_string())?;
    let (mut checks, env) = runtime.block_on(async {
        // Its secrets, as this shell has them: never printed, and looked
        // for in all it prints. `describe` is given none of them, here as
        // at work.
        let named = pill_hub::sandboxes::call(&program, &["describe"], &[], pill_hub::sandboxes::DESCRIBE_WITHIN)
            .await
            .ok()
            .and_then(|c| pill_hub::sandboxes::described(&c.out).ok())
            .map(|d| d.secrets)
            .unwrap_or_default();
        let env = pill_hub::sandboxes::plugin_test_env(&named, |n| std::env::var(n).ok().filter(|v| !v.is_empty()));
        (pill_hub::sandboxes::conformance(&program, &env).await, env)
    });
    let print = |checks: &[pill_hub::sandboxes::Check]| {
        for c in checks {
            println!("{} {}: {}", if c.ok { "pass" } else { "FAIL" }, c.name, c.said);
        }
    };
    print(&checks);
    // Conformed, but `--live` was declined or had no one to ask: still a
    // failure (what was asked for did not run), said as what it is.
    let mut live_not_run = false;
    if live {
        let conformed = checks.iter().all(|c| c.ok);
        let answer = if conformed && !args.on("yes") {
            use std::io::IsTerminal;
            if std::io::stdin().is_terminal() {
                eprint!("--live makes a sandbox on the real account (asked for a {} s life where it takes one), which may cost money. Go on? [y/N] ", pill_hub::sandboxes::LIVE_TTL_S);
                let _ = std::io::stderr().flush();
                let mut line = String::new();
                std::io::stdin().read_line(&mut line).map_err(|err| err.to_string())?;
                Some(line)
            } else {
                None
            }
        } else {
            None
        };
        let more = match live_go(conformed, args.on("yes"), answer.as_deref()) {
            Ok(()) => runtime.block_on(pill_hub::sandboxes::lifecycle(&program, &env)),
            Err(why) => {
                live_not_run = conformed;
                vec![pill_hub::sandboxes::Check { name: "live".into(), ok: false, said: why }]
            }
        };
        print(&more);
        checks.extend(more);
    }
    let ok = checks.iter().all(|c| c.ok);
    println!("{}", verdict(ok, live_not_run));
    Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// The last line `plugin test` prints. A plugin that passed every check
/// whose `--live` was not run (declined, or no terminal and no `--yes`)
/// conforms as far as it was checked, and says so; it still exits failing.
fn verdict(ok: bool, live_not_run: bool) -> &'static str {
    if ok {
        "conforms to the Pill Sandbox Plugin API 1"
    } else if live_not_run {
        "conforms; live lifecycle not run"
    } else {
        "does not conform"
    }
}

/// Whether `plugin test --live` goes on to make a sandbox on the real
/// account: only once every conformance check passed (a plugin that fails,
/// one that printed a secret above all, is never handed the account), and
/// only when asked: `--yes`, or `y` answered at a terminal (`answer`; None
/// when there is no terminal to ask at).
fn live_go(conformed: bool, yes: bool, answer: Option<&str>) -> Result<(), String> {
    if !conformed {
        return Err("not run: conformance failed above, so nothing was made on the account".into());
    }
    if yes {
        return Ok(());
    }
    match answer.map(|a| a.trim().to_ascii_lowercase()) {
        Some(a) if a == "y" || a == "yes" => Ok(()),
        Some(_) => Err("not run: not confirmed".into()),
        None => Err("not run: it may cost money, and there is no terminal to ask at: pass --yes".into()),
    }
}

/// Ends the gateway's process. A hub that stops leaves it running, so this
/// is how it is ended for good.
fn gateway_do(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    match args.words.get(1).map(String::as_str) {
        Some("stop") => {
            let was = gateway::stop_process(&config.data)?;
            println!("{}", json!({ "ok": true, "stopped": was }));
            Ok(ExitCode::SUCCESS)
        }
        _ => Err("gateway what? `pill-hub gateway stop` ends it; `pill-hub get gateway` shows it".into()),
    }
}

fn follow(args: &Args) -> Result<ExitCode, String> {
    let config = config(args)?;
    let rev: u64 = match args.words.get(1) {
        Some(rev) => rev.parse().map_err(|_| format!("{rev} is not a revision"))?,
        None => 0,
    };
    let request = json!({
        "do": "follow",
        "as": caller(&config, args)?,
        "rev": rev,
        "events": args.switches.iter().any(|switch| switch == "events"),
    });
    let mut stream = connect(&config.socket)?;
    writeln!(stream, "{request}").map_err(|err| err.to_string())?;
    let out = std::io::stdout();
    for line in BufReader::new(stream).lines() {
        let line = line.map_err(|err| err.to_string())?;
        let mut out = out.lock();
        if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
            break;
        }
    }
    Ok(ExitCode::SUCCESS)
}

const USAGE: &str = "\
pill-hub init --workspace <name> --owner <name> [--timezone <IANA|auto>]
                                     (its time zone: auto, this machine's, when left out)
pill-hub run
pill-hub pair <name>
pill-hub device <name> [--node <id>]
                                     (the first device; the rest are paired by a link: device.pair_link.
                                     --node: the machine it runs on)
pill-hub reset-devices [--yes]       (the hub stopped) signs out every paired device, when all are lost
pill-hub cmd <command> ['<args as JSON>'] [--id <id>] [--as-member <id> | --as-thread <token> | --as-outside <name>]
pill-hub read <read> ['<args as JSON>'] [--as-member <id> | --as-thread <token> | --as-outside <name>]
pill-hub board <verb> ...                       the agent board (`pill-hub board help`)
pill-hub threads index ['<args as JSON>']       the work registry (threads.index)
pill-hub threads register '<args as JSON>'      register a thread (thread.register)
pill-hub get <row|rows|thread|transcript|changes|events|queue|nodes|status|commands|secrets|requests|gateway|tools|devices|clients|reads> ['<JSON>']
pill-hub refresh-connection          looks again at how screens reach the hub (after `tailscale serve`, say)
pill-hub follow [<rev>] [--events]
pill-hub secret <name> [--drop]      (before the first device is paired; the value is read from standard input)
pill-hub vault-import <name> --kind <generic|api_key|password|totp|card|custom> [--label <label>] [--owner workspace|project:<id>] [--replace]
                                     (before the first device is paired; the typed secret is read from standard input, never shown)
pill-hub usage [--range 24h|7d|30d|90d|all] [--tz <IANA>] [--group-by model|provider|harness|role|project|thread|outcome] [--json]
pill-hub usage rebuild               build the usage rollups again from the events kept
pill-hub usage demo [--days N]       the demo workspace's usage (a hub run with PILL_HUB_USAGE_DEMO=1)
pill-hub gateway stop
pill-hub snapshot export <folder>            the cutover of a move: pauses this hub, copies it, then demotes it
pill-hub move-in <snapshot-folder> --token <hm_...> [--standalone | --with-node | --existing-node]
pill-hub plugin test <path to pill-sandbox-NAME> [--live [--yes]]   (its secrets as the environment has them)

The hub's folder: --data <folder> or PILL_HUB_DATA.

`get events`, `get rows` and `get changes` answer a page at a time: at most
`limit` of them (1000; 5000 at most), events and changes the oldest first.
Where `has_more` is true, ask again from where the page ended:
  events    {\"rev\": <next_rev>, \"after_seq\": <next_seq>}
  rows      {\"kind\": <kind>, \"after\": <next_after>}
  changes   {\"rev\": <the page's rev>}

With --as-thread, cmd and read are that thread's tool calls: only its tools
answer, and a blocking thread.ask_peer waits for the peer's answer.

`run` stops on SIGTERM or Ctrl-C, and drains for a restart on SIGHUP (exit
status 75): nodes and clients are told the hub is restarting, what it took in
is written (PILL_HUB_DRAIN_MS, 10000), and the gateway keeps running. A
drain that runs out of time gives this machine's node a SIGTERM and
PILL_HUB_DRAIN_GRACE_MS (2000) to exit before a SIGKILL.";

/// On Windows what stops the hub as SIGTERM does on Unix: the console's
/// `CTRL_BREAK_EVENT` (what `pill-watchdog` sends the hub's group to stop
/// it), and its close and shutdown events. Ctrl-C is the same as on Unix.
#[cfg(windows)]
struct Terminate {
    brk: tokio::signal::windows::CtrlBreak,
    close: tokio::signal::windows::CtrlClose,
    shutdown: tokio::signal::windows::CtrlShutdown,
}

#[cfg(windows)]
impl Terminate {
    fn install() -> Result<Terminate, String> {
        use tokio::signal::windows::{ctrl_break, ctrl_close, ctrl_shutdown};
        Ok(Terminate {
            brk: ctrl_break().map_err(|err| err.to_string())?,
            close: ctrl_close().map_err(|err| err.to_string())?,
            shutdown: ctrl_shutdown().map_err(|err| err.to_string())?,
        })
    }

    async fn recv(&mut self) -> Option<()> {
        tokio::select! {
            got = self.brk.recv() => got,
            got = self.close.recv() => got,
            got = self.shutdown.recv() => got,
        }
    }
}

/// Windows has no SIGHUP: no restart is ever asked by a signal.
#[cfg(windows)]
struct NoRestart;

#[cfg(windows)]
impl NoRestart {
    async fn recv(&mut self) -> Option<()> {
        std::future::pending().await
    }
}

/// The arenas glibc's `malloc` may make: eight a core by default.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const C_ARENAS: libc::c_int = 4;

/// Holds glibc's `malloc`, which the bundled SQLite allocates with, to
/// [`C_ARENAS`] arenas, unless `MALLOC_ARENA_MAX` says how many. Called
/// before a second thread is started: an arena once made is never let go.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn cap_c_arenas() {
    if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
        // SAFETY: mallopt only sets a limit of the allocator's own; no other
        // thread is running yet.
        unsafe { libc::mallopt(libc::M_ARENA_MAX, C_ARENAS) };
    }
}
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn cap_c_arenas() {}

/// Hands back to the system what glibc's `malloc` has free.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn trim_c_heap() {
    // SAFETY: malloc_trim only gives back free memory; it is safe to call
    // from any thread at any time.
    unsafe { libc::malloc_trim(0) };
}
#[cfg(all(target_os = "linux", not(target_env = "gnu")))]
fn trim_c_heap() {}

/// Hands back to the system what either allocator holds free: the C
/// library's (SQLite's), and of Rust's own what threads that ended left (the
/// blocking pool's come and go), which no thread looks at again by itself.
#[cfg(target_os = "linux")]
fn trim_heaps() {
    trim_c_heap();
    // SAFETY: mimalloc is this program's allocator, and its `mi_collect` may
    // be called from any thread at any time; it frees nothing still in use.
    unsafe { mi_collect(false) };
}

/// Has each of `runtime`'s workers give back what it holds free. What another
/// thread let go of waits for the worker that made it, which an idle one never
/// looks at, so each screen opened and closed left more of it behind; and no
/// thread can look for it in a worker's place ([`trim_heaps`]).
#[cfg(target_os = "linux")]
fn trim_workers(runtime: &tokio::runtime::Handle) {
    // SAFETY: mimalloc is this program's allocator, and its `mi_collect` may
    // be called from any thread at any time; it frees nothing still in use.
    on_each_worker(runtime, || unsafe { mi_collect(true) });
}

/// Runs `tidy` on each of `runtime`'s workers, those free to: each waits for
/// the others, [`WORKERS_MEET`] at the most, so none takes two turns.
#[cfg(any(target_os = "linux", test))]
fn on_each_worker(runtime: &tokio::runtime::Handle, tidy: impl Fn() + Clone + Send + 'static) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (workers, met) = (runtime.metrics().num_workers(), Arc::new(AtomicUsize::new(0)));
    for _ in 0..workers {
        let (met, tidy) = (met.clone(), tidy.clone());
        runtime.spawn(async move {
            met.fetch_add(1, Ordering::SeqCst);
            let since = std::time::Instant::now();
            while met.load(Ordering::SeqCst) < workers && since.elapsed() < WORKERS_MEET {
                std::thread::sleep(Duration::from_micros(200));
            }
            tidy();
        });
    }
}

/// The longest a worker is held for the others in [`on_each_worker`]: what a
/// call that comes to a quiet hub in that very moment may wait.
#[cfg(any(target_os = "linux", test))]
const WORKERS_MEET: Duration = Duration::from_millis(5);

/// Tells whether the hub is quiet, from the processor time it has used, so one
/// at work is never held up for its workers' tidying. Every quiet look counts,
/// not the first after work alone: a screen opened and closed is too little
/// work to tell from none.
#[cfg(any(target_os = "linux", test))]
#[derive(Default)]
struct Quiet {
    /// The processor time at the last look.
    used: Duration,
}

#[cfg(any(target_os = "linux", test))]
impl Quiet {
    /// Less of one processor's time than this, in hundredths, is quiet.
    const MOST_PERCENT: u32 = 3;

    /// A look `after` the last one, the process having used `used` in all.
    fn is(&mut self, used: Duration, after: Duration) -> bool {
        let since = used.saturating_sub(std::mem::replace(&mut self.used, used));
        since * 100 < after * Self::MOST_PERCENT
    }
}

/// The processor time this process has used.
#[cfg(target_os = "linux")]
fn processor_time() -> Duration {
    let mut at = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: it fills in the time it is given, ours.
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut at) };
    Duration::new(at.tv_sec.unsigned_abs(), at.tv_nsec.unsigned_abs() as u32)
}

/// Starts the thread that, every `trim_ms` (0: never), hands back to the
/// system the memory its allocators have free and still hold
/// ([`trim_heaps`]), what `runtime`'s workers hold too while the hub is
/// quiet ([`Quiet`], [`trim_workers`]), and every [`memory::EVERY`] says so
/// when the hub holds more than `PILL_HUB_RSS_WARN_MIB` (0: never).
#[cfg(target_os = "linux")]
fn housekeeping(trim_ms: u64, runtime: tokio::runtime::Handle) -> Result<(), String> {
    use std::time::Instant;
    let warn_mib = memory::warn_mib(std::env::var("PILL_HUB_RSS_WARN_MIB").ok().as_deref())?;
    let trim_every = (trim_ms > 0).then(|| Duration::from_millis(trim_ms));
    let watch_every = (warn_mib > 0).then_some(memory::EVERY);
    let Some(tick) = trim_every.into_iter().chain(watch_every).min() else { return Ok(()) };
    std::thread::spawn(move || {
        let mut high = memory::HighWater::new(warn_mib);
        let (mut trimmed, mut watched) = (Instant::now(), Instant::now());
        let mut quiet = Quiet::default();
        loop {
            std::thread::sleep(tick);
            if trim_every.is_some_and(|every| trimmed.elapsed() >= every) {
                if quiet.is(processor_time(), trimmed.elapsed()) {
                    trim_workers(&runtime);
                }
                trim_heaps();
                trimmed = Instant::now();
            }
            if watch_every.is_some_and(|every| watched.elapsed() >= every) {
                watched = Instant::now();
                memory::look(&mut high, watched);
            }
        }
    });
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn housekeeping(_trim_ms: u64, _runtime: tokio::runtime::Handle) -> Result<(), String> {
    Ok(())
}

/// What the hub holds in memory, said in its log while it is much.
#[cfg(target_os = "linux")]
mod memory {
    use std::io::BufRead;
    use std::time::{Duration, Instant};

    /// How often it is looked at.
    pub const EVERY: Duration = Duration::from_secs(60);

    /// What is much, unless `PILL_HUB_RSS_WARN_MIB` says.
    const WARN_MIB: u64 = 2048;

    /// How far past what was last said is said at once.
    const STEP_MIB: u64 = 512;

    /// How often it is said again while it stays much.
    const SAY_EVERY: Duration = Duration::from_secs(5 * 60);

    /// How far under the threshold it falls before it is no longer much, so
    /// that going back and forth over it is not said each time.
    const SLACK_MIB: u64 = 128;

    /// An anonymous mapping with this much in memory or swap is a big one.
    const BIG_KIB: u64 = 10 * 1024;

    /// `PILL_HUB_RSS_WARN_MIB` as `given`.
    pub fn warn_mib(given: Option<&str>) -> Result<u64, String> {
        match given.map(str::trim) {
            None | Some("") => Ok(WARN_MIB),
            Some(text) => text.parse().map_err(|_| format!("PILL_HUB_RSS_WARN_MIB is a number of MiB, 0 for never: `{text}` is not one")),
        }
    }

    /// `/proc/self/status`, what is said of it, in KiB.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Status {
        pub anon: u64,
        pub file: u64,
        pub swap: u64,
        pub vm_peak: u64,
        pub threads: u64,
    }

    impl Status {
        /// What the system does not say is 0.
        pub fn parse(text: &str) -> Status {
            let mut status = Status::default();
            for line in text.lines() {
                let Some((name, value)) = line.split_once(':') else { continue };
                let field = match name {
                    "RssAnon" => &mut status.anon,
                    "RssFile" => &mut status.file,
                    "VmSwap" => &mut status.swap,
                    "VmPeak" => &mut status.vm_peak,
                    "Threads" => &mut status.threads,
                    _ => continue,
                };
                *field = number(value);
            }
            status
        }

        /// The hub's own memory, in RAM or swapped out: what grows until the
        /// system is out of it.
        pub fn held_mib(&self) -> u64 {
            self.anon.saturating_add(self.swap) / 1024
        }
    }

    /// `  123 kB`: 123.
    fn number(value: &str) -> u64 {
        value.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0)
    }

    /// How many anonymous mappings in `/proc/self/smaps` hold [`BIG_KIB`] or
    /// more in memory or swap; address space only set aside is not counted.
    pub fn big_mappings(smaps: impl BufRead) -> std::io::Result<usize> {
        let (mut big, mut anonymous, mut held) = (0, false, 0);
        for line in smaps.split(b'\n') {
            let line = line?;
            let line = String::from_utf8_lossy(&line);
            let mut words = line.split_whitespace();
            match words.next() {
                Some("Anonymous:" | "Swap:") => held = u64::saturating_add(held, words.next().and_then(|n| n.parse().ok()).unwrap_or(0)),
                // A field of the mapping named last.
                Some(word) if word.ends_with(':') => {}
                // The next mapping: `<from>-<to> <perms> <offset> <dev>
                // <inode> [<name>]`, an anonymous one of inode 0.
                Some(_) => {
                    big += usize::from(anonymous && held >= BIG_KIB);
                    (anonymous, held) = (words.nth(3) == Some("0"), 0);
                }
                None => {}
            }
        }
        Ok(big + usize::from(anonymous && held >= BIG_KIB))
    }

    /// When what is held is said: at once when it is first much and each
    /// [`STEP_MIB`] past what was last said, else every [`SAY_EVERY`].
    pub struct HighWater {
        threshold: u64,
        /// The most said since it was last not much, and when it was said.
        said: Option<(u64, Instant)>,
    }

    impl HighWater {
        pub fn new(threshold: u64) -> HighWater {
            HighWater { threshold, said: None }
        }

        /// Whether `held` MiB, as of `now`, is to be said.
        pub fn is_said(&mut self, held: u64, now: Instant) -> bool {
            // A small threshold is given less slack, so it is ever got under.
            if held < self.threshold - SLACK_MIB.min(self.threshold / 2) {
                self.said = None;
            }
            if held < self.threshold {
                return false;
            }
            if let Some((high, at)) = self.said {
                if held < high.saturating_add(STEP_MIB) && now.saturating_duration_since(at) < SAY_EVERY {
                    return false;
                }
            }
            self.said = Some((self.said.map_or(held, |(high, _)| high.max(held)), now));
            true
        }
    }

    /// The line said of it.
    pub fn line(status: &Status, big: Option<usize>) -> String {
        let big = big.map_or("unread".to_owned(), |n| n.to_string());
        format!(
            "pill-hub: memory high: rss_anon_mib={} rss_file_mib={} swap_mib={} vm_peak_mib={} threads={} anon_ge10m={big}",
            status.anon / 1024,
            status.file / 1024,
            status.swap / 1024,
            status.vm_peak / 1024,
            status.threads
        )
    }

    /// Looks at what the hub holds, and says it when it is to be said. Its
    /// mappings, slow to read, are read only then.
    pub fn look(high: &mut HighWater, now: Instant) {
        let Ok(text) = std::fs::read_to_string("/proc/self/status") else { return };
        let status = Status::parse(&text);
        if high.is_said(status.held_mib(), now) {
            let big = std::fs::File::open("/proc/self/smaps").and_then(|file| big_mappings(std::io::BufReader::new(file))).ok();
            eprintln!("{}", line(&status, big));
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_threshold_is_a_number_of_mib_and_2048_unless_said() {
            assert_eq!(warn_mib(None), Ok(2048));
            assert_eq!(warn_mib(Some(" ")), Ok(2048));
            assert_eq!(warn_mib(Some("0")), Ok(0));
            assert_eq!(warn_mib(Some("512\n")), Ok(512));
            assert!(warn_mib(Some("2GiB")).unwrap_err().contains("`2GiB`"));
        }

        #[test]
        fn a_status_is_read_by_its_fields_and_said_in_one_line() {
            let text = "Name:\tpill-hub\nVmPeak:\t13002752 kB\nVmRSS:\t 2100000 kB\nRssAnon:\t 2048000 kB\nRssFile:\t   51200 kB\nRssShmem:\t       0 kB\nVmSwap:\t  102400 kB\nThreads:\t74\nSigQ:\t0/1\n";
            let status = Status::parse(text);
            assert_eq!(status, Status { anon: 2_048_000, file: 51_200, swap: 102_400, vm_peak: 13_002_752, threads: 74 });
            assert_eq!(status.held_mib(), 2_100);
            assert_eq!(line(&status, Some(3)), "pill-hub: memory high: rss_anon_mib=2000 rss_file_mib=50 swap_mib=100 vm_peak_mib=12698 threads=74 anon_ge10m=3");
            assert!(line(&status, None).ends_with("anon_ge10m=unread"));
            assert_eq!(Status::parse("RssAnon:\tmuch\nnothing\n"), Status::default());
        }

        #[test]
        fn only_anonymous_mappings_holding_ten_mib_are_big_ones() {
            let mapping = |head: &str, anonymous: u64, swap: u64| format!("{head}\nSize: 65536 kB\nRss: 99999 kB\nAnonymous: {anonymous} kB\nAnonHugePages: 99999 kB\nSwap: {swap} kB\nSwapPss: 99999 kB\nVmFlags: rd wr mr\n");
            let anon = "7f0000000000-7f0004000000 rw-p 00000000 00:00 0 ";
            let all = [
                mapping(anon, 10_240, 0),
                mapping(anon, 10_239, 0),
                mapping(anon, 6_000, 6_000),
                mapping("55d000000000-55d010000000 rw-p 00000000 00:00 0                          [heap]", 400_000, 0),
                mapping("7f1000000000-7f1010000000 rw-p 00000000 08:01 1234                       /usr/lib/a b.so", 50_000, 0),
                mapping("7f2000000000-7f2040000000 ---p 00000000 00:00 0 ", 0, 0),
                mapping(anon, 50_132, 0),
            ]
            .concat();
            assert_eq!(big_mappings(all.as_bytes()).unwrap(), 4);
            assert_eq!(big_mappings(&b""[..]).unwrap(), 0);
        }

        /// This process's own, as the system writes it.
        #[test]
        fn this_processs_own_status_and_mappings_are_read() {
            let block = std::hint::black_box(vec![1u8; 32 << 20]);
            let status = Status::parse(&std::fs::read_to_string("/proc/self/status").unwrap());
            assert!(status.held_mib() >= 32 && status.vm_peak > 0 && status.threads >= 1, "{status:?}");
            let smaps = std::fs::File::open("/proc/self/smaps").unwrap();
            assert!(big_mappings(std::io::BufReader::new(smaps)).unwrap() >= 1);
            assert_eq!(block[block.len() - 1], 1);
        }

        #[test]
        fn it_is_said_when_first_much_each_step_past_and_every_five_minutes() {
            let start = Instant::now();
            let at = |minutes: u64| start + Duration::from_secs(60 * minutes);
            let mut high = HighWater::new(2048);
            assert!(!high.is_said(2047, at(0)));
            assert!(high.is_said(2048, at(1)), "first much");
            assert!(!high.is_said(2559, at(2)), "under a step past it");
            assert!(high.is_said(2560, at(3)), "a step past");
            assert!(!high.is_said(3071, at(4)), "steps are from what was last said");
            assert!(!high.is_said(2100, at(7)));
            assert!(high.is_said(2100, at(8)), "still much five minutes on");
            assert!(!high.is_said(2700, at(9)), "less than the most said before");
            assert!(high.is_said(3072, at(10)), "a step past the most said");

            // A little under and back is the same stretch; well under ends it.
            assert!(!high.is_said(1920, at(11)));
            assert!(!high.is_said(2048, at(12)));
            assert!(!high.is_said(1919, at(13)));
            assert!(high.is_said(2048, at(14)), "much anew");
        }

        #[test]
        fn a_small_threshold_is_got_under_too() {
            let now = Instant::now();
            for threshold in [1, 100, 200] {
                let mut high = HighWater::new(threshold);
                assert!(high.is_said(threshold, now) && !high.is_said(threshold, now));
                assert!(!high.is_said(0, now));
                assert!(high.is_said(threshold, now), "{threshold}: much anew");
            }
        }
    }
}

fn main() -> ExitCode {
    cap_c_arenas();
    purge_at_once();
    pill_platform::startup::release_relocations();
    // Parakeet's resident worker, started by the hub itself where there is no
    // `pill-dictation-worker` beside it: handled before anything else,
    // opening no socket, record or folder of the hub's.
    if std::env::args().nth(1).as_deref() == Some(pill_hub::dictation_worker::SUBCOMMAND) {
        let args: Vec<String> = std::env::args().skip(2).collect();
        return pill_hub::dictation_worker::main(&args, pill_hub::dictation_worker::Libraries::Any);
    }
    if matches!(std::env::args().nth(1).as_deref(), Some("--version" | "-V")) {
        println!("pill-hub {}", pill_hub::config::VERSION);
        return ExitCode::SUCCESS;
    }
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("pill-hub: {err}");
            return ExitCode::from(2);
        }
    };
    let done = match args.words.first().map(String::as_str) {
        Some("init") => init(&args),
        Some("run") => run(&args),
        Some("pair") => pair(&args),
        Some("device") => device(&args),
        Some("reset-devices") => reset_devices(&args),
        Some("cmd") => cmd(&args),
        Some("board") => board(),
        Some("get") => get(&args),
        Some("read") => read(&args),
        Some("threads") => threads(&args),
        Some("refresh-connection") => refresh_connection(&args),
        Some("follow") => follow(&args),
        Some("secret") => secret(&args),
        Some("vault-import") => vault_import(&args),
        Some("usage") => usage(&args),
        Some("gateway") => gateway_do(&args),
        Some("snapshot") => snapshot(&args),
        Some("move-in") => move_in(&args),
        Some("plugin") => plugin(&args),
        Some("self-check") => self_check(&args),
        Some("review-link") => review_link(&args),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(code) => code,
        Err(err) => {
            eprintln!("pill-hub: {err}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{live_go, verdict, Args};

    /// The option [`super::purge_at_once`] sets is the purge delay: of
    /// mimalloc's options, it alone is 1000 until set.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_option_set_is_mimallocs_purge_delay() {
        extern "C" {
            fn mi_option_get(option: libc::c_int) -> libc::c_long;
        }
        // SAFETY: both only read or set a number of the allocator's own.
        let get = |option| unsafe { mi_option_get(option) };
        if std::env::var_os("MIMALLOC_PURGE_DELAY").is_none() {
            assert_eq!((0..47).filter(|option| get(*option) == 1000).collect::<Vec<_>>(), [super::PURGE_DELAY]);
            super::purge_at_once();
            assert_eq!(get(super::PURGE_DELAY), 0);
        }
    }

    /// What ended threads left is given back while others still allocate,
    /// and nothing in use is touched.
    #[cfg(target_os = "linux")]
    #[test]
    fn heaps_are_trimmed_under_threads_that_come_and_go() {
        let kept: Vec<Vec<u8>> = (0..64u8).map(|n| vec![n; 10_000]).collect();
        let left = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8u8).map(|n| scope.spawn(move || (0..200).map(|size| vec![n; size * 64]).collect::<Vec<_>>())).collect();
            for _ in 0..20 {
                super::trim_heaps();
            }
            threads.into_iter().map(|thread| thread.join().unwrap()).collect::<Vec<_>>()
        });
        super::trim_heaps();
        assert!(kept.iter().enumerate().all(|(n, bytes)| bytes.iter().all(|byte| usize::from(*byte) == n)));
        assert!(left.iter().enumerate().all(|(n, made)| made.iter().flatten().all(|byte| usize::from(*byte) == n)));
        drop(left);
        super::trim_heaps();
    }

    /// A hub at work is not quiet; one that only had a screen opened and
    /// closed is, at every look.
    #[test]
    fn a_hub_is_quiet_but_for_real_work() {
        let (mut quiet, every) = (super::Quiet::default(), Duration::from_secs(10));
        let mut used = Duration::ZERO;
        let looks = [4_000, 20, 20, 150, 20, 300, 299, 20_000, 20].map(|ms| {
            used += Duration::from_millis(ms);
            quiet.is(used, every)
        });
        assert_eq!(looks, [false, true, true, true, true, false, true, false, true]);
    }

    /// Every worker takes its turn, whichever of them are idle, and the
    /// runtime works on after.
    #[test]
    fn each_worker_takes_its_turn() {
        use std::collections::HashSet;
        use std::sync::{Arc, Mutex};
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).build().unwrap();
        let seen: Arc<Mutex<HashSet<std::thread::ThreadId>>> = Arc::default();
        let started = std::time::Instant::now();
        // A loaded machine may not run all four within one meeting.
        while seen.lock().unwrap().len() < 4 {
            assert!(started.elapsed() < Duration::from_secs(20), "only {} of 4", seen.lock().unwrap().len());
            let seen = seen.clone();
            super::on_each_worker(runtime.handle(), move || {
                seen.lock().unwrap().insert(std::thread::current().id());
            });
            std::thread::sleep(Duration::from_millis(50));
        }
        #[cfg(target_os = "linux")]
        super::trim_workers(runtime.handle());
        assert_eq!(runtime.block_on(async { tokio::spawn(async { 7 }).await.unwrap() }), 7);
    }

    /// Housekeeping starts with a trim, and with neither a trim nor a watch.
    #[cfg(target_os = "linux")]
    #[test]
    fn housekeeping_starts_with_and_without_a_trim() {
        let runtime = super::hub_runtime().unwrap();
        super::housekeeping(1, runtime.handle().clone()).unwrap();
        super::housekeeping(0, runtime.handle().clone()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    /// A SIGHUP and a hub-only swap leave this machine's node running; a
    /// swap that updates the node, and every stop, stop it.
    #[test]
    fn only_a_restart_or_a_hub_only_swap_leaves_the_node_running() {
        use pill_hub::DrainMode::{Restart, Stop};
        use pill_hub::fleet::SwapTarget;
        let swap = |hub_only| SwapTarget { version: "0.2.0".into(), hub_only };
        assert_eq!(super::drain_mode(true, None), Restart, "a SIGHUP");
        assert_eq!(super::drain_mode(true, Some(&swap(true))), Restart, "a swap of the hub alone");
        assert_eq!(super::drain_mode(true, Some(&swap(false))), Stop, "a swap that updates the node");
        assert_eq!(super::drain_mode(false, None), Stop, "a stop");
    }

    /// Touches 2.5 MiB of the stack it runs on, more than a default 2 MiB
    /// worker has.
    #[cfg(debug_assertions)]
    #[inline(never)]
    fn touch_deep_stack() -> u8 {
        let block = std::hint::black_box([0u8; 2_500_000]);
        block[block.len() - 1]
    }

    /// A debug hub's workers and blocking threads have more than 2 MiB of
    /// stack, whatever `RUST_MIN_STACK` says.
    #[cfg(debug_assertions)]
    #[test]
    fn debug_workers_have_more_than_two_mib_of_stack() {
        let runtime = super::hub_runtime().expect("the hub's runtime");
        let touched = runtime.block_on(async {
            let worker = tokio::spawn(async { touch_deep_stack() }).await.expect("the task ends");
            let blocking = tokio::task::spawn_blocking(touch_deep_stack).await.expect("the blocking task ends");
            [worker, blocking]
        });
        assert_eq!(touched, [0, 0]);
    }

    /// The hub's own variable bounds its output files, 64 MiB unless it
    /// says otherwise, and `0` turns that off.
    #[test]
    fn the_hubs_output_files_are_bounded_by_its_own_variable() {
        let var = super::STDIO_LOG_MAX_MB;
        assert_eq!(var, "PILL_HUB_STDIO_LOG_MAX_MB");
        let given = |value: &'static str| move |name: &str| (name == var).then(|| value.to_owned());
        assert_eq!(pill_stdio_log::limit_from(var, |_| None), Some(64 * 1024 * 1024));
        assert_eq!(pill_stdio_log::limit_from(var, given("16")), Some(16 * 1024 * 1024));
        assert_eq!(pill_stdio_log::limit_from(var, given("0")), None);
        assert_eq!(pill_stdio_log::limit_from(var, |name| (name == "PILL_NODE_STDIO_LOG_MAX_MB").then(|| "0".into())), Some(64 * 1024 * 1024), "the node's is the node's");
    }

    fn parse(line: &str) -> Args {
        Args::parse(line.split_whitespace().map(str::to_owned)).unwrap()
    }

    /// `--live` is a count after `usage demo` and a switch after `plugin
    /// test <path>`, wherever it stands, and never takes the path for its
    /// value.
    #[test]
    fn live_is_a_count_for_the_demo_and_a_switch_for_a_plugin_test() {
        let demo = parse("usage demo --live 5");
        assert_eq!(demo.words, ["usage", "demo"]);
        assert_eq!(demo.option("live"), Some("5"));
        let plugin = parse("plugin test ./pill-sandbox-boat --live");
        assert_eq!(plugin.words, ["plugin", "test", "./pill-sandbox-boat"]);
        assert!(plugin.on("live") && plugin.option("live").is_none());
        let before = parse("plugin test --live ./pill-sandbox-boat");
        assert_eq!(before.words, ["plugin", "test", "./pill-sandbox-boat"], "the path is not the switch's value");
        assert!(before.on("live"));
        let bare = parse("usage demo --live");
        assert!(bare.on("live") && bare.option("live").is_none(), "no count: the default");
        assert!(!parse("plugin test ./pill-sandbox-boat").on("live"));
        // A path that is a number is still the path, never the count.
        let numeric = parse("plugin test --live 42");
        assert_eq!(numeric.words, ["plugin", "test", "42"]);
        assert!(numeric.on("live") && numeric.option("live").is_none());
        // `--live=<n>` gives the count with the option itself.
        let given = parse("usage demo --live=7");
        assert_eq!(given.words, ["usage", "demo"]);
        assert_eq!(given.option("live"), Some("7"));
        assert!(given.on("live"));
        assert!(Args::parse(["usage", "demo", "--live=many"].into_iter().map(str::to_owned)).is_err());
        assert_eq!(parse("usage --range=7d").option("range"), Some("7d"));
        // Options that take a value still take the next word.
        assert_eq!(parse("usage --range 7d").option("range"), Some("7d"));
    }

    /// `--live` makes nothing on the account for a plugin that failed
    /// conformance (a secret printed by `describe` above all), and asks
    /// before it makes anything: `--yes`, or `y` at a terminal; with no
    /// terminal and no `--yes`, it is not run.
    #[test]
    fn live_runs_only_after_conformance_and_once_confirmed() {
        let yes = parse("plugin test ./pill-sandbox-boat --live --yes");
        assert_eq!(yes.words, ["plugin", "test", "./pill-sandbox-boat"]);
        assert!(yes.on("live") && yes.on("yes"));
        assert!(live_go(false, true, None).unwrap_err().contains("conformance failed"));
        assert!(live_go(false, false, Some("y")).unwrap_err().contains("conformance failed"));
        assert_eq!(live_go(true, true, None), Ok(()));
        assert_eq!(live_go(true, false, Some("y\n")), Ok(()));
        assert_eq!(live_go(true, false, Some(" YES \n")), Ok(()));
        assert!(live_go(true, false, Some("\n")).unwrap_err().contains("not confirmed"));
        assert!(live_go(true, false, Some("n\n")).unwrap_err().contains("not confirmed"));
        assert!(live_go(true, false, None).unwrap_err().contains("--yes"));
        // What it ends by saying: a conforming plugin whose `--live` was
        // not run is not called non-conforming.
        assert_eq!(verdict(true, false), "conforms to the Pill Sandbox Plugin API 1");
        assert_eq!(verdict(false, true), "conforms; live lifecycle not run");
        assert_eq!(verdict(false, false), "does not conform");
    }
}
