//! `pill-watchdog`: runs `pill-hub` from the folder it is in, holds the
//! clients' address across restarts and updates, and puts a release back
//! when it does not come up.
//!
//! ```text
//! pill-watchdog [--data <dir>] [--clients <host:port>] [--parent-pid <pid>] [--self-check] [-- [pill-hub] [run] <more args>]
//! ```
//!
//! After `--`, the hub's program may be named (`pill-hub`, or a path to it;
//! it must be the `pill-hub` of the folder the watchdog swaps) and `run`
//! given: both are what the watchdog runs anyway.
//!
//! The hub's folder comes from `--data` or `PILL_HUB_DATA`; the clients'
//! address from `--clients` or `PILL_HUB_CLIENTS` (`127.0.0.1:7420`).
//! `PILL_WATCHDOG_STALL_MS` and `PILL_WATCHDOG_PROBATION_MS` tune how long
//! a silent hub is given and how long a new one is watched.
//!
//! `PILL_WATCHDOG_MAX_CRASHES` (5) is how many crashes in a row, before the
//! hub was ever healthy, it takes to give up (exit 3); `0` never gives up.
//! A known good build is never given up on, whatever the count: the same
//! `pill-hub` file healthy in this run, or the version
//! `upgrade/healthy.json` names (or, when its self-check does not answer,
//! the very file it names). It is started again for as long as it takes,
//! the clients' address held all the while. A `pill-hub` put in place
//! between two starts, with or without a SIGHUP, is only known good on its
//! own account, never on the last build's.
//!
//! `PILL_WATCHDOG_MAX_BACKOFF_MS` is the longest wait between two starts of
//! a hub that keeps stopping (60000 ms; kept within 1000..=300000): the
//! wait doubles from 500 ms after the first stop up to it. A SIGHUP cuts it
//! short and starts the count again.
//!
//! `--parent-pid` names the process that started it (the desktop app):
//! when that process goes away, even killed, the watchdog stops the hub
//! and its gateway as it does on SIGTERM.
//!
//! `--self-check` reads the rest as ever, says in one line of JSON that it
//! could run with it and which hand-off it takes, and ends: nothing is
//! opened, held or started. The watchdog running asks a new `pill-watchdog`
//! a release put in its place so, before it runs it as its own process
//! (Unix; `PILL_WATCHDOG_SELF_CHECK_MS`, 10000, is how long it may take, and
//! `PILL_WATCHDOG_RECHECK_MS`, 60000, how often one is looked for). On
//! Windows, and under the desktop app, the new one runs from the next start.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut data = std::env::var("PILL_HUB_DATA").ok().map(PathBuf::from);
    let mut clients = std::env::var("PILL_HUB_CLIENTS").ok().filter(|c| !c.trim().is_empty());
    let mut hub_args = Vec::new();
    let mut parent = None;
    let mut self_check = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data" => data = args.next().map(PathBuf::from),
            "--clients" => clients = args.next(),
            "--parent-pid" => match args.next().and_then(|p| p.trim().parse::<i32>().ok()).filter(|p| *p > 1) {
                Some(pid) => parent = Some(pid),
                None => {
                    eprintln!("pill-watchdog: --parent-pid needs a process id");
                    return ExitCode::from(2);
                }
            },
            "--self-check" => self_check = true,
            "--" => hub_args.extend(args.by_ref()),
            "--help" | "-h" => {
                eprintln!("pill-watchdog [--data <dir>] [--clients <host:port>] [--parent-pid <pid>] [--self-check] [-- <pill-hub run args>]");
                eprintln!();
                eprintln!("  PILL_HUB_DATA, PILL_HUB_CLIENTS     --data, --clients");
                eprintln!("  PILL_WATCHDOG_STALL_MS              how long a silent hub is given (120000)");
                eprintln!("  PILL_WATCHDOG_PROBATION_MS          how long a new build is watched (20000); one that then");
                eprintln!("                                      fails /healthz is asked again for as long, at most");
                eprintln!("                                      10 s more, before it is rolled back");
                eprintln!("  PILL_WATCHDOG_MAX_CRASHES           crashes in a row before giving up (exit 3) on a build");
                eprintln!("                                      never seen healthy (5); 0 never gives up, and a known");
                eprintln!("                                      good build (healthy in this run, or upgrade/healthy.json)");
                eprintln!("                                      is never given up on");
                eprintln!("  PILL_WATCHDOG_MAX_BACKOFF_MS        the longest wait between starts (60000; 1000..=300000)");
                eprintln!("  PILL_WATCHDOG_SELF_CHECK_MS         how long a new pill-watchdog put in place may take to");
                eprintln!("                                      answer --self-check before it is run (10000)");
                eprintln!("  PILL_WATCHDOG_RECHECK_MS            how often one is looked for while the hub runs on (60000)");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("pill-watchdog: {other}: not an option");
                return ExitCode::from(2);
            }
        }
    }
    let Some(data) = data else {
        eprintln!("pill-watchdog: the hub's folder: --data or PILL_HUB_DATA");
        return ExitCode::from(2);
    };
    let mut options = pill_watchdog::Options::from_env(data, clients.unwrap_or_else(|| "127.0.0.1:7420".into()));
    // `-- pill-hub run …`, as the desktop app and service files write it.
    if hub_args.first().is_some_and(|a| names_the_hub(a)) {
        let named = PathBuf::from(hub_args.remove(0));
        if named.is_absolute() {
            if let Some(dir) = named.parent() {
                options.install = dir.to_path_buf();
            }
        }
    }
    if hub_args.first().is_some_and(|a| a == "run") {
        hub_args.remove(0);
    }
    options.hub_args = hub_args;
    options.parent = parent;
    if self_check {
        println!("{}", pill_watchdog::self_check_answer());
        return ExitCode::SUCCESS;
    }
    let watchdog = match pill_watchdog::Watchdog::bind(options) {
        Ok(watchdog) => watchdog,
        Err(err) => {
            eprintln!("pill-watchdog: {err}");
            return ExitCode::from(1);
        }
    };
    pill_watchdog::install_signals();
    if let Some(pid) = parent {
        pill_watchdog::watch_parent(pid);
    }
    eprintln!("pill-watchdog: holding {} for the hub", watchdog.address());
    let code = watchdog.run();
    // A Windows console closing waits for this before the process ends.
    pill_watchdog::mark_finished();
    ExitCode::from(code as u8)
}

/// Whether an argument names the hub's program: `pill-hub`, or a path
/// ending in it; on Windows `pill-hub.exe` too, either separator, any
/// letter case.
fn names_the_hub(arg: &str) -> bool {
    if arg == "pill-hub" || arg.ends_with("/pill-hub") {
        return true;
    }
    cfg!(windows) && {
        let lower = arg.to_ascii_lowercase();
        ["pill-hub", "pill-hub.exe"].iter().any(|name| lower == *name || lower.ends_with(&format!("/{name}")) || lower.ends_with(&format!("\\{name}")))
    }
}
