//! Runs of a stand-in `agent-browser` against a stand-in for Browser Use's
//! API on this machine.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, IntegrationRunOutput, OwnerStep, SecretString};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::{Clipboard, Runner};
use super::*;

const KEY: &str = "bu_test-key-0123456789";

/// What an approved secret lease lends a run, by variable (NI-W4).
type Leased = std::collections::BTreeMap<String, SecretString>;

fn live(id: &str) -> String {
    format!("https://live.browser-use.com/?wss=viewer-of-{id}")
}

/// A browser's address as its session's daemon says it, and as Browser Use
/// lists it.
fn daemons(id: &str) -> String {
    format!("wss://{id}-cdpsecret.cdp1.browser-use.com/")
}

fn listed_as(id: &str) -> String {
    format!("https://{id}-cdpsecret.cdp1.browser-use.com")
}

fn browser(id: &str) -> Value {
    json!({ "id": id, "status": "active", "liveUrl": live(id), "cdpUrl": listed_as(id), "agentSessionId": null, "secrets": [{ "alias": "a", "token": "t" }] })
}

fn with(mut browser: Value, field: &str, value: Value) -> Value {
    browser[field] = value;
    browser
}

fn page(items: &[Value]) -> Reply {
    Reply::Says(200, json!({ "items": items, "totalItems": items.len(), "pageNumber": 1, "pageSize": 100 }).to_string())
}

#[derive(Clone)]
enum Reply {
    Says(u16, String),
    /// A redirect to this address.
    Moved(String),
    /// Takes the request and never answers.
    Hangs,
}

/// Browser Use's API as told: each ask gets the next reply, and what was
/// asked is kept.
struct Mock {
    base: String,
    asked: Arc<Mutex<Vec<String>>>,
    _serving: crate::tasks::AbortOnDrop<()>,
}

impl Mock {
    async fn replying(replies: Vec<Reply>) -> Mock {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/api/v4", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let heard = asked.clone();
        let serving = tokio::spawn(async move {
            let mut replies = replies.into_iter();
            let mut held = Vec::new();
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut head = Vec::new();
                let mut buffer = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buffer).await {
                        Ok(n) if n > 0 => head.extend_from_slice(&buffer[..n]),
                        _ => break,
                    }
                }
                heard.lock().unwrap().push(String::from_utf8_lossy(&head).into_owned());
                let said = match replies.next().expect("no more asks than were told") {
                    Reply::Says(status, body) => format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()),
                    Reply::Moved(to) => format!("HTTP/1.1 302 X\r\nlocation: {to}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"),
                    Reply::Hangs => {
                        held.push(stream);
                        continue;
                    }
                };
                let _ = stream.write_all(said.as_bytes()).await;
            }
        });
        Mock { base, asked, _serving: crate::tasks::AbortOnDrop::new(serving) }
    }

    fn api(&self) -> Api<'_> {
        Api { base_url: &self.base, wait: Duration::from_secs(4) }
    }

    fn asks(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

struct World {
    dir: PathBuf,
    runner: Runner,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl World {
    /// Each command line its `agent-browser` was run with.
    fn runs(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("runs")).unwrap_or_default().lines().map(str::to_owned).collect()
    }
}

/// A machine whose `agent-browser` does `work` on any command but `get
/// cdp-url`, answered by `asked`; its profile keeps `secrets`.
fn world(work: &str, asked: &str, secrets: &str) -> World {
    let dir = std::env::temp_dir().join(format!("pill-bu-live-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = std::fs::canonicalize(dir).unwrap();
    let runner = Runner { data: dir.join("data"), path: "/usr/bin:/bin".into(), clipboard: Clipboard::Unavailable, mcp: None };
    let mode = |path: &Path, mode| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    std::fs::create_dir_all(runner.bin()).unwrap();
    let program = runner.bin().join("agent-browser");
    crate::test_files::write_executable(&program, format!("#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$*\" in\n*'get cdp-url') {asked} ;;\n*) {work} ;;\nesac\n", dir.join("runs").display()));
    let kept = runner.secrets_file("agent-browser", "default").unwrap();
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::write(&kept, secrets).unwrap();
    mode(&kept, 0o600);
    World { dir, runner }
}

const OPENS: &str = "echo opened; echo noted >&2";

/// One whose session drives the browser at `address`.
fn driving(address: &str) -> World {
    world(OPENS, &format!("echo '{address}'"), &keyed())
}

fn keyed() -> String {
    json!({ KEY_ENV: KEY }).to_string()
}

fn argv(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn spec() -> IntegrationRunSpec {
    IntegrationRunSpec {
        integration_id: "agent-browser".into(),
        profile: "default".into(),
        program: "agent-browser".into(),
        argv: argv("-p browser-use open https://example.com"),
        secret_envs: vec![KEY_ENV.into()],
        resolve_browser_use_live_view: true,
        ..IntegrationRunSpec::default()
    }
}

async fn ran_with(w: &World, api: Api<'_>, run: &IntegrationRunSpec, raw: bool) -> IntegrationRunOutput {
    match w.runner.exec_with(run, 20_000, 64 * 1024, None, raw, &Leased::new(), Default::default(), 0, api).await {
        IntegrationResult::Ran(out) => out,
        other => panic!("{other:?}"),
    }
}

fn said(out: &IntegrationRunOutput) -> Option<&str> {
    out.live_view_url.as_ref().map(LiveViewUrl::as_str)
}

/// What a run in `w` is given where Browser Use lists `reply`: its output
/// is the program's own either way, and neither address is anywhere in it.
async fn found_in(w: &World, reply: Reply) -> Option<String> {
    let mock = Mock::replying(vec![reply]).await;
    let out = ran_with(w, mock.api(), &spec(), false).await;
    assert_eq!((out.exit_code, out.stdout.as_str(), out.stderr.as_str()), (Some(0), "opened\n", "noted\n"));
    assert_eq!(mock.asks(), 1);
    let (shown, wire) = (format!("{out:?}"), serde_json::to_string(&out).unwrap());
    assert!(!shown.contains("viewer-of"), "{shown}");
    for text in [shown, wire] {
        assert!(!text.contains("cdpsecret") && !text.contains(KEY), "{text}");
    }
    said(&out).map(str::to_owned)
}

/// [`found_in`] for a session that drives `a`.
async fn found(items: &[Value]) -> Option<String> {
    found_in(&driving(&daemons("a")), page(items)).await
}

#[tokio::test]
async fn a_session_is_given_its_own_browsers_view_whatever_else_runs() {
    let (a, b, c) = (browser("a"), browser("b"), browser("c"));
    assert_eq!(found(std::slice::from_ref(&a)).await, Some(live("a")));
    // Another session's opened during the run, however many there are.
    assert_eq!(found(&[b.clone(), a.clone(), c.clone()]).await, Some(live("a")));
    // The only one running is another's: never given in its place.
    assert_eq!(found(std::slice::from_ref(&b)).await, None);
    assert_eq!(found(&[b, c]).await, None);
    assert_eq!(found(&[]).await, None);
}

/// A leased value (NI-W4) is the run's alone: the look-up after it, a run of
/// its own, is given none, and a lease never stands in for the profile's key.
#[tokio::test]
async fn a_leased_value_never_reaches_the_look_up() {
    const VALUE: &str = "leased-value-0123456789";
    let address = daemons("a");
    let w = world(&format!("[ \"$LEASED_TOKEN\" = {VALUE} ] && echo opened"), &format!("[ -z \"$LEASED_TOKEN\" ] && echo '{address}'"), &keyed());
    let holding = with(browser("a"), "liveUrl", json!(live(VALUE)));
    let mock = Mock::replying(vec![page(&[browser("a")]), page(std::slice::from_ref(&holding)), page(&[holding])]).await;
    let lent = |name: &str| Leased::from([(name.to_owned(), SecretString::new(VALUE))]);
    let IntegrationResult::Ran(out) = w.runner.exec_with(&spec(), 20_000, 64 * 1024, None, false, &lent("LEASED_TOKEN"), Default::default(), 0, mock.api()).await else { panic!() };
    assert_eq!((out.exit_code, out.stdout.as_str(), said(&out), mock.asks()), (Some(0), "opened\n", Some(live("a").as_str()), 1));
    let refused = w.runner.exec_with(&spec(), 20_000, 64 * 1024, None, false, &lent(KEY_ENV), Default::default(), 0, mock.api()).await;
    assert!(matches!(refused, IntegrationResult::Refused { .. }), "{refused:?}");
    assert_eq!(mock.asks(), 1, "nothing asked with it");
    let head = mock.asked.lock().unwrap()[0].clone();
    assert!(head.contains(KEY) && !head.contains(VALUE), "the profile's key alone: {head}");
    // A live view whose address holds it is withheld: given to a run lent
    // nothing, never to the one lent that very value.
    assert_eq!(said(&ran_with(&driving(&daemons("a")), mock.api(), &spec(), false).await), Some(live(VALUE).as_str()));
    let IntegrationResult::Ran(out) = w.runner.exec_with(&spec(), 20_000, 64 * 1024, None, false, &lent("LEASED_TOKEN"), Default::default(), 0, mock.api()).await else { panic!() };
    assert_eq!((out.exit_code, out.stdout.as_str(), said(&out), mock.asks()), (Some(0), "opened\n", None, 3));
    assert!(!mock.asked.lock().unwrap()[2].contains(VALUE));
}

#[tokio::test]
async fn a_run_whose_session_drives_no_browser_is_given_none() {
    // `read`, `--version`: its daemon has no browser to name.
    let mock = Mock::replying(Vec::new()).await;
    let addresses = format!("echo '{}'; echo '{}'", daemons("a"), daemons("b"));
    let long = format!("printf '{}%05000d' 1", daemons("a"));
    for asked in ["echo 'Browser not launched' >&2; exit 1", "echo", "echo not-an-address", "echo '{\"success\":true}'", addresses.as_str(), long.as_str()] {
        let w = world(OPENS, asked, &keyed());
        let out = ran_with(&w, mock.api(), &spec(), false).await;
        assert_eq!((out.exit_code, out.stdout.as_str(), said(&out), mock.asks()), (Some(0), "opened\n", None, 0), "{asked}");
    }
}

#[tokio::test]
async fn a_daemon_that_never_says_is_waited_on_so_long_alone() {
    let mock = Mock::replying(Vec::new()).await;
    let w = world(OPENS, "sleep 30", &keyed());
    let started = Instant::now();
    let out = ran_with(&w, mock.api(), &spec(), false).await;
    assert_eq!((out.exit_code, out.stdout.as_str(), said(&out), mock.asks()), (Some(0), "opened\n", None, 0));
    assert!(started.elapsed() < Duration::from_secs(15), "{:?}", started.elapsed());
}

/// Its profile removed while its daemon is asked, the program asking it is
/// ended and reaped before the removal goes on to the folder; while Browser
/// Use is asked, that is let go of at once. The run, over by then, is answered
/// with no view.
#[tokio::test]
async fn a_removal_waits_for_the_program_that_asks_the_daemon_alone() {
    let mock = Mock::replying(vec![Reply::Hangs]).await;
    let asks = "trap '' TERM; echo $$ > \"$0.new\"; mv \"$0.new\" \"$0.pid\"; while :; do sleep 0.05; done";
    let w = world(OPENS, asks, &keyed());
    let pid = w.runner.bin().join("agent-browser.pid");
    let removed = |w: &World| {
        let runner = w.runner.clone();
        async move {
            let started = Instant::now();
            let left = super::super::owner_step::end_removed(&runner, "agent-browser", "default").await;
            assert!(left == 0 && started.elapsed() < Duration::from_millis(2500), "{left} {:?}", started.elapsed());
        }
    };
    let run = spec();
    let (out, ()) = tokio::join!(ran_with(&w, mock.api(), &run, false), async {
        let pid: i32 = loop {
            if let Some(pid) = std::fs::read_to_string(&pid).ok().and_then(|pid| pid.trim().parse().ok()) {
                break pid;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        removed(&w).await;
        // SAFETY: signal 0 only asks whether the process is there.
        assert!(unsafe { libc::kill(pid, 0) } != 0, "not reaped as the removal goes on");
    });
    assert_eq!((out.exit_code, out.stdout.as_str(), said(&out), mock.asks()), (Some(0), "opened\n", None, 0));

    let w = driving(&daemons("a"));
    let (out, ()) = tokio::join!(ran_with(&w, mock.api(), &run, false), async {
        while mock.asks() == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        removed(&w).await;
    });
    assert_eq!((out.exit_code, out.stdout.as_str(), said(&out), mock.asks()), (Some(0), "opened\n", None, 1));
}

#[tokio::test]
async fn an_agents_a_stopped_or_a_twice_listed_browser_is_none() {
    let a = browser("a");
    assert_eq!(found(&[with(a.clone(), "agentSessionId", json!("3c90c3cc-0d44-4b50-8888-8dd25736052a"))]).await, None);
    assert_eq!(found(&[with(a.clone(), "status", json!("stopped"))]).await, None);
    assert_eq!(found(&[a.clone(), with(a.clone(), "liveUrl", json!(live("b")))]).await, None, "two of one address");
    let agents = with(with(a.clone(), "agentSessionId", json!("x")), "liveUrl", json!(live("b")));
    assert_eq!(found(&[a.clone(), agents]).await, None, "one of them an agent's");
    // Its own shows nothing yet: none, never another's.
    assert_eq!(found(&[with(a.clone(), "liveUrl", Value::Null), browser("b")]).await, None);
    assert_eq!(found(&[with(a.clone(), "cdpUrl", Value::Null), browser("b")]).await, None, "a restricted key's");
    let mut absent = a;
    absent.as_object_mut().unwrap().remove("agentSessionId");
    assert_eq!(found(&[absent]).await, Some(live("a")), "no field is no agent");
}

#[test]
fn addresses_match_exactly_or_by_a_host_of_one_browser() {
    let given = |daemon: &str, listed: &[&str]| {
        let listed = listed.iter().enumerate().map(|(at, cdp)| serde_json::from_value(with(browser(&at.to_string()), "cdpUrl", json!(cdp))).unwrap()).collect();
        pick(&CdpUrl::from(daemon.to_owned()), listed).map(|url| url.as_str().to_owned())
    };
    let first = Some(live("0"));
    // One address, however it is written.
    for same in ["wss://a.cdp1.browser-use.com", "WSS://A.cdp1.Browser-Use.com/", "https://a.cdp1.browser-use.com/", "wss://a.cdp1.browser-use.com:443"] {
        assert_eq!(given("wss://a.cdp1.browser-use.com/", &[same]), first, "{same}");
    }
    assert_eq!(given("wss://connect.browser-use.com/?id=1", &["wss://connect.browser-use.com/?id=1", "wss://connect.browser-use.com/?id=2"]), first, "a shared door, the very same address");
    // The very same address comes before the same host.
    assert_eq!(given("wss://a.cdp1.browser-use.com/devtools/browser/x", &["wss://a.cdp1.browser-use.com/devtools/browser/x", "https://a.cdp1.browser-use.com"]), first);
    // The daemon found its path, or the list adds a token: the host alone.
    assert_eq!(given("wss://a.cdp1.browser-use.com/devtools/browser/x", &["https://a.cdp1.browser-use.com"]), first);
    assert_eq!(given("wss://a.cdp1.browser-use.com/?x=1", &["wss://a.cdp1.browser-use.com/?x=1&token=t"]), first);
    for (daemon, listed) in [
        // Said to be another: a query's value, a path, a port.
        ("wss://a.cdp1.browser-use.com/?token=1", "wss://a.cdp1.browser-use.com/?token=2"),
        ("wss://a.cdp1.browser-use.com/devtools/browser/x", "wss://a.cdp1.browser-use.com/devtools/browser/y"),
        ("wss://a.cdp1.browser-use.com:9222/x", "wss://a.cdp1.browser-use.com"),
        // A door many share, or no host of Browser Use's.
        ("wss://connect.browser-use.com/a", "wss://connect.browser-use.com/"),
        ("wss://cdp.browser-use.com/a", "wss://cdp.browser-use.com"),
        ("wss://connect.eu.browser-use.com/a", "wss://connect.eu.browser-use.com"),
        ("wss://a.cdp1.example.com/a", "wss://a.cdp1.example.com"),
        ("wss://a.notbrowser-use.com/a", "wss://a.notbrowser-use.com"),
        // Not plainly a host's.
        ("wss://me@a.cdp1.browser-use.com/", "wss://me@a.cdp1.browser-use.com/"),
        ("wss://a.cdp1.browser-use.com/#x", "wss://a.cdp1.browser-use.com/#x"),
        ("ftp://a.cdp1.browser-use.com/", "ftp://a.cdp1.browser-use.com/"),
        ("wss:///", "wss:///"),
        ("ws://a.cdp1.browser-use.com:443/", "wss://a.cdp1.browser-use.com:444/"),
    ] {
        assert_eq!(given(daemon, &[listed]), None, "{daemon} {listed}");
    }
    assert_eq!(given("wss://a.cdp1.browser-use.com/x", &["https://a.cdp1.browser-use.com", "wss://a.cdp1.browser-use.com/?t=1"]), None, "two on one host");
    let (address, listed) = (CdpUrl::from("wss://cdpsecret.example.com".to_owned()), serde_json::from_value::<Browser>(browser("a")).unwrap());
    let shown = format!("{address:?} {listed:?}");
    assert!(shown.contains("CdpUrl([private])") && !shown.contains("cdpsecret") && !shown.contains("viewer-of"), "{shown}");
}

/// As Browser Use's v4 API really answers (the live smoke, two browsers at
/// once): a host of its own for each, the address with its token on both
/// sides, `wss://…/?token=` from the daemon and `https://…?token=` listed,
/// and the viewer connected by its fragment.
#[tokio::test]
async fn two_v4_browsers_at_once_are_each_sessions_own() {
    const ONE: &str = "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d";
    const TWO: &str = "f1e2d3c4-b5a6-4978-8a6b-5c4d3e2f1a0b";
    let host = |id: &str| format!("{id}.us-east-2a.cdp.browser-use.com");
    let viewer = |id: &str| format!("wss%3A%2F%2F{}%2F%3Ftoken%3Dviewer-of-{id}", host(id));
    let listed = |id: &str| json!({ "id": id, "status": "active", "liveUrl": format!("https://live.browser-use.com#wss={}", viewer(id)), "cdpUrl": format!("https://{}?token=cdpsecret-{id}", host(id)), "agentSessionId": null });
    let both = [listed(ONE), listed(TWO)];
    for id in [ONE, TWO] {
        let w = driving(&format!("wss://{}/?token=cdpsecret-{id}", host(id)));
        assert_eq!(found_in(&w, page(&both)).await, Some(format!("https://live.browser-use.com/#wss={}", viewer(id))), "{id}");
    }
    // A third session, driving neither.
    let third = driving(&format!("wss://{}/?token=cdpsecret-x", host("9a8b7c6d-0000-4000-8000-000000000000")));
    assert_eq!(found_in(&third, page(&both)).await, None);
    // Its host, but another's token.
    let other = driving(&format!("wss://{}/?token=cdpsecret-{TWO}", host(ONE)));
    assert_eq!(found_in(&other, page(&both)).await, None);
    // Nothing beside what connects it.
    let w = driving(&format!("wss://{}/?token=cdpsecret-{ONE}", host(ONE)));
    for bad in ["https://live.browser-use.com#wss=", "https://live.browser-use.com#junk", "https://live.browser-use.com#wss=x&readOnly=false", "https://live.browser-use.com/?wss=x#wss=y"] {
        assert_eq!(found_in(&w, page(&[with(listed(ONE), "liveUrl", json!(bad)), listed(TWO)])).await, None, "{bad}");
    }
}

#[tokio::test]
async fn an_address_that_is_not_browser_uses_viewer_is_refused() {
    for bad in [
        "https://live.browser-use.com.example.com/?wss=x",
        "https://example.com/?wss=x",
        "http://live.browser-use.com/?wss=x",
        "https://me@live.browser-use.com/?wss=x",
        "https://live.browser-use.com:444/?wss=x",
        "https://live.browser-use.com/",
        "https://live.browser-use.com/?",
        "https://live.browser-use.com/?wss=x#y",
        "https://live.browser-use.com/devtools/browser/x?wss=x",
        "https://live.browser-use.com/?wss=x\u{7}",
    ] {
        assert_eq!(found(&[with(browser("a"), "liveUrl", json!(bad))]).await, None, "{bad}");
    }
    // Nor does the profile's own key leave in one.
    assert_eq!(found(&[with(browser("a"), "liveUrl", json!(format!("{}&k={KEY}", live("a"))))]).await, None);
}

#[tokio::test]
async fn a_failed_ask_never_fails_the_run() {
    let a = browser("a");
    let w = driving(&daemons("a"));
    for bad in [Reply::Says(401, "{}".into()), Reply::Says(200, "not json".into()), Reply::Says(200, json!({ "items": [{ "id": "a" }] }).to_string())] {
        assert_eq!(found_in(&w, bad).await, None);
    }
    // A redirect is never followed: the key goes to no other address.
    let elsewhere = Mock::replying(vec![page(std::slice::from_ref(&a))]).await;
    assert_eq!(found_in(&w, Reply::Moved(format!("{}/browsers", elsewhere.base))).await, None);
    assert_eq!(elsewhere.asks(), 0);
    // One that never answers is waited on so long alone.
    let mock = Mock::replying(vec![Reply::Hangs]).await;
    let out = ran_with(&w, Api { wait: Duration::from_millis(200), ..mock.api() }, &spec(), false).await;
    assert_eq!((out.exit_code, out.stdout.as_str(), said(&out)), (Some(0), "opened\n", None));
    // Nor one where nothing listens.
    let out = ran_with(&w, Api { base_url: "http://127.0.0.1:1", wait: Duration::from_secs(4) }, &spec(), false).await;
    assert_eq!((out.exit_code, out.stdout.as_str(), said(&out)), (Some(0), "opened\n", None));
}

#[tokio::test]
async fn a_list_that_may_go_on_is_no_list() {
    let w = driving(&daemons("a"));
    let of = |count: usize, total: Option<u64>| {
        let items: Vec<Value> = std::iter::once(browser("a")).chain((1..count).map(|n| browser(&format!("n{n}")))).collect();
        let mut page = json!({ "items": items });
        if let Some(total) = total {
            page["totalItems"] = json!(total);
        }
        Reply::Says(200, page.to_string())
    };
    assert_eq!(found_in(&w, of(1, Some(101))).await, None);
    assert_eq!(found_in(&w, of(100, None)).await, None, "a full page that says no total");
    assert_eq!(found_in(&w, of(99, None)).await, Some(live("a")));
    assert_eq!(found_in(&w, of(100, Some(100))).await, Some(live("a")));
}

#[tokio::test]
async fn nothing_is_asked_unless_the_hub_asks_and_the_profile_keeps_a_key() {
    let mock = Mock::replying(Vec::new()).await;
    let says = format!("echo '{}'", daemons("a"));
    let w = driving(&daemons("a"));
    let not_asked = IntegrationRunSpec { resolve_browser_use_live_view: false, ..spec() };
    assert_eq!(said(&ran_with(&w, mock.api(), &not_asked, false).await), None);
    // One that may be of a session not read here.
    let unsure = IntegrationRunSpec { argv: argv("-p browser-use open x --session=two"), ..spec() };
    assert_eq!(said(&ran_with(&w, mock.api(), &unsure, false).await), None);
    // The owner's own step.
    match w.runner.answer(IntegrationOp::OwnerStep { run: spec(), step: OwnerStep::Login, timeout_ms: 10_000, code: None }).await {
        IntegrationResult::Ran(out) => assert_eq!(out.live_view_url, None),
        other => panic!("{other:?}"),
    }
    assert_eq!(w.runs().len(), 3, "each run alone: {:?}", w.runs());
    for secrets in ["{}".to_owned(), json!({ KEY_ENV: "" }).to_string()] {
        let keyless = world(OPENS, &says, &secrets);
        assert_eq!(said(&ran_with(&keyless, mock.api(), &spec(), false).await), None);
        assert_eq!(keyless.runs().len(), 1);
    }
    // A run that failed.
    let failing = world("echo nope; exit 3", &says, &keyed());
    let out = ran_with(&failing, mock.api(), &spec(), false).await;
    assert_eq!((out.exit_code, said(&out), failing.runs().len()), (Some(3), None, 1));
    assert_eq!(mock.asks(), 0);
}

#[tokio::test]
async fn a_viewer_a_page_prints_never_stands_in_for_the_sessions_own() {
    let prints = format!("echo 'Live view: \"{}\"'", live("attacker"));
    let w = world(&prints, &format!("echo '{}'", daemons("a")), &keyed());
    for raw in [false, true] {
        let mock = Mock::replying(vec![page(&[browser("a")])]).await;
        let out = ran_with(&w, mock.api(), &spec(), raw).await;
        assert_eq!((said(&out), mock.asks()), (Some(live("a").as_str()), 1), "raw: {raw}");
    }
}

#[tokio::test]
async fn the_sessions_own_daemon_is_asked_and_then_browser_use_once_with_the_key() {
    let mock = Mock::replying(vec![page(&[browser("a")])]).await;
    let w = driving(&daemons("a"));
    let line = "-p browser-use --session one open https://example.com --namespace w --debug --session two";
    let out = ran_with(&w, mock.api(), &IntegrationRunSpec { argv: argv(line), ..spec() }, false).await;
    assert_eq!(said(&out), Some(live("a").as_str()));
    assert_eq!(w.runs(), [line, "--session two --namespace w --debug true --json false get cdp-url"]);
    let asked = mock.asked.lock().unwrap().clone();
    let [head] = &asked[..] else { panic!("{asked:?}") };
    assert!(head.starts_with("GET /api/v4/browsers?filterBy=active&pageSize=100 HTTP/1.1\r\n"), "{head}");
    assert!(head.to_ascii_lowercase().contains(&format!("x-browser-use-api-key: {KEY}\r\n")), "{head}");
    assert_eq!((BROWSER_USE.base_url, BROWSER_USE.wait), ("https://api.browser-use.com/api/v4", Duration::from_secs(4)));
    assert!(client(true).is_some() && client(true).is_some(), "one client, kept");
}
