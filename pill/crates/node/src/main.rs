//! `pill-node`: one per machine or box.
//!
//! Our own program over the thread engine. It links the engine as a library
//! and drives it in process, dials out to a hub and keeps one connection.
//!
//! - `engine`: every call into the engine. Nothing else names it.
//! - `entries`: the engine's two streams merged into one numbered list.
//! - `store`: what is kept on disk until the hub acknowledges it.
//! - `threads`: one task for each live thread; state, quiet turns, context.
//! - `helpers`: threads an agent wants to start, waiting for the hub's leave.
//! - `link`: the connection to the hub.
//! - `drive`: doing what the hub's frames ask.
//! - `asks`: an answer names an option; one that fits none is refused.
//! - `stop`: ending what a stopped turn started.
//! - `tools`: the hub's commands, offered to a thread's harness as tools.
//! - `settings`: what is written for a harness before a run.
//! - `harness_tools`: the node's MCP servers and skills, where each harness
//!   reads them.
//! - `process`: the open-file limit, and processes a crash left behind.
//! - `sessions`: folders of past sessions, their index, and continuing one.
//! - `past`: reading one past session file.
//! - `watch`: noticing which files in a folder changed.
//! - `setup`: the harnesses on this machine, and installing one.
//!
//! The engine starts its own executable with the argument `mcp` beside every
//! agent, so the agent can use the engine's tools. This binary answers that.
//! It also answers `tools`: the node's own tool server, which an agent
//! harness starts and which carries the hub's tools to it. And `mcp-http`
//! (the address in `PILL_MCP_HTTP_URL`): a project's MCP server reached at
//! an address, given to a run as a command (`mcp_http`). And `uninstall`:
//! a clean uninstall of the node's folder, which first takes away what the
//! node placed outside it. And `sign-in muse`: Muse Code's own sign-in, in
//! its home inside the node's folder. And `sandbox-server`: the node inside a cloud
//! thread sandbox, which its hub dials instead (`sandbox_server`). And
//! `install-harness <harness>`: a shipped harness installed at its pinned,
//! digest-checked build (Antigravity's adapter where a sandbox server finds
//! it; every CLI harness into the harnesses folder, whose `bin` is first on
//! the node's `PATH`), for Settings' installs and a warm base saved with them.
//! And `gc [--dry-run] [--json] [--dir <path>]`: the retention sweep now,
//! asked of the running node through its `gc.sock` (or run with the node
//! stopped), and what the node's folder holds, by kind.

// The modules are the library's (`lib.rs`), so tests can drive them in
// process; this is the program around them.
use pill_node::{drive, engine, gateway_proxy, gateway_tunnel, helpers, lifeline, link, node, process, sandbox_server, sessions, settings, shims, stop_watchdog, store, threads, tools, update};

use std::collections::HashSet;
use std::sync::Arc;

use pill_proto::wire::Settings;

/// The shipped Linux node's allocator: static musl's own keeps the pages many
/// threads freed between what they still hold, and never looks at them again.
#[cfg(all(target_os = "linux", target_env = "musl"))]
mod heap {
    #[global_allocator]
    static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

    unsafe extern "C" {
        /// Sets an option of mimalloc's unless its environment variable did.
        fn mi_option_set_default(option: libc::c_int, value: libc::c_long);
    }

    /// mimalloc's `mi_option_purge_delay`, which its crate does not name: how
    /// long, in milliseconds, it holds freed pages before the system has them.
    const PURGE_DELAY: libc::c_int = 15;

    /// Has mimalloc give freed pages back at once, not a second later and only
    /// if something is allocated then, unless `MIMALLOC_PURGE_DELAY` says
    /// otherwise. Called before a second thread is started.
    pub fn purge_at_once() {
        // SAFETY: it only sets a number of the allocator's own; no other
        // thread is running yet to read it.
        unsafe { mi_option_set_default(PURGE_DELAY, 0) };
    }

    #[cfg(test)]
    mod tests {
        /// The option [`super::purge_at_once`] sets is the purge delay: of
        /// mimalloc's options, it alone is 1000 until set.
        #[test]
        fn the_option_set_is_mimallocs_purge_delay() {
            unsafe extern "C" {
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
    }
}

/// The launchd job a LaunchAgent runs `PillNode.app`'s node as: the label
/// `pill-deploy` gives it and looks for, unless `--launchd-label` names
/// another (`install.sh` makes no LaunchAgent). A LaunchServices start
/// cannot learn another one: it runs in LaunchServices' own job
/// (`application.dev.pill.node.<n>.<n>`), with none of the LaunchAgent's
/// variables, and nothing in the sealed app may name it. So its kickstart
/// is always of this label; a job by another label is not started by it
/// (said, never fatal), and is started again by its own `KeepAlive`, or by
/// `launchctl kickstart gui/<uid>/<label>`.
const NODE_JOB: &str = "dev.pill.node";

/// The launchd service a LaunchServices start asks to start: the user's
/// GUI domain's [`NODE_JOB`].
#[cfg(unix)]
fn node_job_target(uid: u32) -> String {
    format!("gui/{uid}/{NODE_JOB}")
}
/// How long the kickstart after a LaunchServices start may take.
#[cfg(unix)]
const KICK_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// A start by macOS LaunchServices rather than by a command. System
/// Settings starts `PillNode.app` that way on "Quit & Reopen" after a
/// Screen Recording grant: its program with no argument at all, in
/// LaunchServices' own job (`XPC_SERVICE_NAME` is
/// `application.dev.pill.node.<n>.<n>`), with none of the `PILL_*`
/// variables launchd's job has. Before OS X 10.9 the start said a Process
/// Serial Number instead, `-psn_<high>_<low>` (`-psn_0_123456`): still
/// taken, as an alias. `argv1` is the first argument, if any.
fn is_launch_services_relaunch(argv1: Option<&str>, xpc_service_name: Option<&str>) -> bool {
    let psn = argv1.and_then(|arg| arg.strip_prefix("-psn_")).is_some_and(|serial| serial.bytes().any(|b| b.is_ascii_digit()) && serial.bytes().all(|b| b.is_ascii_digit() || b == b'_'));
    psn || (argv1.is_none() && xpc_service_name.is_some_and(|name| name.starts_with("application.dev.pill.node.")))
}

/// Ask launchd to start the node's job if it is not running (`kickstart`,
/// never `-k`: a running node is left alone), bounded by [`KICK_WAIT`]. A
/// quit that ended the job cleanly leaves a `KeepAlive { SuccessfulExit =
/// false }` job stopped, and this brings it back. Best effort: said, never
/// fatal.
#[cfg(unix)]
fn kickstart_node_job() {
    // SAFETY: getuid has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    let target = node_job_target(uid);
    let child = std::process::Command::new("/bin/launchctl")
        .args(["kickstart", &target])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(err) => {
            eprintln!("pill-node: could not ask launchd to start {target}: {err}");
            return;
        }
    };
    let deadline = std::time::Instant::now() + KICK_WAIT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                eprintln!("pill-node: asked launchd to start {target} (if it was not running)");
                return;
            }
            Ok(Some(status)) => {
                eprintln!("pill-node: launchctl kickstart {target}: {status} (only the {NODE_JOB} job is started this way: a LaunchAgent with another label is started with launchctl kickstart gui/{uid}/<label>)");
                return;
            }
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(50)),
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                eprintln!("pill-node: launchctl kickstart {target} did not answer within {} s", KICK_WAIT.as_secs());
                return;
            }
        }
    }
}

fn main() -> anyhow::Result<()> {
    #[cfg(all(target_os = "linux", target_env = "musl"))]
    heap::purge_at_once();
    pill_platform::startup::release_relocations();
    // Before anything is started: what this node starts inherits it.
    #[cfg(windows)]
    pill_node::process::no_load_error_boxes();
    // Started as a harness (`<data>\engine\vm-launch\claude.exe`): its run, in its
    // thread's Isolated VM when it has one.
    #[cfg(windows)]
    if let Some(code) = pill_node::vm::exec::launched() {
        std::process::exit(code);
    }
    // Whatever is started from here on, in a thread's folder most of all (a
    // harness, a terminal, git), has its libraries looked for in none of it.
    // SAFETY: first thing in `main`: no other thread exists yet.
    unsafe { pill_git_confine::clean_loader_vars() };
    // A coalition worker (`pill_node::coalition`): this signed binary, so the
    // agents it starts keep the node's privacy grants. First, before any
    // logging, store, runtime or other thread: the worker forks agents, and
    // runs single-threaded to do so safely.
    #[cfg(unix)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(pill_node::coalition::WORKER_ARG)) {
        // The file launchd points every worker's output at is kept bounded
        // at each worker's start: once, on this thread, nothing left
        // running ([`pill_node::stdio_log::rotate_once`]).
        let _ = pill_node::stdio_log::rotate_once();
        std::process::exit(pill_coalition::run_worker_from_args(std::env::args_os().skip(2)));
    }
    // Started by LaunchServices ("Quit & Reopen"): the node is launchd's to
    // start, with its arguments, variables and key. This start ends at once,
    // cleanly (0), before it reads a `PILL_*` variable or takes the data
    // folder's lock from the job launchd starts, once it has asked launchd
    // to start that job should the quit have stopped it for good.
    if cfg!(target_os = "macos") && is_launch_services_relaunch(std::env::args().nth(1).as_deref(), std::env::var("XPC_SERVICE_NAME").ok().as_deref()) {
        eprintln!("pill-node: started by LaunchServices (a relaunch from System Settings); launchd runs this node ({NODE_JOB}), so this start ends here");
        #[cfg(unix)]
        kickstart_node_job();
        return Ok(());
    }
    let mut joining: Option<String> = None;
    let mut sandbox: Option<sandbox_server::Options> = None;
    match std::env::args().nth(1).as_deref() {
        // What the engine runs its own executable for.
        Some("mcp") => return engine::tool_bridge(),
        // What a harness runs as the node's own tool server.
        Some("tools") => return tools::relay(),
        // What a run starts for a project's MCP server reached at an
        // address: stdio to it, over HTTP.
        Some(pill_node::mcp_http::ARG) => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            std::process::exit(pill_node::mcp_http::main(&args));
        }
        // What a run on Antigravity's `agy_acp_server` starts a project's
        // own MCP server through: its errors escaped, all else its own.
        Some(pill_node::mcp_escaped::ARG) => std::process::exit(pill_node::mcp_escaped::main(std::env::args_os().skip(2).collect())),
        Some("--noop-browser") => return Ok(()),
        // What computer use asks a fresh process of its own: how the OS
        // permissions stand now (macOS reads a process's Screen Recording
        // grant once, as it starts). Prints JSON and ends; never asks.
        Some(pill_node::cua::os_permissions::PROBE_ARG) => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            std::process::exit(pill_node::cua::os_permissions::print_facts(&args));
        }
        Some("--version" | "-V") => {
            println!("pill-node {} (engine {})", pill_node::update::version(), engine::version());
            return Ok(());
        }
        Some("uninstall") => return uninstall(),
        // `pill-node install-harness <harness> [--dir <path>] [--version
        // <v>]`: a shipped harness at its pinned, verified build, and
        // nothing else (no id, key or store): what Settings' install and the
        // hub's warm base run.
        Some("install-harness") => return sandbox_server::install_harness_cli(std::env::args().skip(2)),
        // `pill-node gc [--dry-run] [--json] [--dir <path>]`: the retention
        // sweep now, asked of the node running on the folder (its
        // `gc.sock`), or run here with the node stopped; then what the
        // folder holds, by kind (`pill_node::retention::gc_at`).
        Some("gc") => return pill_node::retention::gc_cli(std::env::args().skip(2)),
        // `pill-node sign-in muse [--status | --logout]`: Muse Code's own
        // sign-in, in its home inside the node's folder (never the person's
        // `~/.config/muse`). Runs beside a node running on the same folder.
        Some("sign-in") => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            if pill_node::signin::wants_help(&args) {
                println!("{}", pill_node::signin::CLI_USAGE);
                return Ok(());
            }
            let cli = pill_node::signin::cli_args(args)?;
            let data = pill_node::signin::cli_data()?;
            return tokio::runtime::Runtime::new()?.block_on(pill_node::signin::cli(cli, &data));
        }
        // What the line that packs a folder for a sandbox runs in `tar`'s
        // place (`pill_node::sandbox_pack`).
        #[cfg(unix)]
        Some(pill_node::sandbox_pack::ARG) => {
            let args: Vec<std::ffi::OsString> = std::env::args_os().skip(2).collect();
            std::process::exit(pill_node::sandbox_pack::main(&args));
        }
        // The old binary, beside a new one on trial after a self-update.
        #[cfg(unix)]
        Some("update-guard") => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            std::process::exit(update::guard_main(&args));
        }
        // `pill-node try-confined-win [--work <dir>] [--only N1,N2] [--lpac]
        // [--keep]`: the AppContainer negative-bypass matrix (N1-N16) on
        // this Windows machine, as a confined run is started (parity with
        // `pill-vm-krun try-confined`); `... child <vector> <context>` is
        // its own confined side. Exit 0: the offline tier held. Re-run
        // after every Windows feature update.
        #[cfg(windows)]
        Some("try-confined-win") => {
            let args: Vec<std::ffi::OsString> = std::env::args_os().skip(2).collect();
            std::process::exit(pill_platform::appcontainer::probe::main_with_prefix(&["try-confined-win"], &args));
        }
        // `pill-node setup-windows-confinement [--data <folder>]
        // [--pool-size 6] [--port <port>] [--status | --teardown]`: the
        // one-time administrator setup that lets integration calls from
        // other machines reach the hosts they name (W1), what of it is
        // there, or its undoing.
        #[cfg(windows)]
        Some("setup-windows-confinement") => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            std::process::exit(pill_node::integration_egress::w1::cli(&args));
        }
        // What an isolated thread's shell runs: one command in its VM.
        Some("vm-exec") => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            std::process::exit(pill_node::vm::exec::client(&args));
        }
        // `pill-node vm image install ...`: the guest image every VM boots;
        // `pill-node vm check`: one real VM booted and checked.
        Some("vm") => return vm_command(),
        // `pill-node join --join-stdin --hub <address>` (or `--join-file
        // <path>`, or the older `pill-node join <token>`): joins the hub
        // with a token, then runs as the node it joined as. The token is
        // held in the config only, never put in the environment, where
        // every process the node starts would inherit it.
        Some("join") => {
            let join = node::join_args(std::env::args().skip(2), node::read_join_stdin)?;
            if let Some(hub) = join.hub {
                // SAFETY: no other thread exists yet.
                unsafe { std::env::set_var("PILL_HUB", hub) };
            }
            joining = Some(join.token);
            if std::env::var_os("PILL_NODE_DATA").is_none()
                && let Some(home) = std::env::var_os("HOME")
            {
                // SAFETY: no other thread exists yet.
                unsafe { std::env::set_var("PILL_NODE_DATA", std::path::Path::new(&home).join(".pill").join("node")) };
            }
        }
        // `pill-node sandbox-server [--listen <address>] [--secret-file
        // <path>]`: the node in a cloud thread sandbox; its hub dials it.
        // The secret is read first and wiped from the environment at once.
        Some("sandbox-server") => {
            sandbox_server::BootTimes::begin();
            // SAFETY: first thing in `main`: no other thread exists yet.
            sandbox = Some(unsafe { sandbox_server::options_from_args(std::env::args().skip(2)) }?);
            // A Linux sandbox runs as root: managed Claude Code takes
            // `--dangerously-skip-permissions` there only with this set.
            if cfg!(target_os = "linux") && std::env::var_os("IS_SANDBOX").is_none() {
                // SAFETY: no other thread exists yet.
                unsafe { std::env::set_var("IS_SANDBOX", "1") };
            }
            if std::env::var_os("PILL_NODE_DATA").is_none()
                && let Some(home) = std::env::var_os("HOME")
            {
                // SAFETY: no other thread exists yet.
                unsafe { std::env::set_var("PILL_NODE_DATA", std::path::Path::new(&home).join(".pill").join("node")) };
            }
            // Nothing is dialled: the hub comes to the sandbox.
            if std::env::var_os("PILL_HUB").is_none() {
                // SAFETY: no other thread exists yet.
                unsafe { std::env::set_var("PILL_HUB", "sandbox-server") };
            }
        }
        // `pill-node run --exit-with-parent`: started by a hub that keeps
        // standard input's pipe open while it runs (`lifeline`).
        Some("run") if lifeline::asked(std::env::args().skip(2)) => {
            // SAFETY: no other thread exists yet, and the lifeline is taken
            // only after it.
            unsafe { pill_node::responsible::answer_for_itself() };
            lifeline::take().map_err(|err| anyhow::anyhow!("{}: standard input is not a lifeline: {err}", lifeline::FLAG))?
        }
        Some("run") | None => {}
        Some(other) => anyhow::bail!("unknown argument {other}: pill-node takes `run` (the default), `join --join-stdin`, `sandbox-server`, `install-harness <harness>`, `gc [--dry-run] [--json] [--dir <path>]`, `sign-in muse`, `mcp`, `tools`, `mcp-http` (address in `PILL_MCP_HTTP_URL`), `mcp-escaped <command> [args...]`, `vm image install`, `vm check`, `uninstall` or `--version`"),
    }

    // Read before anything else: the key, and a join token from the
    // environment (`PILL_NODE_JOIN`, as a service manager may pass it),
    // which are then taken out of it at once.
    // What a restart on a new binary needs again: the arguments, and the
    // variables that carry the key, before the key is taken out.
    // A sandbox server never restarts itself on a new binary.
    if sandbox.is_none() {
        update::remember_start();
    }
    let config = node::Config::from_env();
    // Everything that touches this process's environment or limits happens
    // here, before any other thread exists.
    node::forget_key();
    let mut config = config?;
    // The harnesses `install-harness` installs are looked for first, by the
    // node's own lookups and the engine's, through
    // `PILL_MANAGED_HARNESS_BIN`: never by changing `PATH`, which would no
    // longer read as a service's bare one (whose children get the login
    // shell's `PATH` first).
    {
        let bin = pill_node::harness_install::harnesses_dir(&config.data).join("bin");
        // SAFETY: still before any other thread exists.
        unsafe { std::env::set_var(pill_node::harness_install::MANAGED_HARNESS_BIN_VAR, bin) };
    }
    if joining.is_some() {
        config.join = joining;
    }
    std::fs::create_dir_all(&config.data)?;
    // The folder first. A node already running on it is left exactly as it
    // is, and whoever started this one is told by the exit code.
    let _held = match process::hold_folder(&config.data) {
        Ok(held) => held,
        Err(why) => {
            eprintln!("pill-node: {why}");
            std::process::exit(ALREADY_RUNNING);
        }
    };
    // A sandbox's hub dials it as soon as it is there: from here on its dial
    // waits for the rest of the start instead of being refused.
    if let Some(options) = sandbox.as_mut() {
        options.listen_early();
    }
    // An update the last run left: this start may be the new binary's
    // trial, or due to go back to the old one.
    let boot = if sandbox.is_some() { update::Boot::Normal } else { update::on_start(&config.data, update::version()) };
    let trial = match boot {
        update::Boot::Normal => None,
        update::Boot::Trial(pending) => Some(pending),
        #[cfg(unix)]
        update::Boot::Exec(plan) => {
            // Found while the folder is still held: asking launchd is
            // bounded, but no other start is to get the folder meanwhile.
            let strategy = update::restart_strategy();
            drop(_held);
            // A launchd job exits for launchd to start the old binary again
            // from its path, in a new process (`update::RestartStrategy`),
            // with a failure's code: no guard is left to ask launchd.
            if strategy.exits() && update::hand_to_supervisor(&config.data, &plan) {
                // No guard after a rollback: a failure's code.
                let code = update::supervisor_exit_code(&plan, false);
                eprintln!("pill-node: going back to {} after an update that did not take: exiting ({code}) for launchd to start it", plan.exe.display());
                std::process::exit(code);
            }
            eprintln!("pill-node: going back to {} after an update that did not take", plan.exe.display());
            let err = update::exec(&plan);
            anyhow::bail!("could not start {}: {err}", plan.exe.display());
        }
        #[cfg(not(unix))]
        update::Boot::Exec(_) => None,
    };
    let opening = std::time::Instant::now();
    let store = store::Store::open(&config.data.join("node.sqlite3"))?;
    boot_took(sandbox_server::BootStep::Store, opening);
    let settings: Settings = match store.meta("settings")? {
        Some(text) => serde_json::from_str(&text).unwrap_or_default(),
        None => Settings::default(),
    };
    // The node's own process keeps the person's variables as they are: a
    // harness is told its home only in what it runs with (a run's
    // variables, its sign-in's), never through the node's own.
    let paths = config.paths();

    let mark = node::mark(&config);
    process::mark_self(&mark);
    let files = process::raise_open_files();
    let engine_dir = config.data.join("engine");
    engine::prepare_process(&engine_dir, settings.idle_ms);
    engine::init_logging();
    // The file launchd (or the hub) points this process's output at is
    // kept bounded as the engine's own log is: `.old`, `.old.2`.
    pill_node::stdio_log::keep_bounded();
    // How a restart on another binary goes, found once, now: asking launchd
    // never waits on a runtime's thread or after the folder is let go.
    if sandbox.is_none() {
        update::restart_strategy();
    }
    tracing::info!(data = %config.data.display(), open_files_before = files.0, open_files = files.1, "node starting");
    // A sandbox server: harness adapters its provider's image holds already
    // are found where the engine looks, before the engine starts.
    if sandbox.is_some()
        && let Some(system) = sandbox_server::system_adapters_from_env()
    {
        let linked = sandbox_server::link_system_adapters(&system, &sandbox_server::adapters_dir(&config.data));
        if !linked.is_empty() {
            tracing::info!(system = %system.display(), adapters = ?linked, "harness adapters from the sandbox's image are used");
        }
    }
    // And the managed CLI harnesses its image holds, pinned and verified.
    if sandbox.is_some() {
        let system = pill_node::harness_install::system_harnesses_dir();
        let linked = sandbox_server::link_system_harnesses(&system, &pill_node::harness_install::harnesses_dir(&config.data));
        if !linked.is_empty() {
            tracing::info!(system = %system.display(), harnesses = ?linked, "harnesses from the sandbox's image are used");
        }
    }
    for table in settings.harnesses.iter().filter(|table| table.home.is_some()) {
        if let Err(why) = settings::prepare_home(table, &paths) {
            tracing::warn!(harness = %table.harness, "its home could not be made: {why}");
        }
    }

    // Agent processes, and jobs cut short, an earlier run left with no
    // parent. Stopped before the engine starts, so nothing the engine starts
    // can be among them.
    let orphans = process::stop_orphans(&mark, Some(&engine_dir), Some(&config.data));
    // From here on this run's own jobs are recorded, for the next start.
    let _job_ledger = pill_node::jobs::attach_ledger(&config.data);
    if !orphans.is_empty() {
        let which: Vec<String> = orphans.iter().map(|orphan| format!("{} {}", orphan.pid, orphan.name)).collect();
        tracing::warn!(count = orphans.len(), processes = ?which, "stopped processes left by an earlier run");
    }

    // Windows: what confined integration runs a crash cut short left behind
    // (their AppContainer profiles, the grants made to them, their
    // ledgers), put right before any new one starts. Never stops the start.
    #[cfg(windows)]
    {
        // First, room for what of it may have to be moved away.
        pill_node::integration_egress::w0::retry_left_behind(&config.data);
        let (mut done, mut failed) = pill_node::integration_egress::w0::reconcile(&config.data);
        // And the proxied tier's pool's, whose profiles stay.
        let (pool_done, pool_failed) = pill_node::integration_egress::w1::reconcile(&config.data);
        done.extend(pool_done);
        failed.extend(pool_failed);
        if !done.is_empty() {
            tracing::info!(count = done.len(), profiles = ?done, "confined runs an earlier start left were put right");
        }
        if !failed.is_empty() {
            tracing::warn!(count = failed.len(), left = ?failed, "confined runs an earlier start left could not all be put right: tried again at the next start");
        }
    }

    // The coalition pool (macOS): after the orphans' sweep, which would take
    // its workers (they carry the mark) for an earlier run's, and after the
    // open-file limit is raised, which its workers and their agents get.
    let coalition = pill_node::coalition::start(&config.data, files.1, sandbox.is_some());
    // Thread scopes (Linux, a node systemd runs as a service): each thread's
    // run, and each job, in a scope of its own, so what it leaves running
    // outlives a restart of the node's unit, as it does on macOS. After the sweep too,
    // and never with the coalition pool, which is macOS's alone.
    let scopes = if coalition.is_active() { pill_node::systemd_scope::ScopesHandle::inactive() } else { pill_node::systemd_scope::start(&config.data, sandbox.is_some()) };

    // Shims an earlier run left (spawned without the mark, so the sweep
    // above never takes them): each is re-attached by what runs under its
    // id again.
    let live = shims::reattach_all(&config.data);
    if !live.is_empty() {
        let which: Vec<String> = live.iter().map(|found| format!("{} (pid {}, {})", found.id, found.status.pid, if found.status.running { "running" } else { "ended" })).collect();
        tracing::info!(count = live.len(), shims = ?which, "shims an earlier run left");
    }

    let data = config.data.clone();
    let shared = Arc::new(node::Shared::open(config, store, settings)?);
    lifeline::watch()?;
    let runtime = tokio::runtime::Runtime::new()?;
    // Never let go of: a stop asked again while this one is under way, up to
    // the process's last moment, finds them still there ([`StopSignals`]).
    let stop = Box::leak(Box::new({
        let _entered = runtime.enter();
        StopSignals::listen()
    }));
    let result = runtime.block_on(run(shared, engine_dir, orphans.len(), trial, sandbox, stop));
    // The engine has stopped: spawns go direct again, and the workers end
    // the agents they still have, before the node exits or restarts.
    stop_watchdog::stage("coalition");
    coalition.shutdown();
    scopes.shutdown();
    // From here this thread ends the process, unless the stop's watchdog
    // got there first (DUR-1): then it is the watchdog's to end, as a
    // restart or with a failure's code, and this thread never returns (and
    // exits clean) under it.
    if !stop_watchdog::claim_exit_for_main() {
        loop {
            std::thread::park();
        }
    }
    let Some(plan) = update::take_restart() else {
        // Blocking work the stop let go (an engine's flush or checkpoint
        // past its bound) never holds the exit beyond this.
        runtime.shutdown_timeout(std::time::Duration::from_secs(2));
        return result;
    };
    stop_watchdog::mark_restart_taken();
    // The node restarts on another binary, in this same process (or, a
    // launchd job on macOS, in the new process launchd starts once this one
    // exits): the runtime and the folder's hold go first, the shims are let
    // go without being stopped.
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
    shims::detach_all();
    drop(_held);
    #[cfg(unix)]
    {
        let guard_started = update::start_guard(&plan, std::process::id());
        if let update::RestartStrategy::ExitForSupervisor { label } = update::restart_strategy()
            && update::hand_to_supervisor(&data, &plan)
        {
            // 0 only after a swap whose guard started and knows the job's
            // label (it asks launchd when nothing starts); a failure's code
            // otherwise, which launchd takes for a start in every case.
            let code = update::supervisor_exit_code(&plan, guard_started);
            tracing::info!(exe = %plan.exe.display(), label = label.as_deref().unwrap_or(""), code, "exiting for launchd to start {} in a new process", plan.exe.display());
            std::process::exit(code);
        }
        tracing::info!(exe = %plan.exe.display(), "restarting on the new binary");
        let err = update::exec(&plan);
        let err = update::exec_failed(&data, &plan, &err);
        anyhow::bail!("could not start {} again: {err}", plan.exe.display());
    }
    #[cfg(not(unix))]
    {
        let _ = (plan, data);
        result
    }
}

/// A step of a sandbox server's start that began at `began` is done
/// ([`sandbox_server::BootTimes`]). Nothing on any other node.
fn boot_took(step: sandbox_server::BootStep, began: std::time::Instant) {
    if let Some(boot) = sandbox_server::BootTimes::of_this_start() {
        boot.took(step, began.elapsed());
    }
}

async fn run(shared: Arc<node::Shared>, engine_dir: std::path::PathBuf, orphans: usize, trial: Option<update::Pending>, sandbox: Option<sandbox_server::Options>, stop: &mut StopSignals) -> anyhow::Result<()> {
    // A sandbox server listens before anything starts (a port taken fails
    // the start), and its gateway tunnel is in place before the engine
    // brings back any run: no run is ever given the hub's gateway address.
    // It takes connections from there on, and holds its hub's until the node
    // is ready, at the end of the start.
    let (server, tunnel) = match sandbox {
        Some(options) => {
            let server = sandbox_server::Server::bind(options).await?;
            shared.mark_sandbox_server();
            let tunnel = gateway_tunnel::GatewayTunnel::start().await?;
            shared.set_gateway_override(Some(tunnel.base_url().to_owned()));
            // Where it listens in this run, for whoever may read the node's folder.
            shared.store.set_meta("gateway_tunnel_at", tunnel.base_url())?;
            sandbox_server::warm_hello(&shared);
            sandbox_server::no_update_checks(&engine_dir);
            (Some(server.start()), Some(tunnel))
        }
        None => {
            // A paired node: a hub gateway reached over plain `http://` off
            // loopback is given to runs as this loopback proxy instead
            // (`Shared::settings`). Listening costs nothing until then.
            match gateway_proxy::GatewayLoopbackProxy::start().await {
                Ok(proxy) => {
                    shared.store.set_meta("gateway_proxy_at", proxy.base_url())?;
                    shared.set_gateway_proxy(proxy);
                }
                Err(err) => tracing::warn!(error = %err, "the gateway loopback proxy did not start; runs are given the hub's address as it is"),
            }
            (None, None)
        }
    };
    // System jobs an earlier run of the node left (one killed mid-job): their
    // chats' journals go before the engine starts, so it brings none back.
    let leftover = pill_node::ask::leftover_chats(&shared.config.data);
    let options = engine::Options {
        data_dir: engine_dir,
        port: shared.config.engine_port,
        feed: shared.config.engine_feed.clone(),
        forget: leftover.clone(),
    };
    let past = sessions::Sessions::open(&shared.config.data)?;
    past.set_shapes(&shared.settings().harnesses);
    // Antigravity's loopback Cloud Code proxy. A sandbox's starts beside the
    // engine, which it needs nothing of; any other node's just before the
    // link, as the last of the start.
    let paths = shared.config.paths();
    let (engine, ccpa_proxy) = tokio::join!(
        async {
            let began = std::time::Instant::now();
            let engine = engine::Engine::start(options, shared.clone(), shared.clone()).await;
            boot_took(sandbox_server::BootStep::Engine, began);
            engine
        },
        async {
            server.as_ref()?;
            let began = std::time::Instant::now();
            let proxy = pill_node::antigravity_ccpa_proxy::start(&paths).await;
            boot_took(sandbox_server::BootStep::Proxy, began);
            Some(proxy)
        }
    );
    let engine = engine?;
    // ...then their chats (and any other chat working in a job's folder),
    // and their folders, before any new job starts.
    let mut gone = leftover;
    gone.extend(engine.chats_in(&shared.config.data.join(pill_node::ask::EPHEMERAL_DIR)));
    gone.sort();
    gone.dedup();
    for chat in &gone {
        if let Err(err) = engine.call(engine::CALL_CHANGE, serde_json::json!({ "op": "deleteChat", "chatId": chat })).await {
            tracing::debug!(%chat, error = %err, "an earlier system job's chat could not be taken out of the engine");
        }
    }
    if !gone.is_empty() {
        tracing::info!(chats = gone.len(), "what earlier system jobs left in the engine was removed");
    }
    let swept = pill_node::ask::sweep(&shared.config.data);
    if swept > 0 {
        tracing::info!(swept, "what earlier system jobs left was removed");
    }
    // Muse's clean config roots a look or sign-in never ended (the node
    // killed, a sign-in stopped with Ctrl-C), each a copy of a login. A
    // sandbox's are swept beside its start, which never waits on it.
    let paths_swept = pill_node::harness_tools::Paths::new(&shared.config.data);
    let sweep = move || {
        let clean = pill_node::signin::sweep_muse_clean_configs(&paths_swept);
        if clean > 0 {
            tracing::info!(clean, "Muse Code's stale clean config roots were removed");
        }
    };
    if server.is_some() {
        tokio::task::spawn_blocking(sweep);
    } else {
        sweep();
    }
    let node = Arc::new(node::Node::new(shared, engine, past));
    if let Some(tunnel) = tunnel {
        let _ = node.gateway_tunnel.set(tunnel);
    }
    helpers::run(&node);
    tools::run(&node);
    // Computer use: its events go to the node; it starts nothing until a
    // thread calls it.
    node.shared.cua.set_host(pill_node::cua::host::NodeHost::new(&node));
    node.shared.cua.start_with(node.shared.settings().computer_use());
    node.shared.cua.run();
    // A sandbox runs no VM of its own (it is the isolation), reads no past
    // sessions of the machine it runs on, lists no harness's models and syncs
    // no password manager.
    if server.is_none() {
        // The Isolated VM: what this machine has, the exec socket, the reaper,
        // and what it says to the hub as it changes. Nothing boots here. Its
        // guest image is fetched from the node's release channel by itself
        // when it is on and the image is missing (`PILL_VM_AUTO_FETCH=0`: never).
        node.shared.vm.set_auto_fetch(pill_node::vm::AutoFetch::for_node());
        // The harnesses of the settings it kept: a new node has none yet.
        let kept: Vec<String> = node.shared.settings().harnesses.iter().map(|table| table.harness.clone()).collect();
        if !kept.is_empty() {
            node.shared.vm.offer(&kept).await;
        }
        let probe = node.shared.vm.probe().await;
        tracing::info!(available = probe.available, reason = probe.reason.as_deref().unwrap_or(""), driver = probe.driver.as_str(), "the Isolated VM");
        if let Err(err) = node.shared.vm.run() {
            tracing::warn!(error = %err, "the Isolated VM's exec socket did not start");
        }
        pill_node::vm::report_changes(&node);
        // What an earlier run's password manager CLIs left on disk.
        pill_vault_sync::providers::sweep_left_behind();
        sessions::run(&node);
        pill_node::harness_models::run(&node);
    }
    pill_node::run_usage::run(&node);
    // A harness update begun lets that harness's idle standbys go at once.
    pill_node::ask::watch_updates(&node);
    // Consults' warm sessions idle past their time are ended.
    pill_node::ask::reap_warm(&node);
    // Copies of the hub's files kept in bounds, and what a crash left of one.
    pill_node::staging::run_sweeps(node.shared.config.data.clone());
    // What threads leave on disk is kept bounded (`PILL_NODE_RETENTION_*`).
    pill_node::retention::run(&node);
    // A Mac's code and AI folders kept out of Spotlight, if its member set it.
    if server.is_none() {
        pill_node::spotlight::run(&node);
    }
    tracing::info!(node = %node.shared.node, engine = %engine::version(), orphans, "engine started");

    // The node's threads as the last run left them, read before anything of
    // the engine's is: each one's id, chat and parent alone, never its list
    // of tools (walking every list held the link back for seconds, #8660).
    let left = node.store().startup_threads()?;
    threads::watch_engine(&node);
    // Slots the last run left draining lost their processes with it (NH-3):
    // each says so in its thread, and the hub lets go of its lease.
    pill_node::handoff::recover_lost_drains(&node);
    // Threads whose background work the last stop cut say so.
    node::tell_interrupted_background(&node);
    // Threads that were being followed when the node last stopped: their
    // journals may hold events nobody has read. Read once, before the
    // followers started from it, and handed to `put_back` too, so reading it
    // never queues `put_back` on the walks' connection behind those
    // followers' row reads (#12333).
    let live = node.store().live_thread_ids()?;
    for thread in &live {
        threads::ensure(&node, thread);
    }
    let live: HashSet<_> = live.into_iter().collect();
    // The link comes up first, and never waits on what the engine lost
    // being put back: a thread's folder macOS holds behind its privacy
    // prompt (a disk under /Volumes) once kept the node off its hub. The
    // hub's orders wait for it instead ([`drive::put_back_settled`]), so
    // none is taken beside a frame it replays.
    let putting_back = drive::PutBack::begin();
    // The OS permissions the run before said were blocked: read back, and
    // their folders looked at again, so those readable now are resolved
    // and their asks taken back ([`pill_node::os_alerts`]).
    pill_node::os_alerts::run(&node);
    // Watched from a thread outside Tokio: a runtime every worker of which
    // is held, or a line to the hub wedged, is ended for the supervisor to
    // start clean ([`pill_node::watchdog`]).
    pill_node::watchdog::run(&node, server.is_none());
    // Antigravity's loopback Cloud Code proxy, before the hub's frames and
    // turns arrive: a run on a lease is given it, and the lease held from
    // before is handed to it again. One that does not start leaves leased
    // runs reading their token as they did before it, and nothing else.
    let started = match ccpa_proxy {
        Some(started) => started,
        None => pill_node::antigravity_ccpa_proxy::start(&paths).await,
    };
    let _ccpa_proxy = match started {
        Ok(guard) => {
            pill_node::grants::rehydrate_antigravity_proxy(&paths);
            Some(guard)
        }
        Err(err) => {
            tracing::warn!(error = %err, "Antigravity's Cloud Code proxy did not start; leased Antigravity runs reach Cloud Code themselves");
            None
        }
    };
    let link = match server {
        Some(server) => server.ready(node.clone()),
        None => tokio::spawn(link::run(node.clone())),
    };
    // Beside the rest of the start: the trial's watch, the store's tidy and
    // the stop below never wait on it either.
    {
        let node = node.clone();
        tokio::spawn(async move {
            if let Err(err) = drive::put_back(&node, left, live).await {
                tracing::warn!(error = %err, "could not put back everything the engine lost");
            }
            drop(putting_back);
        });
    }
    // The harnesses' own update checks are switched off beside it, never
    // behind it.
    {
        let node = node.clone();
        tokio::spawn(async move { node.stop_harness_update_checks().await });
    }
    // Past its trial (or never on one), this binary writes threads' rows
    // without their lists from the start; on trial, once the hub welcomes
    // it ([`update::on_welcome`]): a binary rolled back to reads rows alone.
    if update::contract_at_start(&node.shared.config.data, update::version(), trial.is_some()) {
        node.store().allow_contract();
    }
    // The node's file is tidied on a thread of its own, once the rows are
    // read and the link and the putting back of what the engine lost are
    // under way: none of them waits on it. On a busy node's file it rewrites a
    // gigabyte, a batch at a time, and leaves the store free at least as
    // long as it held it. Threads' rows are emptied of their lists last,
    // once that is allowed.
    let tidying = node.shared.clone();
    let tidy = move || {
        let store = &tidying.store;
        // First what lets the hello name the lists held, then the rest.
        match store.verify_catalogs() {
            Ok(found) => tracing::info!(found, "lists of tools held from before, read as kept"),
            Err(err) => tracing::warn!(error = %err, "lists of tools held from before were not read; none is named to the hub this run"),
        }
        // A sandbox server's file from before deleted content was zeroed is
        // rewritten once now, never at its first sleep, whose barrier the
        // hub waits on only a short while. Any other node's: never here.
        match store.vacuum_at_sandbox_start(tidying.is_sandbox_server()) {
            Ok(true) => tracing::info!("the sandbox's file from before was rewritten at its start"),
            Ok(false) => {}
            Err(err) => tracing::warn!(error = %err, "the sandbox's file from before was not rewritten at its start; its first sleep rewrites it"),
        }
        store.tidy();
        store.wait_contract();
        let started = std::time::Instant::now();
        let contracted = match store.contract_tools() {
            Ok(emptied) => {
                tracing::info!(emptied, ms = started.elapsed().as_millis() as u64, "threads' rows left without the lists they name");
                true
            }
            Err(err) => {
                tracing::warn!(error = %err, "threads' rows keep their lists; tried again at the next start");
                false
            }
        };
        // Then the pages all this freed are given back to the disk: a file
        // from before is changed over to that once, after its lists left
        // the rows (so it is rewritten at its smallest). The orders done
        // long ago are let go by the retention sweep, on its round
        // ([`pill_node::retention::sweep`]), which does this again too.
        // From here the retention sweep may change the file over too.
        if contracted {
            store.mark_tidy_done();
            match store.enable_incremental_vacuum() {
                Ok(true) => tracing::info!("the node's file was changed over to give back its freed pages"),
                Ok(false) => {}
                Err(err) => tracing::warn!(error = %err, "the node's file keeps its freed pages; tried again in a day"),
            }
        }
        match store.incremental_vacuum() {
            Ok(0) => {}
            Ok(pages) => tracing::info!(pages, "freed pages of the node's file given back"),
            Err(err) => tracing::warn!(error = %err, "freed pages of the node's file were not given back; tried again at the next sweep"),
        }
    };
    let thread = std::thread::Builder::new().name("store-tidy".into());
    if let Err(err) = thread.spawn(tidy) {
        tracing::warn!(error = %err, "the node's file is not tidied in this run");
    }
    if let Some(pending) = trial {
        tokio::spawn(update::watch_trial(node.clone(), pending));
    }
    // The stop is held to a deadline on a thread of its own from the moment
    // it is asked (`Node::close` arms it, as a restart for an update does,
    // with or without this runtime getting to the stop): at it, the process
    // ends however far the stop got, and its supervisor starts it again
    // (DUR-1, `stop_watchdog`).
    stop_watchdog::enable(node.shared.config.data.clone(), stop_watchdog::DEADLINE);
    tokio::select! {
        _ = stop.told() => tracing::info!("node stopping: told by a signal"),
        _ = node.stop_asked.notified() => tracing::info!("node stopping: told by the hub"),
        _ = lifeline::parted() => tracing::info!("node stopping: the process that started it is gone"),
    }
    // From here no new order of the hub's is taken: one that came now
    // would fail against an engine that is going, where one that was never
    // answered is sent again when the node is back. What the hub waits on
    // an answer for (an update, its cancel, a routine's run) is refused.
    // The hub's own answer to a tool's call that waits is no order: it is
    // still given to the call.
    if !node.closing.load(std::sync::atomic::Ordering::Acquire) {
        node.close("the node was stopped on its machine".to_owned());
    }
    stop_watchdog::arm(&node.stop_why());
    // A restart onto the binary an update swapped in closes the link early,
    // once its jobs are stopped (beside the routines and computer use) and
    // before the engine's stop: the hub sees the node gone at once and
    // sends nothing more into the stop (a retry, a cancel, a
    // routine's gate), where a link left open through a long stop took
    // every frame and answered none. What is queued for it (the update's
    // `swapping`, orders refused as the stop began) is given a moment to
    // go; the last pieces of the turns the stop cuts stay in the store, and
    // the new binary, back in seconds, sends them. Any other stop may never
    // come back: its link stays open, every frame answered or refused, until
    // the turns it cuts are said (below).
    //
    // Every job's whole group ends with the node: nothing it started runs
    // on. Each job the stop cuts fails for why the node stops, after the
    // output it printed up to the cut; on a restart, the link closes only
    // after, so that reaches the hub (an update's drain waited for the
    // jobs up to its bound: only one still running past it is cut here).
    // And every routine's watcher and script, their whole groups: a
    // script stuck in the kernel never holds the stop up. And the embedded
    // computer-use driver. None waits on another: together, each within
    // its bound, one stage for the watchdog, each named in the log.
    let stop_why = node.stop_why();
    let mut link = Some(link);
    let restart = update::restart_asked();
    stop_watchdog::stage(if restart { "jobs, link, routines, computer use, host probes" } else { "jobs, routines, computer use, host probes" });
    tokio::join!(
        async {
            stop_watchdog::within("jobs", JOBS_BOUND, pill_node::jobs::stop_all_because(&stop_why)).await;
            if restart {
                close_link(&node, &mut link, FLUSH, FLUSH_SETTLE, false, |node| node.link.stop_words_sent()).await;
            }
        },
        stop_watchdog::within("routines", ROUTINES_BOUND, node.routines.stop_all()),
        stop_watchdog::within("computer use", CUA_BOUND, node.shared.cua.shutdown()),
        // The browsers held for other machines, which outlive the calls that
        // opened them.
        stop_watchdog::within("browsers", CUA_BOUND, async {
            let _ = tokio::task::spawn_blocking(pill_node::integrations::end_held_browsers).await;
        }),
        // The harness commands that read versions, sessions and usage, each
        // with all it started: the runtime would only leave them behind.
        stop_watchdog::within("host probes", PROBES_BOUND, pill_node::host_probes::global().stop_all()),
    );
    // The background work the engine's stop cuts is kept, so each thread is
    // told what was cut, and why: agents (an update's drain waited for them
    // up to its bound) and commands left running (it never waits for those).
    let cut = node.keep_interrupted_background();
    if cut > 0 {
        tracing::warn!(threads = cut, why = %node.stop_why(), "node stopping: background work still running is cut; its threads are told");
    }
    // The engine keeps to its budget itself, stage by stage; the bound
    // around it only catches what its own bounds cannot.
    stop_watchdog::bounded("engine", ENGINE_BOUND, node.engine.shutdown_within(ENGINE_BUDGET)).await;
    // The last pieces of the turns the stop cut short reach the store, and
    // the hub if it is there: it then knows at once which turns were cut.
    // The link closes before the VMs sleep.
    close_link(&node, &mut link, LAST_WORDS, LAST_WORDS_SETTLE, true, |node| node.store().kept().unwrap_or(0) == 0 && node.link.stop_words_sent()).await;
    // Running VMs sleep: their state is kept for the next run.
    stop_watchdog::bounded("vms", VMS_BOUND, node.shared.vm.sleep_all()).await;
    stop_watchdog::stage("exit");
    Ok(())
}

/// Close the hub link, if still open: once `said` holds (what is queued
/// for the hub has gone) and every job's frame handed to the link is on
/// the line ([`pill_node::link::Link::jobs_flushed`]: the output and end of
/// the jobs the stop cut), or `within` has passed, or at once if the link
/// is down. A pause of `settle` first (counted in `within`) lets what the
/// stage before queued reach the link's queues. A stage of its own for the
/// watchdog when `own_stage`; else it is named in the stage it runs in.
async fn close_link(node: &Arc<node::Node>, link: &mut Option<tokio::task::JoinHandle<()>>, within: std::time::Duration, settle: std::time::Duration, own_stage: bool, said: impl Fn(&node::Node) -> bool) {
    let Some(open) = link.take() else { return };
    if own_stage {
        stop_watchdog::stage("link");
    }
    let said_by = tokio::time::Instant::now() + within;
    tokio::time::sleep(settle.min(within)).await;
    while node.link.connected() && !(said(node) && node.link.jobs_flushed()) && tokio::time::Instant::now() < said_by {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    open.abort();
}

/// How long a node that stops to restart on a new binary gives what is
/// queued for the hub (its `swapping`, the orders refused as the stop
/// began) before its link closes; the first [`FLUSH_SETTLE`] of it always.
const FLUSH: std::time::Duration = std::time::Duration::from_millis(1_500);
const FLUSH_SETTLE: std::time::Duration = std::time::Duration::from_millis(100);

/// How long any other stopping node gives the hub to take the last pieces
/// of the turns the stop cut; the first [`LAST_WORDS_SETTLE`] of it always,
/// for the engine's last pieces to be kept and queued.
const LAST_WORDS: std::time::Duration = std::time::Duration::from_secs(3);
const LAST_WORDS_SETTLE: std::time::Duration = std::time::Duration::from_millis(300);

/// The bounds of the stop's stages (DUR-1). Jobs, routines, computer use and
/// the host probes stop together (on a restart for an update, the link closes after the
/// jobs, beside the rest); the engine, then the VMs, after them. At most, a
/// restart for an update: max(3 + 1.5, 5, 3) + 13 + 7 = 25 s; any other
/// stop: 5 + 13 + 3 + 7 = 28 s; both within [`stop_watchdog::DEADLINE`].
const JOBS_BOUND: std::time::Duration = std::time::Duration::from_secs(3);
const ROUTINES_BOUND: std::time::Duration = std::time::Duration::from_secs(5);
const CUA_BOUND: std::time::Duration = std::time::Duration::from_secs(3);
/// A probe asked to end has [`pill_node::host_probes::STOP_GRACE`] (2 s),
/// then is killed and reaped.
const PROBES_BOUND: std::time::Duration = std::time::Duration::from_secs(3);
/// What the engine is given to stop in ([`engine::Engine::shutdown_within`]):
/// relaying chats' checkpoint, its stages, saving the docs, the store's
/// checkpoint. [`ENGINE_BOUND`] is the bound around it.
const ENGINE_BUDGET: std::time::Duration = std::time::Duration::from_secs(12);
const ENGINE_BOUND: std::time::Duration = std::time::Duration::from_secs(13);
/// The VMs sleep together: each guest's sync (5 s at most) and its save.
const VMS_BOUND: std::time::Duration = std::time::Duration::from_secs(7);

/// The exit code of a node that did not start because another node already
/// runs on its folder.
const ALREADY_RUNNING: i32 = 3;

const VM_USAGE: &str = "pill-node vm takes `image install <dir>`, `image install <file.tar.gz> --sha256 <sum>`, `image install --release [<version> [--allow-downgrade]] [--channel <c>] [--base-url <url>]` or `check [--image <dir>] [--data <dir>] [--memory-mb <n>] [--keep]`";

/// `pill-node vm image install ...` and `pill-node vm check ...`.
fn vm_command() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    match args.first().map(String::as_str) {
        Some("check") => {
            // Why a machine is refused is in the log alone, with what to do about it.
            pill_node::stderr_log::reasons("vm check");
            let options = pill_node::vm::check::Options {
                image: flag("--image").map(std::path::PathBuf::from),
                data: flag("--data").map(std::path::PathBuf::from),
                keep: args.iter().any(|a| a == "--keep"),
                switch: args.iter().any(|a| a == "--switch"),
                memory_mb: flag("--memory-mb").map(|m| m.parse()).transpose()?,
                network: match flag("--network").as_deref() {
                    None => None,
                    Some("on") => Some(pill_proto::vm::VmNetwork::default()),
                    Some("off") => Some(pill_proto::vm::VmNetwork::OFF),
                    Some("no-lan") => Some(pill_proto::vm::VmNetwork { on: true, lan: false, tailnet: false }),
                    Some(other) => anyhow::bail!("--network takes on, off or no-lan, not {other}"),
                },
            };
            let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            let report = rt.block_on(pill_node::vm::check::run(options))?;
            println!("{}", serde_json::to_string_pretty(&report)?);
            rt.shutdown_timeout(std::time::Duration::from_secs(1));
            if !report.problems.is_empty() {
                anyhow::bail!("the check ran, but the VM was not as it should be:\n  {}", report.problems.join("\n  "));
            }
            return Ok(());
        }
        Some("image") if args.get(1).map(String::as_str) == Some("install") => {}
        _ => anyhow::bail!(VM_USAGE),
    }
    let data = std::env::var_os("PILL_NODE_DATA").filter(|d| !d.is_empty()).map(std::path::PathBuf::from).ok_or_else(|| anyhow::anyhow!("PILL_NODE_DATA is not set: the node's folder"))?;
    let rest = &args[2..];
    let image = if rest.first().map(String::as_str) == Some("--release") {
        let version = rest.get(1).filter(|v| !v.starts_with("--")).map(String::as_str);
        // The node's own channel (`PILL_RELEASE_CHANNEL`) and release server
        // unless said: a Redpill node installs Redpill's image.
        let channel = flag("--channel").unwrap_or_else(pill_node::update::release_channel);
        let base = flag("--base-url").unwrap_or_else(pill_node::vm::fetch::base_url);
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
        // An older release than the image installed only when asked by name.
        let downgrade = version.is_some() && rest.iter().any(|a| a == "--allow-downgrade");
        rt.block_on(pill_node::vm::fetch::from_release(&data, &base, &channel, version, downgrade))
    } else {
        let Some(from) = rest.first() else { anyhow::bail!(VM_USAGE) };
        let from = std::path::Path::new(from);
        if from.is_dir() {
            pill_node::vm::image::install(&data, from)
        } else {
            let sum = flag("--sha256").ok_or_else(|| anyhow::anyhow!("a packed image installs with its sum: --sha256 <sum>"))?;
            pill_node::vm::fetch::install_file(&data, from, &sum)
        }
    }
    .map_err(|why| anyhow::anyhow!(why))?;
    println!("pill-node: guest image {} ({}) installed at {}", image.manifest.version, image.manifest.arch, image.dir.display());
    Ok(())
}

/// Remove the node's folder, cleanly: not while a node runs on it, and only
/// after the copies the node placed outside it are taken away. One that
/// cannot be is left where it is, kept out of its repository as before, and
/// said on stderr: it never keeps the node from being uninstalled.
fn uninstall() -> anyhow::Result<()> {
    pill_node::stderr_log::warnings("uninstall");
    let data = std::env::var_os("PILL_NODE_DATA").filter(|data| !data.is_empty()).map(std::path::PathBuf::from);
    let data = data.ok_or_else(|| anyhow::anyhow!("PILL_NODE_DATA is not set: the node's folder"))?;
    if !data.exists() {
        println!("pill-node: nothing to remove at {}", data.display());
        return Ok(());
    }
    let held = match process::hold_folder(&data) {
        Ok(held) => held,
        Err(why) => {
            eprintln!("pill-node: {why}");
            std::process::exit(ALREADY_RUNNING);
        }
    };
    // What Pill excluded from Spotlight goes back while it is still known
    // which folders those are: with any left, nothing more is removed.
    let given_back = pill_node::spotlight::undo(&data).map_err(|why| anyhow::anyhow!(why))?;
    if given_back > 0 {
        println!("pill-node: put {given_back} folders back into Spotlight");
    }
    let taken = sessions::unplace_all(&data)?;
    boot_out_coalition_workers(&data);
    drop(held);
    remove_folder(&data)?;
    println!("pill-node: took away {taken} placed copies of past sessions and removed {}", data.display());
    Ok(())
}

/// Boot out the launchd jobs of this folder's coalition workers that a node
/// which crashed or was killed left loaded (a node that stops cleanly boots
/// out its own). Best effort: a job left behind is said, never fatal.
#[cfg(target_os = "macos")]
fn boot_out_coalition_workers(data: &std::path::Path) {
    let prefix = pill_coalition::label_prefix_for(data);
    match pill_coalition::RealLaunchd::new().stop_all(&prefix) {
        Ok(labels) if !labels.is_empty() => println!("pill-node: booted out {} coalition worker jobs left loaded", labels.len()),
        Ok(_) => {}
        Err(why) => eprintln!("pill-node: could not list the coalition workers' launchd jobs ({prefix}*): {why}"),
    }
}

#[cfg(not(target_os = "macos"))]
fn boot_out_coalition_workers(_data: &std::path::Path) {}

/// Remove the node's folder whole: the read-only folders the node made in
/// it are given their write back first ([`settings::unseal_homes`]), as
/// nothing they hold could be removed else.
fn remove_folder(data: &std::path::Path) -> anyhow::Result<()> {
    settings::unseal_homes(data).map_err(anyhow::Error::msg)?;
    std::fs::remove_dir_all(data)?;
    Ok(())
}

/// What tells the node to stop from outside it: Ctrl-C, and SIGTERM on Unix.
///
/// On Windows what SIGTERM is there: the console's CTRL_BREAK_EVENT (what
/// the hub that started this node sends its process group), and its close
/// and shutdown events. There a listener only counts while it is held: with
/// none for an event, Windows ends the process there and then (0xC000013A).
/// So they are held from before the node's work starts until the process is
/// gone: a hub that asks again during a slow stop never cuts it short, as a
/// second SIGTERM does not on Unix. Each is its own: one that cannot be had
/// takes no other with it.
struct StopSignals {
    #[cfg(windows)]
    interrupt: Option<tokio::signal::windows::CtrlC>,
    #[cfg(windows)]
    brk: Option<tokio::signal::windows::CtrlBreak>,
    #[cfg(windows)]
    close: Option<tokio::signal::windows::CtrlClose>,
    #[cfg(windows)]
    shutdown: Option<tokio::signal::windows::CtrlShutdown>,
}

impl StopSignals {
    /// In a runtime's context. On Windows an event from here on is kept for
    /// [`StopSignals::told`]. On Unix nothing is listened for before that: a
    /// SIGTERM while the node still starts ends it at once, as it always has.
    fn listen() -> StopSignals {
        #[cfg(windows)]
        {
            use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close, ctrl_shutdown};
            fn held<T>(event: &str, listener: std::io::Result<T>) -> Option<T> {
                listener.inspect_err(|err| tracing::warn!(event, error = %err, "a console event cannot be listened for: it would end the node with no stop")).ok()
            }
            StopSignals { interrupt: held("Ctrl+C", ctrl_c()), brk: held("Ctrl+Break", ctrl_break()), close: held("close", ctrl_close()), shutdown: held("shutdown", ctrl_shutdown()) }
        }
        #[cfg(not(windows))]
        StopSignals {}
    }

    /// Resolves once the node is told to stop.
    async fn told(&mut self) {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            match signal(SignalKind::terminate()) {
                Ok(mut terminate) => {
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => {}
                        _ = terminate.recv() => {}
                    }
                }
                Err(_) => {
                    let _ = tokio::signal::ctrl_c().await;
                }
            }
        }
        #[cfg(windows)]
        {
            // One that could not be had never tells.
            macro_rules! event {
                ($listener:expr) => {
                    async {
                        match $listener.as_mut() {
                            Some(listener) => listener.recv().await,
                            None => std::future::pending().await,
                        }
                    }
                };
            }
            let StopSignals { interrupt, brk, close, shutdown } = self;
            tokio::select! {
                _ = event!(interrupt) => {}
                _ = event!(brk) => {}
                _ = event!(close) => {}
                _ = event!(shutdown) => {}
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The other side of
    /// [`the_signal_a_hub_stops_its_node_with_ends_the_wait_and_exits_0`],
    /// run by it alone: says when it waits for a stop, takes a while to stop
    /// once told, as a node with work does, and ends.
    #[tokio::test]
    #[ignore = "started by the test of the stop signal, as a process of its own"]
    async fn waits_until_told_to_stop() {
        let mut stop = StopSignals::listen();
        {
            let mut told = Box::pin(stop.told());
            assert!(futures::poll!(told.as_mut()).is_pending(), "nothing told it to stop yet");
            eprintln!("waiting to be told");
            told.await;
        }
        eprintln!("stopping");
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        eprintln!("stopped");
    }

    /// What a hub sends the node it started (SIGTERM; on Windows
    /// CTRL_BREAK_EVENT to the node's own process group) is a stop the node
    /// takes and ends well from, not the system ending it (on Windows
    /// 0xC000013A); and so it is when the hub sends it again while the node
    /// is still stopping. A process of its own is told, as this one runs
    /// others.
    #[test]
    fn the_signal_a_hub_stops_its_node_with_ends_the_wait_and_exits_0() {
        use std::io::BufRead as _;
        #[cfg(windows)]
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> i32;
            fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        }
        #[cfg(windows)]
        // SAFETY: one id is written at most, into the one there is room for.
        if unsafe { GetConsoleProcessList(&mut 0, 1) } == 0 {
            eprintln!("skipped: no console, so no console event can be sent");
            return;
        }
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "tests::waits_until_told_to_stop", "--ignored", "--nocapture"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0000_0200); // CREATE_NEW_PROCESS_GROUP
        let mut child = command.spawn().unwrap();
        let mut said = std::io::BufReader::new(child.stderr.take().unwrap()).lines();
        let mut hear = |word: &str| {
            let heard = said.by_ref().map_while(Result::ok).any(|line| line == word);
            assert!(heard, "it ended before it said `{word}`");
        };
        let pid = child.id();
        let tell = || {
            #[cfg(unix)]
            // SAFETY: a signal to the child started above, not yet waited for.
            assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGTERM) }, 0);
            #[cfg(windows)]
            // SAFETY: CTRL_BREAK_EVENT (1) to the group the child started above leads.
            assert_ne!(unsafe { GenerateConsoleCtrlEvent(1, pid) }, 0, "{}", std::io::Error::last_os_error());
        };
        hear("waiting to be told");
        tell();
        hear("stopping");
        tell();
        hear("stopped");
        let ended = child.wait().unwrap();
        assert_eq!(ended.code(), Some(0), "{ended:?}");
    }

    /// LaunchServices' Process Serial Number argument is a relaunch for
    /// launchd to own; every command and anything else is not.
    #[test]
    fn a_launch_services_relaunch_is_told_by_its_shape() {
        let ls = Some("application.dev.pill.node.123456.789012");
        // Today's: no argument, in LaunchServices' job for the app.
        assert!(is_launch_services_relaunch(None, ls));
        assert!(is_launch_services_relaunch(None, Some("application.dev.pill.node.1.2")));
        // With an argument it is a command, whoever started it.
        for arg in ["run", "--version", "-V", "cua-permissions", "update-guard", "join", "--unknown", ""] {
            assert!(!is_launch_services_relaunch(Some(arg), ls), "{arg:?}");
        }
        // launchd's own job, Terminal's `0`, another app's, or none.
        for xpc in [None, Some("dev.pill.node"), Some("0"), Some(""), Some("application.dev.pill.desktop.1.2"), Some("application.dev.pill.node"), Some("application.com.apple.Terminal.1.2")] {
            assert!(!is_launch_services_relaunch(None, xpc), "{xpc:?}");
        }
        // The Process Serial Number of older systems: an alias, whatever
        // XPC_SERVICE_NAME says.
        for arg in ["-psn_0_12345", "-psn_0_123456", "-psn_1_2"] {
            assert!(is_launch_services_relaunch(Some(arg), None), "{arg}");
            assert!(is_launch_services_relaunch(Some(arg), ls), "{arg}");
        }
        for arg in ["--psn_0_1", "-psn", "-psn_", "-psn_x", "-psn_0_1x", "-psn__"] {
            assert!(!is_launch_services_relaunch(Some(arg), None), "{arg:?}");
        }
    }

    /// A LaunchServices start kicks the default job, in the user's GUI
    /// domain: another `--launchd-label` cannot be learnt there.
    #[cfg(unix)]
    #[test]
    fn a_launch_services_relaunch_kicks_the_default_job() {
        assert_eq!(NODE_JOB, "dev.pill.node");
        assert_eq!(node_job_target(501), "gui/501/dev.pill.node");
    }

    /// A node whose Antigravity home holds files in its read-only default
    /// command folder (written there before it was read-only) is
    /// uninstalled whole.
    #[cfg(unix)]
    #[test]
    fn a_node_folder_with_files_in_a_read_only_folder_is_removed_whole() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-node-uninstall-{}", uuid::Uuid::new_v4()));
        let data = dir.join("node");
        let paths = pill_node::harness_tools::Paths::with_home(&data, dir.join("realhome"));
        let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/antigravity.json")).unwrap();
        let agy: pill_proto::wire::HarnessSettings = serde_json::from_str(&text).unwrap();
        let home = settings::prepare_home(&agy, &paths).unwrap();
        let sealed = home.join(".gemini/antigravity-cli/skills");
        std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::create_dir(sealed.join("repo")).unwrap();
        std::fs::write(sealed.join("repo/out.json"), "x").unwrap();
        settings::prepare_home(&agy, &paths).unwrap();
        assert_eq!(std::fs::metadata(&sealed).unwrap().permissions().mode() & 0o777, 0o500);
        let held = process::hold_folder(&data).unwrap();
        drop(held);
        remove_folder(&data).unwrap();
        assert!(!data.exists(), "{}", data.display());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
