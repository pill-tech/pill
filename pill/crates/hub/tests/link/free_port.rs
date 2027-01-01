//! The ports the hub's tests give a hub, node or engine to listen on: never
//! the system's own pick, never twice, and never from a range the system
//! hands out itself. And where the tests' scratch folders go.

use crate::common;

use common::ports::{claimed, free_in, free_in_by, probe, probe_timeout, MANY_PORTS, PROBE_TIMEOUT};
use common::{fixed_ports, free_port, ports_below, scratch_root};

/// A port a test gives is never one the system hands to `:0` binds and
/// outgoing connections, nor one given twice in a test process: either
/// could be taken before its process binds it.
#[test]
fn a_free_port_is_given_once_and_never_from_the_ephemeral_range() {
    let ports = fixed_ports();
    let given: Vec<u16> = (0..MANY_PORTS).map(|_| free_port()).collect();
    let mut once = given.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), given.len(), "a port was given twice: {given:?}");
    assert!(given.iter().all(|port| ports.contains(port)), "a port outside {ports:?}: {given:?}");
    // What the system picks for `:0` lies outside them.
    let picked = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert!(!ports.contains(&picked), "the system picked {picked}, inside {ports:?}");
}

/// A port another test process was given is passed over, though nothing
/// listens on it: that process has not bound it yet, or has let go of it to
/// bind it again. The other process is this test run again, holding the port
/// until its input ends.
#[test]
fn a_port_another_test_process_was_given_is_passed_over() {
    use std::io::{BufRead, BufReader, Read};
    use std::process::{Command, Stdio};
    use std::sync::atomic::AtomicU64;
    const HOLD: &str = "PILL_TEST_HOLD_PORT";
    if let Ok(port) = std::env::var(HOLD) {
        println!("claimed={}", claimed(port.parse().unwrap()));
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        return;
    }
    // Counted apart from the ports the other tests here are given.
    let (ports, from) = (fixed_ports(), u64::from(std::process::id()));
    let looked_from = AtomicU64::new(u64::from(ports.end - ports.start) / 2);
    let next = || free_in_by(ports.clone(), from, &looked_from, common::ports::has_ipv6_loopback(), probe);
    let (port, mut other) = (0..MANY_PORTS)
        .find_map(|_| {
            let port = next();
            let mut other = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "free_port::a_port_another_test_process_was_given_is_passed_over", "--nocapture"])
                .env(HOLD, port.to_string())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let said = BufReader::new(other.stdout.take().unwrap()).lines().map_while(Result::ok).find_map(|line| Some(line.split_once("claimed=")?.1.starts_with("true")));
            if said.expect("it says whether it has the port") {
                return Some((port, other));
            }
            // A test's beside this one.
            drop(other.stdin.take());
            other.wait().unwrap();
            None
        })
        .expect("the other process could claim no port");
    assert_eq!(probe(([127, 0, 0, 1], port).into()).unwrap_err().kind(), std::io::ErrorKind::ConnectionRefused, "the premise: nothing listens there");
    assert!(!claimed(port), "{port} is the other's");
    let at_it = AtomicU64::new(looked_from.load(std::sync::atomic::Ordering::Relaxed) - 1);
    assert_ne!(free_in(ports.clone(), from, &at_it), port, "given though it is another's");
    drop(other.stdin.take());
    other.wait().unwrap();
}

/// A closed loopback port is seen refused, not timed out, on this system:
/// a refusal is all that says a port is free.
#[test]
fn a_closed_loopback_port_is_refused_within_the_probes_timeout() {
    let port = free_port();
    let closed = probe(([127, 0, 0, 1], port).into()).expect_err("something listens on a port just seen free");
    assert_eq!(closed.kind(), std::io::ErrorKind::ConnectionRefused, "after at most {PROBE_TIMEOUT:?}: {closed}");
}

/// Where Windows can be told not to try a refused connection again, it is,
/// and the refusal comes well before the 2 s those tries take, on IPv4 and
/// IPv6 loopback alike. The quickest of three, for a loaded machine.
#[cfg(windows)]
#[test]
fn a_closed_loopback_port_is_refused_at_once_where_windows_can() {
    use common::ports::{has_ipv6_loopback, loopback, windows};
    use std::time::{Duration, Instant};
    if !windows::refuses_at_once() {
        return;
    }
    for at in loopback(free_port()).into_iter().filter(|at| at.is_ipv4() || has_ipv6_loopback()) {
        let domain = socket2::Domain::for_address(at);
        windows::no_second_try(&socket2::Socket::new(domain, socket2::Type::STREAM, None).unwrap()).expect("the tries could not be turned off");
        let refused_in = || {
            let began = Instant::now();
            let closed = probe(at).expect_err("something listens on a port just seen free");
            assert_eq!(closed.kind(), std::io::ErrorKind::ConnectionRefused, "{at}: {closed}");
            began.elapsed()
        };
        let quickest = (0..3).map(|_| refused_in()).min().unwrap();
        assert!(quickest < Duration::from_millis(500), "{at} was refused only after {quickest:?}");
    }
}

/// Left to itself, Windows says a loopback connection is refused only after
/// about 2 s: its timeout outlasts that twice over, so a look there finds
/// the first port free, where the 1 s other systems keep would take every
/// port for timed out and stop at a firewall that is not there.
#[test]
fn the_probes_timeout_outlasts_a_refusal_on_windows_and_stays_short_elsewhere() {
    use std::io::{Error, ErrorKind};
    use std::time::Duration;
    let refused_after = Duration::from_secs(2);
    let look = |timeout: Duration| {
        let given = std::sync::atomic::AtomicU64::new(0);
        free_in_by(16384..32768, 0, &given, true, |_| Err(Error::from(if refused_after < timeout { ErrorKind::ConnectionRefused } else { ErrorKind::TimedOut })))
    };
    assert_eq!(look(probe_timeout(true)), 16384);
    assert!(probe_timeout(true) >= refused_after * 2, "{:?} leaves a loaded machine no room", probe_timeout(true));
    assert_eq!(probe_timeout(false), Duration::from_secs(1));
    let stopped = std::panic::catch_unwind(|| look(probe_timeout(false))).expect_err("1 s was enough for a refusal after 2 s");
    let said = stopped.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(said.contains("timed out"), "stopped, but not by the timeouts: {said}");
    assert_eq!(PROBE_TIMEOUT, probe_timeout(cfg!(windows)));
}

/// The ports lie below the ephemeral range the system says, and below the
/// system's own default one when it says none it can be read for: Linux's
/// starts at 32768, so 49152 there would give ports inside it.
#[test]
fn the_ports_given_lie_below_the_ephemeral_range_said_or_the_systems_default() {
    assert_eq!(ports_below(Some("32768\t60999\n"), true), 16384..32768);
    assert_eq!(ports_below(Some("49152 65535"), true), 24576..49152);
    assert_eq!(ports_below(Some("4096 65535"), true), 2048..4096);
    assert_eq!(ports_below(None, true), 16384..32768);
    assert_eq!(ports_below(Some(""), true), 16384..32768);
    assert_eq!(ports_below(Some("not ports"), true), 16384..32768);
    assert_eq!(ports_below(None, false), 24576..49152);
}

/// An ephemeral range from the low ports leaves none below it to give:
/// said at once, not left to come back as a race far from its cause.
#[test]
#[should_panic(expected = "the system's ephemeral ports start at 1024, under 4096")]
fn an_ephemeral_range_from_the_low_ports_is_refused() {
    ports_below(Some("1024 65535"), true);
}

/// Scratch folders go where `PILL_TEST_SCRATCH_DIR` says (made if missing),
/// and to the system's temporary folder when it is unset, empty, or names
/// what cannot be a folder.
#[test]
fn scratch_goes_where_pill_test_scratch_dir_says_or_to_the_temporary_folder() {
    let base = std::env::temp_dir().join(format!("pill-hub-scratch-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let fallback = base.join("fallback");
    let given = base.join("in-memory").join("tests");
    assert_eq!(scratch_root(Some(given.clone().into_os_string()), fallback.clone()), given);
    assert!(given.is_dir(), "made when missing");
    assert_eq!(scratch_root(Some(given.clone().into_os_string()), fallback.clone()), given, "and again, there already");
    assert_eq!(scratch_root(None, fallback.clone()), fallback);
    assert_eq!(scratch_root(Some("".into()), fallback.clone()), fallback);
    let file = base.join("a-file");
    std::fs::write(&file, b"").unwrap();
    assert_eq!(scratch_root(Some(file.into_os_string()), fallback.clone()), fallback);
    std::fs::remove_dir_all(&base).unwrap();
}
